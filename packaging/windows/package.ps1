# Builds the Windows installer into target/dist/.
# Usage: powershell -ExecutionPolicy Bypass -File packaging\windows\package.ps1
#
# Needs what a normal build needs (Rust, Visual Studio's C++ tools, CMake), and
# Python 3 for the licence texts. Inno Setup is downloaded into target/ once.
# Whoever installs the game needs none of these.
param([string]$Python = "python")
$ErrorActionPreference = "Stop"
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
Set-Location $root

function Assert-Success($what) {
    if ($LASTEXITCODE -ne 0) { throw "$what failed ($LASTEXITCODE)" }
}

$inno = @{
    Url    = "https://github.com/jrsoftware/issrc/releases/download/is-6_7_3/innosetup-6.7.3.exe"
    Sha256 = "9C73C3BAE7ED48D44112A0F48E66742C00090BDB5BEF71D9D3C056C66E97B732"
}
if (git status --porcelain) { Write-Warning "This folder has uncommitted changes, and the installer will contain them." }
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(.*)"').Groups[1].Value
$work = "$root\target\package"
$stage = "$work\stage"
$dist = "$root\target\dist"
$iscc = "$root\target\tools\inno\ISCC.exe"

if (-not (Test-Path $iscc)) {
    New-Item -ItemType Directory -Force "$root\target\tools" | Out-Null
    $setup = "$root\target\tools\innosetup.exe"
    curl.exe -fsSL -o $setup $inno.Url
    Assert-Success "downloading Inno Setup"
    if ((Get-FileHash $setup).Hash -ne $inno.Sha256) { throw "Inno Setup has the wrong checksum" }
    # Portable: nothing is registered on this computer.
    Start-Process $setup -Wait -ArgumentList "/PORTABLE=1", "/CURRENTUSER", "/VERYSILENT", `
        "/SUPPRESSMSGBOXES", "`"/DIR=$root\target\tools\inno`""
}

# The C runtime is built in, so players need no Visual C++ package. The folders
# of whoever builds do not belong in the programs.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$flags = "-Ctarget-feature=+crt-static", "--remap-path-prefix=$cargoHome=/cargo", "--remap-path-prefix=$root=/sortie"
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
$env:CARGO_PROFILE_RELEASE_STRIP = "symbols"
$env:SORTIE_WINDOWED = "1"
$env:CMAKE_TOOLCHAIN_FILE = "$PSScriptRoot\toolchain.cmake" -replace '\\', '/'
$env:CL = "`"/d1trimfile:$cargoHome`"" # the same for SDL's C code
try {
    cargo build --release --locked --target-dir "$work\build" -p sortie-app -p sortie-net
    Assert-Success "the build"
} finally {
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS, Env:CARGO_PROFILE_RELEASE_STRIP, Env:SORTIE_WINDOWED, Env:CMAKE_TOOLCHAIN_FILE, Env:CL
}

if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force "$stage\licences", $dist | Out-Null
Copy-Item "$work\build\release\sortie.exe", "$work\build\release\sortie-server.exe", "$PSScriptRoot\README.txt" $stage
Copy-Item -Recurse data "$stage\data"
Copy-Item LICENSE-MIT, LICENSE-APACHE, NOTICE, assets\CREDITS.md "$stage\licences"
$env:PYTHONUTF8 = "1"
# cmd writes the bytes as they are; PowerShell would change the encoding.
cmd /c "`"$Python`" packaging\third_party.py > `"$stage\licences\THIRD-PARTY.txt`""
Assert-Success "collecting the licences"

& $iscc /Qp "/DVersion=$version" "/DStage=$stage" "/DDist=$dist" "$PSScriptRoot\sortie.iss"
Assert-Success "Inno Setup"
Get-ChildItem $dist
