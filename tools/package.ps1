# Builds a folder that runs on another Windows computer: dist/arngine.
#
#   powershell -ExecutionPolicy Bypass -File tools/package.ps1
#
# Works with Windows PowerShell 5.1. Nothing is deleted but files that an earlier run of this
# script put there and that are no longer part of the package. Levels that were changed in the
# folder are kept, as is everything the script did not put there (such as `levels`, the editor's
# settings).

$ErrorActionPreference = 'Stop'

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$target = Join-Path $root 'target\package'
$dest = Join-Path $root 'dist\arngine'
# What the script put into the folder, one "<sha256><tab><path>" per line.
$manifest = Join-Path $dest 'package-files.txt'
# Folders whose files the user edits: a changed file there is not replaced.
$edited = @('scenes\', 'examples\wreck-minute\levels\')
# What is loaded at run time, and the notes on where models and sounds come from.
$assetTypes = @('.json', '.wgsl', '.gltf', '.glb', '.bin', '.png', '.wav')
$programs = @('arngine', 'slice', 'wreck-minute')

if ((Test-Path $dest) -and -not (Test-Path $manifest)) {
    if (Get-ChildItem -Force $dest | Select-Object -First 1) {
        throw "$dest is not empty and was not made by this script (no package-files.txt). Move it away first."
    }
}

# A static C runtime, so that the computer needs no redistributable. A target folder of its own
# keeps the normal build cache.
$flags = $env:RUSTFLAGS
$env:RUSTFLAGS = '-C target-feature=+crt-static'
try {
    $build = @('build', '--release', '--manifest-path', (Join-Path $root 'Cargo.toml'), '--target-dir', $target)
    foreach ($program in $programs) { $build += @('-p', $program) }
    & cargo $build
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
}
finally {
    $env:RUSTFLAGS = $flags
}

# The files of the package: path in it -> file to copy.
$files = [ordered]@{}
foreach ($program in $programs) {
    $files["$program.exe"] = Join-Path $target "release\$program.exe"
}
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
