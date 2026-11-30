# Builds the ready-built Windows zip to hand to other people: the three programs and the app,
# the installer and uninstaller, a settings example, a readme, the setup guide, the licence and
# the notices of the libraries built in. Nobody needs Rust to use it. Also writes the
# matching source zip (the committed tree), to hand out beside it.
#
#   powershell -ExecutionPolicy Bypass -File scripts\package_windows.ps1
#   (or scripts\package_windows.cmd from Command Prompt)
#
# Writes target\dist\xara-VERSION-windows-x64.zip and xara-VERSION-src.zip, and, when Inno
# Setup 6 is installed (winget install JRSoftware.InnoSetup), the same programs as a setup
# program, xara-VERSION-setup.exe (from dist\windows\xara.iss). The notices
# come from dist\windows\THIRD-PARTY-NOTICES.txt; after changing dependencies, regenerate it:
#   python scripts\third_party_notices.py > dist\windows\THIRD-PARTY-NOTICES.txt
# The C runtime is linked in statically, so the programs run without the Visual C++
# redistributable.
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
    # The app is its own workspace, so its window libraries stay out of the modem's build.
    cargo build --release --locked --manifest-path app\Cargo.toml --target-dir target\package-app
    if ($LASTEXITCODE -ne 0) { throw "cargo build of the app failed" }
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
Copy-Item (Join-Path $root 'target\package-app\release\xara-app.exe') $stage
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
Copy-Text (Join-Path $win 'THIRD-PARTY-NOTICES.txt') (Join-Path $stage 'THIRD-PARTY-NOTICES.txt')

$zip = Join-Path $dist "$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
# Entries named with "/" by hand: Windows PowerShell 5.1 (Compress-Archive and ZipFile alike)
# writes backslashes into the paths, which unzip tools other than Windows' own take as part
# of the file name.
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($f in Get-ChildItem $stage -File -Recurse) {
        $entry = "$name/" + $f.FullName.Substring($stage.Length + 1).Replace('\', '/')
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

# The setup program, from the same files, when Inno Setup 6 is installed.
$iscc = @(
    (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
    (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
    (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')
) | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($iscc) {
    # The app's build script draws the icon; take the one from this build.
    $icon = Get-ChildItem (Join-Path $root 'target\package-app\release\build') -Filter xara.ico -Recurse |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $icon) { throw "no xara.ico from the app's build" }
    & $iscc /Q "/DVersion=$version" "/DStage=$stage" "/DIcon=$($icon.FullName)" "/DOutDir=$dist" (Join-Path $win 'xara.iss')
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed" }
    $setup = Join-Path $dist "xara-$version-setup.exe"
    Write-Host "wrote $setup"
    Write-Host "sha256 $((Get-FileHash $setup -Algorithm SHA256).Hash.ToLower())"
} else {
    Write-Warning "Inno Setup 6 is not installed: no setup program, only the zip"
}

# The source of what was built: the committed tree. Uncommitted changes are not in it.
$src = Join-Path $dist "xara-$version-src.zip"
if (Test-Path $src) { Remove-Item $src -Force }
Push-Location $root
try {
    if (git status --porcelain) { Write-Warning "uncommitted changes: the source zip holds the last commit, not them" }
    git archive --format=zip --prefix="xara-$version-src/" -o $src HEAD
    if ($LASTEXITCODE -ne 0) { throw "git archive failed" }
} finally {
    Pop-Location
}
Write-Host "wrote $src"
