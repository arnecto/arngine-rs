# Builds a folder that runs on another Windows computer: dist/arngine.
#
#   powershell -ExecutionPolicy Bypass -File tools/package.ps1 [-Zip]
#
# With -Zip it also writes dist/arngine-<version>-windows-x64.zip for a release. The zip is made
# from the build and the files of the repository, never from the folder, so nothing that the user
# made there gets into it.
#
# Works with Windows PowerShell 5.1. Nothing is deleted but files that an earlier run of this
# script put there and that are no longer part of the package. Levels that were changed in the
# folder are kept, as is everything the script did not put there (such as `levels`, the editor's
# settings).

param([switch]$Zip)

$ErrorActionPreference = 'Stop'

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$target = Join-Path $root 'target\package'
$dest = Join-Path $root 'dist\arngine'
# What the script put into the folder, one "<sha256><tab><path>" per line.
$manifest = Join-Path $dest 'package-files.txt'
# Folders whose files the user edits: a changed file there is not replaced.
$edited = @('scenes\', 'examples\wreck-minute\levels\', 'examples\goal\', 'examples\first-person\', 'examples\shooter\')
# What is loaded at run time, and the notes on where models and sounds come from.
$assetTypes = @('.json', '.wgsl', '.gltf', '.glb', '.bin', '.png', '.wav')
$programs = @('arngine', 'slice', 'wreck-minute')

if ((Test-Path $dest) -and -not (Test-Path $manifest)) {
    if (Get-ChildItem -Force $dest | Select-Object -First 1) {
        throw "$dest is not empty and was not made by this script (no package-files.txt). Move it away first."
    }
}

# A static C runtime, so that the computer needs no redistributable. The remaps and PDBALTPATH
# keep the folders of this computer out of the programs. A target folder of its own keeps the
# normal build cache. The flags are separated by 0x1f, as the paths may contain spaces.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
# The toolchain's folder shows in the paths of the standard library where its sources are installed.
$sysroot = & rustc --print sysroot
if ($LASTEXITCODE -ne 0) { throw "rustc failed with exit code $LASTEXITCODE" }
$rustflags = @('-C', 'target-feature=+crt-static', '-C', 'link-arg=/PDBALTPATH:%_PDB%',
    "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$root=arngine-rs",
    "--remap-path-prefix=$sysroot=rust")
$flags = $env:CARGO_ENCODED_RUSTFLAGS
$env:CARGO_ENCODED_RUSTFLAGS = $rustflags -join [char]0x1f
try {
    $build = @('build', '--release', '--manifest-path', (Join-Path $root 'Cargo.toml'), '--target-dir', $target)
    foreach ($program in $programs) { $build += @('-p', $program) }
    & cargo $build
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
}
finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $flags
}

$notices = Join-Path $root 'target\package\THIRD-PARTY-LICENSES.txt'
& (Join-Path $PSScriptRoot 'third-party-licenses.ps1') -Output $notices -Programs $programs

# The files of the package: path in it -> file to copy.
$files = [ordered]@{}
foreach ($program in $programs) {
    $files["$program.exe"] = Join-Path $target "release\$program.exe"
}
foreach ($name in @('LICENSE-MIT', 'LICENSE-APACHE')) {
    $files[$name] = Join-Path $root $name
}
$files['README.txt'] = Join-Path $PSScriptRoot 'portable-README.txt'
$files['THIRD-PARTY-LICENSES.txt'] = $notices
$files['RUST-STANDARD-LIBRARY-NOTICES.html'] = Join-Path (Split-Path $notices) 'RUST-STANDARD-LIBRARY-NOTICES.html'
function Add-Folder([string]$folder, [string[]]$types) {
    $from = Join-Path $root $folder
    foreach ($file in Get-ChildItem -Path $from -Recurse -File) {
        $relative = $folder + $file.FullName.Substring($from.Length)
        $wanted = ($types -contains $file.Extension.ToLowerInvariant()) -or ($file.Name -eq 'SOURCES.md')
        if ($wanted) { $files[$relative] = $file.FullName }
    }
}
Add-Folder 'assets' $assetTypes
Add-Folder 'scenes' @('.json')
Add-Folder 'examples\wreck-minute\levels' @('.json')
# The sample games in Luau and the reference of what a script can call.
Add-Folder 'examples\goal' ($assetTypes + @('.luau', '.md'))
Add-Folder 'examples\first-person' ($assetTypes + @('.luau', '.md'))
Add-Folder 'examples\shooter' ($assetTypes + @('.luau', '.md'))
$files['docs\SCRIPT_API.md'] = Join-Path $root 'docs\SCRIPT_API.md'

