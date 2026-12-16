# Builds the ready-built Windows zip to hand to other people: the three programs and the app,
# the installer and uninstaller, a settings example, a readme, the setup guide, the licence and
# the notices of the libraries built in. Nobody needs Rust to use it. Also writes the
# matching source zip (the committed tree), to hand out beside it.
#
#   powershell -ExecutionPolicy Bypass -File scripts\package_windows.ps1
#   (or scripts\package_windows.cmd from Command Prompt)
#
# Writes target\dist\skipwave-VERSION-windows-x64.zip and skipwave-VERSION-src.zip, and, when Inno
# Setup 6 is installed (winget install JRSoftware.InnoSetup), the same programs as a setup
# program, skipwave-VERSION-setup.exe (from dist\windows\skipwave.iss). The notices
# come from dist\windows\THIRD-PARTY-NOTICES.txt; after changing dependencies, regenerate it:
#   python scripts\third_party_notices.py > dist\windows\THIRD-PARTY-NOTICES.txt
# The C runtime is linked in statically, so the programs run without the Visual C++
# redistributable.
#
# ASIO: with LLVM installed (winget install LLVM.LLVM), the programs are built with the asio
# feature, beside the usual Windows audio. asio-sys fetches Steinberg's ASIO SDK, used under
# GPLv3, so that build is distributed under GPLv3: the zip and setup carry COPYING-GPL3.txt and
# the ASIO notices (dist\windows\THIRD-PARTY-NOTICES-asio.txt, regenerated with
#   python scripts\third_party_notices.py --asio > dist\windows\THIRD-PARTY-NOTICES-asio.txt)
# and the source zip carries the SDK it was built with. Without LLVM: no ASIO, MIT as before.
$ErrorActionPreference = 'Stop'

$root = Resolve-Path (Join-Path $PSScriptRoot '..')
$manifest = Get-Content (Join-Path $root 'Cargo.toml') -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw "no version in Cargo.toml" }
$version = $Matches[1]
$name = "skipwave-$version-windows-x64"

$llvm = @((Join-Path $env:ProgramFiles 'LLVM\bin'), $env:LIBCLANG_PATH) |
    Where-Object { $_ -and (Test-Path (Join-Path $_ 'libclang.dll')) } | Select-Object -First 1
$asio = [bool]$llvm
if (-not $asio) { Write-Warning "LLVM is not installed: building without ASIO" }

Push-Location $root
$saved = $env:CARGO_ENCODED_RUSTFLAGS, $env:LIBCLANG_PATH
# The programs name the source files they were built from, in panic messages: without the
# folders of whoever built them, which hold their Windows user name.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$flags = @('-C', 'target-feature=+crt-static',
    "--remap-path-prefix=$env:USERPROFILE=home",
    "--remap-path-prefix=$cargoHome=cargo",
    "--remap-path-prefix=$root=skipwave")
try {
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
    if ($asio) { $env:LIBCLANG_PATH = $llvm }
    $modemFeatures = if ($asio) { @('--features', 'xara/asio') } else { @() }
    $appFeatures = if ($asio) { @('--features', 'asio') } else { @() }
    cargo build --release --locked --target-dir target\package @modemFeatures
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
    # The app is its own workspace, so its window libraries stay out of the modem's build.
    cargo build --release --locked --manifest-path app\Cargo.toml --target-dir target\package-app @appFeatures
    if ($LASTEXITCODE -ne 0) { throw "cargo build of the app failed" }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS, $env:LIBCLANG_PATH = $saved
    Pop-Location
}

$dist = Join-Path $root 'target\dist'
$stage = Join-Path $dist $name
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null

foreach ($exe in 'skipwave.exe', 'skipwave-monitor.exe', 'skipwave-keygen.exe') {
    Copy-Item (Join-Path $root "target\package\release\$exe") $stage
}
Copy-Item (Join-Path $root 'target\package-app\release\skipwave-app.exe') $stage
$win = Join-Path $root 'dist\windows'
foreach ($f in 'install.cmd', 'install.ps1', 'uninstall.cmd', 'uninstall.ps1', 'skipwave.conf.example', 'Setup-Guide.pdf') {
    Copy-Item (Join-Path $win $f) $stage
}
# Plain text for Notepad: Windows line ends.
function Copy-Text($from, $to) {
    $text = [IO.File]::ReadAllText($from) -replace "`r?`n", "`r`n"
    [IO.File]::WriteAllText($to, $text)
}
Copy-Text (Join-Path $win 'README-windows.txt') (Join-Path $stage 'README.txt')
Copy-Text (Join-Path $win 'WHATS-NEW.txt') (Join-Path $stage 'WHATS-NEW.txt')
Copy-Text (Join-Path $root 'LICENSE') (Join-Path $stage 'LICENSE.txt')
if ($asio) {
    Copy-Text (Join-Path $win 'THIRD-PARTY-NOTICES-asio.txt') (Join-Path $stage 'THIRD-PARTY-NOTICES.txt')
    Copy-Text (Join-Path $win 'COPYING-GPL3.txt') (Join-Path $stage 'COPYING-GPL3.txt')
} else {
    Copy-Text (Join-Path $win 'THIRD-PARTY-NOTICES.txt') (Join-Path $stage 'THIRD-PARTY-NOTICES.txt')
}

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
    $icon = Get-ChildItem (Join-Path $root 'target\package-app\release\build') -Filter skipwave.ico -Recurse |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $icon) { throw "no skipwave.ico from the app's build" }
    & $iscc /Q "/DVersion=$version" "/DStage=$stage" "/DIcon=$($icon.FullName)" "/DOutDir=$dist" (Join-Path $win 'skipwave.iss')
    if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed" }
    $setup = Join-Path $dist "skipwave-$version-setup.exe"
    Write-Host "wrote $setup"
    Write-Host "sha256 $((Get-FileHash $setup -Algorithm SHA256).Hash.ToLower())"
} else {
    Write-Warning "Inno Setup 6 is not installed: no setup program, only the zip"
}

# The source of what was built: the committed tree. Uncommitted changes are not in it.
$src = Join-Path $dist "skipwave-$version-src.zip"
if (Test-Path $src) { Remove-Item $src -Force }
Push-Location $root
try {
    if (git status --porcelain) { Write-Warning "uncommitted changes: the source zip holds the last commit, not them" }
    git archive --format=zip --prefix="skipwave-$version-src/" -o $src HEAD
    if ($LASTEXITCODE -ne 0) { throw "git archive failed" }
} finally {
    Pop-Location
}
if ($asio) {
    # The ASIO SDK the programs were built with (asio-sys fetched it), so the source zip is the
    # complete source the GPLv3 asks for. Build with it: set CPAL_ASIO_DIR to that folder.
    $sdk = @($env:CPAL_ASIO_DIR, (Join-Path $env:TEMP 'asio_sdk')) |
        Where-Object { $_ -and (Test-Path (Join-Path $_ 'common\asio.h')) } | Select-Object -First 1
    if (-not $sdk) { throw "built with ASIO but its SDK was not found (CPAL_ASIO_DIR or %TEMP%\asio_sdk)" }
    $archive = [IO.Compression.ZipFile]::Open($src, [IO.Compression.ZipArchiveMode]::Update)
    try {
        foreach ($f in Get-ChildItem $sdk -File -Recurse) {
            $entry = "skipwave-$version-src/asio_sdk/" + $f.FullName.Substring($sdk.Length).TrimStart('\').Replace('\', '/')
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $f.FullName, $entry)
        }
    } finally {
        $archive.Dispose()
    }
}
Write-Host "wrote $src$(if ($asio) { ' (with the ASIO SDK)' })"
