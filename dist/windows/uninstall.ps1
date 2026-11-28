# Removes xara for the current user: the programs in %LOCALAPPDATA%\Programs\xara (the app
# too), the app's Start menu entry and the PATH entry. Your settings in
# %APPDATA%\xara (xara.conf, app.json) and any state folder are kept; delete them yourself if
# you want them gone too.
param([switch]$NoPath)
$ErrorActionPreference = 'Stop'

$bin = Join-Path $env:LOCALAPPDATA 'Programs\xara'
$running = Get-Process -Name 'xara', 'xara-monitor', 'xara-app' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($bin + '\', [StringComparison]::OrdinalIgnoreCase) }
if ($running) {
    throw "xara is running: close it first (the app's window, VarAC if it started it, or Ctrl-C in the console), then uninstall again"
}
if (Test-Path $bin) {
    Remove-Item $bin -Recurse -Force
    Write-Host "removed $bin"
} else {
    Write-Host "xara is not installed in $bin"
}
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'xara.lnk'
if (Test-Path $menu) {
    Remove-Item $menu -Force
    Write-Host "removed the Start menu entry"
}

if (-not $NoPath) {
    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if ($null -ne $path -and (($path -split ';') -contains $bin)) {
        $kept = ($path -split ';' | Where-Object { $_ -and $_ -ne $bin }) -join ';'
        [Environment]::SetEnvironmentVariable('Path', $kept, 'User')
        Write-Host "removed $bin from your PATH"
    }
}

Write-Host "kept your settings in $(Join-Path $env:APPDATA 'xara')"
