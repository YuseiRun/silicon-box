# Build the silicon-box TUI on Windows (PowerShell).
#
# Needs the Rust MSVC toolchain:
#   winget install Rustlang.Rustup
#   (plus "Desktop development with C++" from the Visual Studio Build Tools)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

# Keep the build machine's home directory out of the compiled binary.
$env:RUSTFLAGS = "$env:RUSTFLAGS --remap-path-prefix=$((Get-Location).Path)=/src --remap-path-prefix=$HOME=/build"

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Error "cargo not found - install Rust from https://rustup.rs"
    exit 1
}

cargo build --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force -Path dist | Out-Null
Copy-Item target/release/silicon-box.exe dist/silicon-box-windows-x86_64.exe
Write-Host "built: dist/silicon-box-windows-x86_64.exe"