$before = @{}
if (Test-Path $manifest) {
    foreach ($line in Get-Content -Encoding UTF8 $manifest) {
        $hash, $relative = $line -split "`t", 2
        if ($relative) { $before[$relative] = $hash }
    }
}

function Test-Edited([string]$relative) {
    foreach ($folder in $edited) {
        if ($relative.StartsWith($folder, [StringComparison]::OrdinalIgnoreCase)) { return $true }
    }
    return $false
}

$after = @()
$kept = @()
foreach ($relative in $files.Keys) {
    $source = $files[$relative]
    $to = Join-Path $dest $relative
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $source).Hash
    if ((Test-Edited $relative) -and (Test-Path -LiteralPath $to)) {
        $there = (Get-FileHash -Algorithm SHA256 -LiteralPath $to).Hash
        if ($there -ne $hash -and $there -ne $before[$relative]) {
            $kept += $relative
            # Remembered as it was, so that it stays "changed".
            if ($before[$relative]) { $after += "$($before[$relative])`t$relative" }
            continue
        }
    }
    New-Item -ItemType Directory -Force -Path (Split-Path $to) | Out-Null
    Copy-Item -LiteralPath $source -Destination $to -Force
    $after += "$hash`t$relative"
}

# What an earlier run put there and is no longer part of the package.
$inside = [IO.Path]::GetFullPath($dest) + '\'
foreach ($relative in $before.Keys) {
    if ($files.Contains($relative)) { continue }
    $old = [IO.Path]::GetFullPath((Join-Path $dest $relative))
    if (-not $old.StartsWith($inside, [StringComparison]::OrdinalIgnoreCase)) { continue }
    if (-not (Test-Path -LiteralPath $old -PathType Leaf)) { continue }
    if ((Test-Edited $relative) -and (Get-FileHash -Algorithm SHA256 -LiteralPath $old).Hash -ne $before[$relative]) {
        $kept += $relative
        continue
    }
    Remove-Item -LiteralPath $old -Confirm:$false
}

Set-Content -Encoding UTF8 -LiteralPath $manifest -Value $after

foreach ($relative in $kept) { Write-Warning "kept your changed file: $relative" }
$size = (Get-ChildItem -Path $dest -Recurse -File | Measure-Object -Property Length -Sum).Sum
Write-Host ('{0}: {1} files from the package, {2:N1} MB in the folder' -f $dest, $after.Count, ($size / 1MB))

if ($Zip) {
    # What comes from the repository must be committed as it is: no level or model of one's own.
    $committed = @{}
    $tracked = & git -C $root -c core.quotepath=off ls-files
    if ($LASTEXITCODE -ne 0) { throw 'git ls-files failed: -Zip needs the git repository' }
    foreach ($path in $tracked) { $committed[$path] = $true }
    $changed = @(& git -C $root -c core.quotepath=off diff --name-only HEAD)
    if ($LASTEXITCODE -ne 0) { throw 'git diff failed' }
    foreach ($source in $files.Values) {
        if ($source.StartsWith((Join-Path $root 'target') + '\', [StringComparison]::OrdinalIgnoreCase)) { continue }
        $path = $source.Substring($root.Length + 1) -replace '\\', '/'
        if (-not $committed.ContainsKey($path) -or ($changed -contains $path)) {
            throw "$path is not committed as it is; commit or move it before -Zip"
        }
    }

    $version = $null
    foreach ($line in Get-Content -LiteralPath (Join-Path $root 'Cargo.toml')) {
        if ($line -match '^version = "([^"]+)"') { $version = $Matches[1]; break }
    }
    if (-not $version) { throw 'no version in Cargo.toml' }
    $name = "arngine-$version-windows-x64"
    $archivePath = Join-Path $root "dist\$name.zip"

    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    # Entry by entry, because the folder functions of .NET Framework write backslashes.
    $stream = [IO.File]::Open($archivePath, [IO.FileMode]::Create)
    try {
        $archive = New-Object IO.Compression.ZipArchive($stream, [IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($relative in $files.Keys) {
                $entry = "$name/" + ($relative -replace '\\', '/')
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $files[$relative], $entry)
            }
        }
        finally { $archive.Dispose() }
    }
    finally { $stream.Dispose() }
    Write-Host ('{0}: {1} files, {2:N1} MB' -f $archivePath, $files.Count, ((Get-Item -LiteralPath $archivePath).Length / 1MB))
}
