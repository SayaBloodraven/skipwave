# Builds xara for Windows and installs it for the current user.
#
#   powershell -ExecutionPolicy Bypass -File dist\windows\install.ps1
#
# - xara.exe, xara-monitor.exe and xara-keygen.exe go to %LOCALAPPDATA%\Programs\xara,
#   which is added to your PATH (open a new terminal afterwards)
# - %APPDATA%\xara\xara.conf is created from the example if you have none; xara reads it
#   on every start, so edit it there
#
# Pass -NoBuild to install what target\release already holds.
param([switch]$NoBuild)
$ErrorActionPreference = 'Stop'

$root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
if (-not $NoBuild) {
    Push-Location $root
    try {
        cargo build --release --locked
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    } finally {
        Pop-Location
    }
}

$bin = Join-Path $env:LOCALAPPDATA 'Programs\xara'
New-Item -ItemType Directory -Force $bin | Out-Null
foreach ($exe in 'xara.exe', 'xara-monitor.exe', 'xara-keygen.exe') {
    Copy-Item (Join-Path $root "target\release\$exe") $bin -Force
}
Write-Host "installed to $bin"

$path = [Environment]::GetEnvironmentVariable('Path', 'User')
if (-not (($path -split ';') -contains $bin)) {
    [Environment]::SetEnvironmentVariable('Path', ($path.TrimEnd(';') + ";$bin").TrimStart(';'), 'User')
    Write-Host "added $bin to your PATH (open a new terminal)"
}

$conf = Join-Path $env:APPDATA 'xara'
New-Item -ItemType Directory -Force $conf | Out-Null
$file = Join-Path $conf 'xara.conf'
if (-not (Test-Path $file)) {
    Copy-Item (Join-Path $PSScriptRoot 'xara.conf.example') $file
    Write-Host "created $file; set your call and sound devices in it"
} else {
    Write-Host "kept your $file"
}
