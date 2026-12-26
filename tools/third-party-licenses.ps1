# Writes the licences of the third-party code that is linked into the shipped Windows programs.
#
#   powershell -ExecutionPolicy Bypass -File tools/third-party-licenses.ps1 [-Output <file>]
#
# Works with Windows PowerShell 5.1 and without a network: it reads `cargo tree`, `cargo metadata`
# and the licence files of the crates in the cargo registry. Beside the output it puts the Rust
# toolchain's notices of the standard library. It fails for a crate whose text it cannot give.
#
# Build dependencies are listed too: some bring code that ends up in the programs, such as
# luau0-src with the C++ sources of Luau. Which ones do cannot be seen from the outside, so tools
# that only help to build are in the list as well, and marked like the others.
param(
    [string]$Output = (Join-Path $PSScriptRoot '..\target\package\THIRD-PARTY-LICENSES.txt'),
    [string[]]$Programs = @('arngine', 'slice', 'wreck-minute')
)

$ErrorActionPreference = 'Stop'

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$manifest = Join-Path $root 'Cargo.toml'
$platform = 'x86_64-pc-windows-msvc'
$permissive = @('MIT', 'Apache-2.0', 'BSD-2-Clause', 'BSD-3-Clause', '0BSD', 'ISC', 'Zlib', 'BSL-1.0',
    'CC0-1.0', 'Unlicense', 'Unicode-3.0')

# The crates of a cargo tree with these edges, as "name version".
function Get-Crates([string]$edges) {
    $treeArguments = @('tree', '--offline', '--locked', '--manifest-path', $manifest, '--target', $platform,
        '--edges', $edges, '--prefix', 'none', '--format', '{p}')
    foreach ($program in $Programs) { $treeArguments += @('-p', $program) }
    $tree = & cargo $treeArguments
    if ($LASTEXITCODE -ne 0) { throw "cargo tree failed with exit code $LASTEXITCODE" }
    $crates = @{}
    foreach ($line in $tree) {
        if ($line -match '^(\S+) v(\S+)') { $crates["$($Matches[1]) $($Matches[2])"] = $true }
    }
    return $crates
}

# Without procedural macros and what only they use: what is linked, and what is used to build it.
$linked = Get-Crates 'normal,no-proc-macro'
$used = Get-Crates 'normal,build,no-proc-macro'

$json = & cargo metadata --format-version 1 --offline --locked --manifest-path $manifest --filter-platform $platform
if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed with exit code $LASTEXITCODE" }
# Workspace members have no source.
$packages = @(($json -join "`n" | ConvertFrom-Json).packages |
        Where-Object { $_.source -and $used.ContainsKey("$($_.name) $($_.version)") } |
        Sort-Object name, version)
if ($packages.Count -eq 0) { throw 'no third-party dependency found' }

function Read-Text([string]$path) {
    return ([IO.File]::ReadAllText($path) -replace "`r`n", "`n").Trim()
}

# Every alternative of every part joined by AND is looked at: one permissive choice per part.
function Test-Permissive([string]$expression) {
    foreach ($part in (($expression -replace '/', ' OR ') -split ' AND ')) {
        $choices = @(($part -replace '[()]', '') -split ' OR ' | ForEach-Object { $_.Trim() })
        if (-not ($choices | Where-Object { $permissive -contains $_ })) { return $false }
    }
    return $true
}

# Standard texts for crates that ship none.
function Get-StandardText([string]$expression) {
    if ($expression -match 'Apache-2\.0') {
        return @{ Id = 'Apache-2.0'; Text = Read-Text (Join-Path $root 'LICENSE-APACHE') }
    }
    if ($expression -eq 'BSL-1.0') {
        foreach ($package in $packages | Where-Object { $_.license -eq 'BSL-1.0' }) {
            $file = Join-Path (Split-Path $package.manifest_path) 'LICENSE'
            if (Test-Path -LiteralPath $file) { return @{ Id = 'BSL-1.0'; Text = Read-Text $file } }
        }
    }
    return $null
}

# The licence file of another crate of the same repository under the same licence, for crates that
# ship none, such as mlua-sys beside mlua.
function Get-SiblingText($package) {
    if (-not $package.repository) { return $null }
    foreach ($other in $packages) {
        if ($other.repository -ne $package.repository -or $other.license -ne $package.license) { continue }
        $file = Join-Path (Split-Path $other.manifest_path) 'LICENSE'
        if (Test-Path -LiteralPath $file) {
            return @{ From = "$($other.name) $($other.version)"; Text = Read-Text $file }
        }
    }
    return $null
}

# text -> number, in the order of first use.
$texts = [ordered]@{}
function Add-Text([string]$text) {
    if (-not $texts.Contains($text)) { $texts[$text] = $texts.Count + 1 }
    return $texts[$text]
}

