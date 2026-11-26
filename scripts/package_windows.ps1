# Builds the ready-built Windows zip to hand to other people: the three programs, the
# installer and uninstaller, a settings example, a readme and the licence. Nobody needs
# Rust to use it.
#
#   powershell -ExecutionPolicy Bypass -File scripts\package_windows.ps1
#   (or scripts\package_windows.cmd from Command Prompt)
#
# Writes target\dist\xara-VERSION-windows-x64.zip. The C runtime is linked in statically,
# so the programs run without the Visual C++ redistributable.
$ErrorActionPreference = 'Stop'

$root = Resolve-Path (Join-Path $PSScriptRoot '..')
$manifest = Get-Content (Join-Path $root 'Cargo.toml') -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw "no version in Cargo.toml" }
$version = $Matches[1]
$name = "xara-$version-windows-x64"

Push-Location $root
$saved = $env:RUSTFLAGS
try {
    $env:RUSTFLAGS = '-C target-feature=+crt-static'
    cargo build --release --locked --target-dir target\package
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally {
    $env:RUSTFLAGS = $saved
    Pop-Location
}

$dist = Join-Path $root 'target\dist'
$stage = Join-Path $dist $name
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null

foreach ($exe in 'xara.exe', 'xara-monitor.exe', 'xara-keygen.exe') {
    Copy-Item (Join-Path $root "target\package\release\$exe") $stage
}
$win = Join-Path $root 'dist\windows'
foreach ($f in 'install.cmd', 'install.ps1', 'uninstall.cmd', 'uninstall.ps1', 'xara.conf.example', 'Setup-Guide.pdf') {
    Copy-Item (Join-Path $win $f) $stage
}
# Plain text for Notepad: Windows line ends.
function Copy-Text($from, $to) {
    $text = [IO.File]::ReadAllText($from) -replace "`r?`n", "`r`n"
    [IO.File]::WriteAllText($to, $text)
}
Copy-Text (Join-Path $win 'README-windows.txt') (Join-Path $stage 'README.txt')
Copy-Text (Join-Path $root 'LICENSE') (Join-Path $stage 'LICENSE.txt')

$zip = Join-Path $dist "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
# Entries named with "/" by hand: Windows PowerShell 5.1 (Compress-Archive and ZipFile alike)
# writes backslashes into the paths, which unzip tools other than Windows' own take as part
# of the file name.
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($f in Get-ChildItem $stage -File) {
        $entry = "$name/$($f.Name)"
        $level = [IO.Compression.CompressionLevel]::Optimal
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $f.FullName, $entry, $level)
    }
} finally {
    $archive.Dispose()
}
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
Write-Host ""
Write-Host "wrote $zip"
Write-Host "sha256 $hash"
