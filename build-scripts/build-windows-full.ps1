# Build a "full" Windows release: silicon-box bundled with QEMU and its DLLs.
# Needs QEMU for Windows installed and on PATH.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

# Keep the build machine's home directory out of the compiled binary.
$env:RUSTFLAGS = "$env:RUSTFLAGS --remap-path-prefix=$((Get-Location).Path)=/src --remap-path-prefix=$HOME=/build"

cargo build --release

$out = "dist/silicon-box-windows-full"
Remove-Item -Recurse -Force $out -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path "$out/bin" | Out-Null
Copy-Item target/release/silicon-box.exe "$out/bin/"

foreach ($tool in @("qemu-system-x86_64.exe", "qemu-img.exe")) {
    $found = Get-Command $tool -ErrorAction SilentlyContinue
    if (-not $found) {
        Write-Error "missing $tool on PATH - install QEMU first"
        exit 1
    }
    Copy-Item $found.Source "$out/bin/"
    $qemuDir = Split-Path $found.Source
    Copy-Item "$qemuDir/*.dll" "$out/bin/" -ErrorAction SilentlyContinue
    if (Test-Path "$qemuDir/share") {
        Copy-Item "$qemuDir/share" "$out/bin/share" -Recurse -Force
    }
}

@'
@echo off
set HERE=%~dp0
set PATH=%HERE%bin;%PATH%
"%HERE%bin\silicon-box.exe" %*
'@ | Set-Content "$out/silicon-box.cmd"

Compress-Archive -Path $out -DestinationPath "dist/silicon-box-windows-full.zip" -Force
Write-Host "built: dist/silicon-box-windows-full.zip"