$list = @()
$without = @()
$other = @()
$building = @()
foreach ($package in $packages) {
    $label = "$($package.name) $($package.version)"
    $folder = Split-Path $package.manifest_path
    # The GPL file of a crate that is also offered under a permissive licence is left out.
    $found = @(Get-ChildItem -LiteralPath $folder -File |
            Where-Object { $_.Name -match '^(licen[cs]e|copying|copyright|notice|unlicense)' -and $_.Name -notmatch 'GPL' })
    if ($package.license_file) { $found += Get-Item -LiteralPath (Join-Path $folder $package.license_file) }
    # The fonts built into the UI have licences of their own.
    $fonts = Join-Path $folder 'fonts'
    if ($package.name -eq 'epaint_default_fonts') { $found += Get-ChildItem -LiteralPath $fonts -Filter '*.txt' -File }
    $found = @($found | Sort-Object FullName -Unique)

    $references = @()
    foreach ($file in $found) {
        $relative = $file.FullName.Substring($folder.Length + 1) -replace '\\', '/'
        $references += "$relative [$(Add-Text (Read-Text $file.FullName))]"
    }
    $own = @($found | Where-Object { $_.DirectoryName -eq $folder })
    if ($own.Count -eq 0) {
        $standard = Get-StandardText $package.license
        $sibling = if ($standard) { $null } else { Get-SiblingText $package }
        if ($standard) {
            $references += "no licence file in the crate, standard $($standard.Id) text [$(Add-Text $standard.Text)]"
        }
        elseif ($sibling) {
            $references += "no licence file in the crate, that of $($sibling.From) of the same repository [$(Add-Text $sibling.Text)]"
        }
        else { throw "$label ($($package.license)) has no licence file and no standard text is known" }
        $without += "$label ($($package.license))"
    }
    $mark = if ($linked.ContainsKey($label)) { '' } else { ' (used to build)' }
    if ($mark) { $building += $label }
    $entry = "$label - $($package.license)$mark`n    $($references -join "`n    ")"
    if (-not (Test-Permissive $package.license)) {
        $other += "$label ($($package.license))"
        if ($package.license -match 'MPL-2\.0') {
            $entry += "`n    Source code (unmodified): https://crates.io/crates/$($package.name)/$($package.version)"
        }
    }
    $list += $entry
}

# Scripts are run by Luau, whose notices come with the crate of its sources.
if ($list -match '^mlua-sys ' -and -not ($texts.Keys | Where-Object { $_ -match 'Roblox Corporation' -and $_ -match 'Lua\.org' })) {
    throw 'the programs contain Luau, but the notices of Luau and Lua are missing'
}

$rule = '=' * 78
$out = New-Object Text.StringBuilder
[void]$out.Append("Third-party software in arngine.exe, slice.exe and wreck-minute.exe (Windows x64)`n`n")
[void]$out.Append("Each crate is listed with its licence expression and, in brackets, the numbers of the texts`n")
[void]$out.Append("below. Where a crate offers a choice of licences, any one of them applies.`n`n")
[void]$out.Append("`"Used to build`" marks a crate that is not linked itself. Its sources or what it made may still`n")
[void]$out.Append("be in the programs: luau0-src holds the sources of Luau, which runs the scripts of games, and`n")
[void]$out.Append("of Lua, on which Luau is based.`n`n")
[void]$out.Append("The programs also contain the Rust standard library (MIT OR Apache-2.0); its notices are in`n")
[void]$out.Append("RUST-STANDARD-LIBRARY-NOTICES.html.`n`n")
[void]$out.Append("$($list -join "`n")`n")
foreach ($text in $texts.Keys) {
    [void]$out.Append("`n$rule`n[$($texts[$text])]`n$rule`n`n$text`n")
}

$full = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
New-Item -ItemType Directory -Force -Path (Split-Path $full) | Out-Null
[IO.File]::WriteAllText($full, $out.ToString(), (New-Object Text.UTF8Encoding $false))

$sysroot = & rustc --print sysroot
if ($LASTEXITCODE -ne 0) { throw "rustc failed with exit code $LASTEXITCODE" }
Copy-Item -LiteralPath (Join-Path $sysroot 'share\doc\rust\COPYRIGHT-library.html') `
    -Destination (Join-Path (Split-Path $full) 'RUST-STANDARD-LIBRARY-NOTICES.html') -Force

Write-Host "$($packages.Count) third-party crates, $($texts.Count) distinct texts"
Write-Host "Without a licence file of their own ($($without.Count)):"
$without | ForEach-Object { Write-Host "  $_" }
Write-Host "Used to build ($($building.Count)):"
$building | ForEach-Object { Write-Host "  $_" }
Write-Host "Not (only) under a permissive licence ($($other.Count)):"
$other | ForEach-Object { Write-Host "  $_" }
