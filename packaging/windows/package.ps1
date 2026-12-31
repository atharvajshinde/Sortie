# Builds Sortie's Windows release into target/dist/:
#   - sortie-<version>-windows-x86_64-setup.exe  (small Sortie setup program)
#   - sortie-windows-x86_64.manifest             (file hashes and byte ranges)
#   - sortie-windows-x86_64.files                (individually compressed files)
#   - sortie-<version>-windows-x86_64.zip        (full offline archive)
#
# Usage: powershell -ExecutionPolicy Bypass -File packaging\windows\package.ps1
param([string]$Python = "python")
$ErrorActionPreference = "Stop"
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
Set-Location $root

function Assert-Success($what) {
    if ($LASTEXITCODE -ne 0) { throw "$what failed ($LASTEXITCODE)" }
}

if (git status --porcelain) { Write-Warning "This folder has uncommitted changes, and the package will contain them." }
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(.*)"').Groups[1].Value
$work = "$root\target\package"
$stage = "$work\sortie-$version-windows-x86_64"
$dist = "$root\target\dist"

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
    cargo build --release --locked --target-dir "$work\build" -p sortie-app -p sortie-net -p sortie-setup
    Assert-Success "the build"
} finally {
    Remove-Item Env:CARGO_ENCODED_RUSTFLAGS, Env:CARGO_PROFILE_RELEASE_STRIP, Env:SORTIE_WINDOWED, Env:CMAKE_TOOLCHAIN_FILE, Env:CL
}

if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force "$stage\licences", $dist | Out-Null
Copy-Item "$work\build\release\sortie.exe", "$work\build\release\sortie-server.exe", "$work\build\release\sortie-setup.exe", "$PSScriptRoot\README.txt" $stage
Copy-Item -Recurse data "$stage\data"
Copy-Item LICENSE-MIT, LICENSE-APACHE, NOTICE, assets\CREDITS.md "$stage\licences"
$env:PYTHONUTF8 = "1"
# cmd writes the bytes as they are; PowerShell would change the encoding.
cmd /c "`"$Python`" packaging\third_party.py > `"$stage\licences\THIRD-PARTY.txt`""
Assert-Success "collecting the licences"

# Pack the per-file compressed blob and manifest used by setup and in-game updates.
# Use Start-Process -Wait because SORTIE_WINDOWED builds a GUI-subsystem binary.
$pack = Start-Process -FilePath "$work\build\release\sortie-setup.exe" `
    -ArgumentList @("--pack-release", $stage, $dist, $version, "windows-x86_64") `
    -Wait -PassThru
if ($pack.ExitCode -ne 0) { throw "packing delta release failed ($($pack.ExitCode))" }

# Ship the standalone setup executable.
Copy-Item "$work\build\release\sortie-setup.exe" "$dist\sortie-$version-windows-x86_64-setup.exe"

# Ship a full offline archive that also contains .sortie-manifest so it can self-update later.
Copy-Item "$dist\sortie-windows-x86_64.manifest" "$stage\.sortie-manifest"
$zip = "$dist\sortie-$version-windows-x86_64.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path "$stage" -DestinationPath $zip -CompressionLevel Optimal
Get-ChildItem $dist
