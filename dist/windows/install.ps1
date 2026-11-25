# Installs xara for the current user. Two ways to run it:
#
# - from the ready-built zip: install.cmd (or this script) next to xara.exe copies the
#   programs into place; nothing is built
# - from the source: dist\windows\install.cmd (or this script) builds xara first, which
#   needs Rust; pass -NoBuild to install what target\release already holds
#
# Either way:
# - xara.exe, xara-monitor.exe and xara-keygen.exe go to %LOCALAPPDATA%\Programs\xara,
#   which is added to your PATH (open a new Command Prompt afterwards)
# - %APPDATA%\xara\xara.conf is created from xara.conf.example if you have none; xara reads
#   it on every start, so edit it there. An existing one is never touched.
#
# -NoPath leaves your PATH alone.
param([switch]$NoBuild, [switch]$NoPath)
$ErrorActionPreference = 'Stop'

$exes = 'xara.exe', 'xara-monitor.exe', 'xara-keygen.exe'
$ready = Test-Path (Join-Path $PSScriptRoot 'xara.exe')
if ($ready) {
    $from = $PSScriptRoot
} else {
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
    $from = Join-Path $root 'target\release'
}

$bin = Join-Path $env:LOCALAPPDATA 'Programs\xara'
# Windows cannot replace a running program: refuse only if the installed copy is the one running.
$running = Get-Process -Name 'xara', 'xara-monitor' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($bin + '\', [StringComparison]::OrdinalIgnoreCase) }
if ($running) {
    throw "xara is running: stop it first (Ctrl-C in its window), then install again"
}
New-Item -ItemType Directory -Force $bin | Out-Null
foreach ($exe in $exes) {
    $dest = Join-Path $bin $exe
    try {
        Copy-Item (Join-Path $from $exe) $dest -Force
    } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
        # A running copy we could not see above (e.g. started as administrator) holds the file.
        throw "could not replace ${dest}: is xara running? Stop it (Ctrl-C in its window), then install again"
    }
    # Files from a downloaded zip carry a "came from the internet" mark; this copy is installed on purpose.
    Unblock-File $dest -ErrorAction SilentlyContinue
}
Write-Host "installed xara to $bin"

if (-not $NoPath) {
    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ($null -eq $path) { $path = '' }
    if (-not (($path -split ';') -contains $bin)) {
        [Environment]::SetEnvironmentVariable('Path', ($path.TrimEnd(';') + ";$bin").TrimStart(';'), 'User')
        Write-Host "added $bin to your PATH (open a new Command Prompt to use it)"
    }
}

$conf = Join-Path $env:APPDATA 'xara'
New-Item -ItemType Directory -Force $conf | Out-Null
$file = Join-Path $conf 'xara.conf'
if (-not (Test-Path $file)) {
    Copy-Item (Join-Path $PSScriptRoot 'xara.conf.example') $file
    Write-Host "created $file"
    Write-Host "next: set your call and sound devices in it (xara --list-devices shows them)"
} else {
    Write-Host "kept your $file"
}
