# Removes xara for the current user: the programs in %LOCALAPPDATA%\Programs\xara and their
# PATH entry. Your settings in %APPDATA%\xara (xara.conf) and any state folder are kept;
# delete them yourself if you want them gone too.
param([switch]$NoPath)
$ErrorActionPreference = 'Stop'

$bin = Join-Path $env:LOCALAPPDATA 'Programs\xara'
$running = Get-Process -Name 'xara', 'xara-monitor' -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and $_.Path.StartsWith($bin + '\', [StringComparison]::OrdinalIgnoreCase) }
if ($running) {
    throw "xara is running: stop it first (Ctrl-C in its window), then uninstall again"
}
if (Test-Path $bin) {
    Remove-Item $bin -Recurse -Force
    Write-Host "removed $bin"
} else {
    Write-Host "xara is not installed in $bin"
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
