# Installs xara for the current user. Two ways to run it:
#
# - from the ready-built zip: install.cmd (or this script) next to xara.exe copies the
#   programs into place; nothing is built
# - from the source: dist\windows\install.cmd (or this script) builds xara and the app
#   first, which needs Rust; pass -NoBuild to install what is already built
#
# Either way:
# - xara.exe, xara-monitor.exe, xara-keygen.exe and the app, xara-app.exe, go to
#   %LOCALAPPDATA%\Programs\xara, which is added to your PATH (open a new Command Prompt
#   afterwards); a Start menu entry "xara" opens the app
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
    $appFrom = $PSScriptRoot
} else {
    $root = Resolve-Path (Join-Path $PSScriptRoot '..\..')
    if (-not $NoBuild) {
        Push-Location $root
        try {
            cargo build --release --locked
            if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
            # The app is its own workspace (its window libraries stay out of the modem's build).
            cargo build --release --locked --manifest-path app\Cargo.toml
            if ($LASTEXITCODE -ne 0) { throw "cargo build of the app failed" }
        } finally {
            Pop-Location
        }
    }
    $from = Join-Path $root 'target\release'
    $appFrom = Join-Path $root 'app\target\release'
}

$bin = Join-Path $env:LOCALAPPDATA 'Programs\xara'
# Windows cannot replace a running program: refuse only if the installed copy is the one running.
$running = Get-Process -Name 'xara', 'xara-monitor', 'xara-app' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($bin + '\', [StringComparison]::OrdinalIgnoreCase) }
if ($running) {
    throw "xara is running: close it first (the app's window, VarAC if it started it, or Ctrl-C in the console), then install again"
}

function Install-Program($src, $dest) {
    try {
        Copy-Item $src $dest -Force
    } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
        # A running copy we could not see above (e.g. started as administrator) holds the file.
        throw "could not replace ${dest}: is xara running? Close it, then install again"
    }
    # Files from a downloaded zip carry a "came from the internet" mark; this copy is installed on purpose.
    Unblock-File $dest -ErrorAction SilentlyContinue
}

New-Item -ItemType Directory -Force $bin | Out-Null
foreach ($exe in $exes) {
    Install-Program (Join-Path $from $exe) (Join-Path $bin $exe)
}
$app = Join-Path $bin 'xara-app.exe'
$appSrc = Join-Path $appFrom 'xara-app.exe'
if (Test-Path $appSrc) {
    Install-Program $appSrc $app
    $menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'xara.lnk'
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut($menu)
    $link.TargetPath = $app
    $link.WorkingDirectory = $bin
    $link.Description = 'xara, the VARA-compatible modem'
    $link.Save()
} else {
    Write-Warning "no xara-app.exe in ${appFrom}: installed the console programs only"
}
Write-Host "installed xara to $bin"
if (Test-Path $app) {
    Write-Host "the app: $app (Start menu: xara)"
}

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
    Write-Host "next: open the app (Start menu: xara), or for the console set your call and sound devices in it (xara --list-devices shows them)"
} else {
    Write-Host "kept your $file"
}
