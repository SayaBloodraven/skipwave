# Installs Skipwave for the current user. Two ways to run it:
#
# - from the ready-built zip: install.cmd (or this script) next to skipwave.exe copies the
#   programs into place; nothing is built
# - from the source: dist\windows\install.cmd (or this script) builds Skipwave and the app
#   first, which needs Rust; pass -NoBuild to install what is already built
#
# Either way:
# - skipwave.exe, skipwave-monitor.exe, skipwave-keygen.exe and the app, skipwave-app.exe, go
#   to C:\Skipwave (as VARA goes to C:\VARA), which is added to your PATH (open a new Command
#   Prompt afterwards); a Start menu entry "Skipwave" opens the app
# - %APPDATA%\skipwave\skipwave.conf is created from skipwave.conf.example if you have no
#   settings; Skipwave reads it on every start, so edit it there. An existing one is never
#   touched, and settings from xara (%APPDATA%\xara) are copied over when Skipwave first runs.
# - Skipwave was xara: an installed xara (%LOCALAPPDATA%\Programs\xara) is removed, with its
#   Start menu entry and PATH entry. Its settings stay.
#
# -NoPath leaves your PATH alone.
param([switch]$NoBuild, [switch]$NoPath)
$ErrorActionPreference = 'Stop'

$exes = 'skipwave.exe', 'skipwave-monitor.exe', 'skipwave-keygen.exe'
$ready = Test-Path (Join-Path $PSScriptRoot 'skipwave.exe')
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

$bin = Join-Path $env:SystemDrive 'Skipwave'
$oldBin = Join-Path $env:LOCALAPPDATA 'Programs\xara'
# Windows cannot replace a running program: refuse only if an installed copy is the one running.
$running = Get-Process -Name 'skipwave', 'skipwave-monitor', 'skipwave-app', 'xara', 'xara-monitor', 'xara-app' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and ($_.Path.StartsWith($bin + '\', [StringComparison]::OrdinalIgnoreCase) -or
        $_.Path.StartsWith($oldBin + '\', [StringComparison]::OrdinalIgnoreCase)) }
if ($running) {
    throw "Skipwave (or xara) is running: close it first (the app's window, VarAC if it started it, or Ctrl-C in the console), then install again"
}

function Install-Program($src, $dest) {
    try {
        Copy-Item $src $dest -Force
    } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
        # A running copy we could not see above (e.g. started as administrator) holds the file.
        throw "could not replace ${dest}: is Skipwave running? Close it, then install again"
    }
    # Files from a downloaded zip carry a "came from the internet" mark; this copy is installed on purpose.
    Unblock-File $dest -ErrorAction SilentlyContinue
}

New-Item -ItemType Directory -Force $bin | Out-Null
foreach ($exe in $exes) {
    Install-Program (Join-Path $from $exe) (Join-Path $bin $exe)
}
$programs = [Environment]::GetFolderPath('Programs')
$app = Join-Path $bin 'skipwave-app.exe'
$appSrc = Join-Path $appFrom 'skipwave-app.exe'
if (Test-Path $appSrc) {
    Install-Program $appSrc $app
    $shell = New-Object -ComObject WScript.Shell
    $link = $shell.CreateShortcut((Join-Path $programs 'Skipwave.lnk'))
    $link.TargetPath = $app
    $link.WorkingDirectory = $bin
    $link.Description = 'Skipwave, the VARA-compatible modem'
    $link.Save()
} else {
    Write-Warning "no skipwave-app.exe in ${appFrom}: installed the console programs only"
}
Write-Host "installed Skipwave to $bin"
if (Test-Path $app) {
    Write-Host "the app: $app (Start menu: Skipwave)"
}

# xara, as installed before the rename.
if (Test-Path $oldBin) {
    Remove-Item $oldBin -Recurse -Force
    Write-Host "removed xara from $oldBin (Skipwave replaces it; point VarAC at $app)"
}
foreach ($old in (Join-Path $programs 'xara.lnk'), (Join-Path ([Environment]::GetFolderPath('Desktop')) 'xara.lnk')) {
    if (Test-Path $old) { Remove-Item $old -Force }
}

$path = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($null -eq $path) { $path = '' }
$parts = @($path -split ';' | Where-Object { $_ -and $_ -ne $oldBin })
if (-not $NoPath -and -not ($parts -contains $bin)) {
    $parts += $bin
    Write-Host "added $bin to your PATH (open a new Command Prompt to use it)"
}
$newPath = $parts -join ';'
if ($newPath -ne $path.TrimEnd(';')) {
    [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
}

$conf = Join-Path $env:APPDATA 'skipwave'
$file = Join-Path $conf 'skipwave.conf'
if (Test-Path $file) {
    Write-Host "kept your $file"
} elseif (Test-Path (Join-Path $env:APPDATA 'xara\xara.conf')) {
    Write-Host "your xara settings are copied to $conf when Skipwave first runs"
} else {
    New-Item -ItemType Directory -Force $conf | Out-Null
    Copy-Item (Join-Path $PSScriptRoot 'skipwave.conf.example') $file
    Write-Host "created $file"
    Write-Host "next: open the app (Start menu: Skipwave), or for the console set your call and sound devices in it (skipwave --list-devices shows them)"
}
