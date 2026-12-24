# build-gpui.ps1 - Build serum-org-gui-gpui.exe via Docker (route A).
# Toolchain stays inside the container (rust:bookworm + mingw, image
# "serum-org-builder"); the GPUI shader patch (vendor-gpui-pre-windows)
# removes the need for fxc.exe / wine / Windows SDK at build time.
# Usage: pwsh -File .\build-gpui.ps1 [-Clean]
# Note: kept ASCII-only so Windows PowerShell 5.1 parses it correctly.

param(
    [switch]$Clean,
    [string]$Image = "serum-org-builder",
    [string]$Target = "x86_64-pc-windows-gnu",
    [string]$GpuiKitDir = "B:\Downloads\Compressed\gpui-kit-main\gpui-kit-main"
)

$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
Push-Location $here
try {
    Write-Host "[1/4] Checking Docker engine" -ForegroundColor Cyan
    $v = docker info --format '{{.ServerVersion}}' 2>$null
    if (-not $v) { throw "Docker engine not running. Start Docker Desktop first." }
    Write-Host "      engine $v" -ForegroundColor Green

    if ($Clean) {
        Write-Host "[2/4] Cleaning gpui target artifacts" -ForegroundColor Cyan
        if (Test-Path ".\target\$Target\release\serum-org-gui-gpui.exe") {
            Remove-Item ".\target\$Target\release\serum-org-gui-gpui.exe" -Force
        }
    }

    Write-Host "[2/4] Building toolchain image" -ForegroundColor Cyan
    docker build -t $Image .
    if ($LASTEXITCODE -ne 0) { throw "Image build failed" }

    Write-Host "[3/4] Cross-compiling serum-org-gui-gpui (features=gpui)" -ForegroundColor Cyan
    Get-Process "serum-org-gui-gpui" -ErrorAction SilentlyContinue |
        Stop-Process -Force -ErrorAction SilentlyContinue
    docker run --rm `
        -v "${here}:/src" `
        -v "${GpuiKitDir}:/gpui-kit:ro" `
        -v "serum_org_cargo_registry:/usr/local/cargo/registry" `
        -w /src `
        $Image `
        cargo build --release -j 4 --target $Target --features gpui --bin serum-org-gui-gpui
    if ($LASTEXITCODE -ne 0) { throw "Compile failed" }

    Write-Host "[4/4] Collecting artifact" -ForegroundColor Cyan
    $dest = Split-Path -Parent $here
    $exe = Join-Path $here "target\$Target\release\serum-org-gui-gpui.exe"
    if (-not (Test-Path $exe)) { throw "Artifact missing: $exe" }
    $out = Join-Path $dest "serum-org-gui-gpui.exe"
    Copy-Item $exe $out -Force
    $kb = [math]::Round((Get-Item $out).Length / 1KB, 1)
    Write-Host "    OK  serum-org-gui-gpui.exe  ($kb KB)" -ForegroundColor Green
    Write-Host ""
    Write-Host "Build finished." -ForegroundColor Green
}
finally {
    Pop-Location
}
