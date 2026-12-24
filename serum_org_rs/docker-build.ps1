# Cross-compile serum-org.exe for Windows x64 inside Docker
# Usage: pwsh -File .\docker-build.ps1 [-Clean]
# Note: kept ASCII-only so Windows PowerShell 5.1 parses it correctly.

param(
    [switch]$Clean,
    [string]$Image = "serum-org-builder",
    [string]$Target = "x86_64-pc-windows-gnu"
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
        Write-Host "[2/4] Cleaning target and image" -ForegroundColor Cyan
        if (Test-Path ".\target") { Remove-Item ".\target" -Recurse -Force }
        docker rmi $Image 2>$null | Out-Null
    }

    Write-Host "[2/4] Building toolchain image (first run downloads Rust + mingw)" -ForegroundColor Cyan
    docker build -t $Image .
    if ($LASTEXITCODE -ne 0) { throw "Image build failed" }

    Write-Host "[3/4] Cross-compiling for $Target" -ForegroundColor Cyan
    # the GUI exe is locked while running; kill it so the copy at [4/4] can overwrite
    Get-Process "serum-org-gui", "serum-org-gui-nwg", "serum-org-gui-legacy", "serum-org", "serum-org-winui" -ErrorAction SilentlyContinue |
        Stop-Process -Force -ErrorAction SilentlyContinue
    docker run --rm `
        -v "${here}:/src" `
        -v "serum_org_cargo_registry:/usr/local/cargo/registry" `
        -w /src `
        $Image `
        cargo build --release --target $Target
    if ($LASTEXITCODE -ne 0) { throw "Compile failed" }

    Write-Host "[4/4] Collecting artifacts" -ForegroundColor Cyan
    $dest = Split-Path -Parent $here
    # serum-org-gui = Slint UI (current). -nwg / -legacy are rollback builds.
    $required = @("serum-org", "serum-org-gui", "serum-org-gui-legacy")
    $optional = @("serum-org-gui-nwg")
    foreach ($name in ($required + $optional)) {
        $exe = Join-Path $here "target\$Target\release\$name.exe"
        if (-not (Test-Path $exe)) {
            if ($required -contains $name) { throw "Artifact missing: $exe" }
            Write-Host "    --  $name.exe not built, skipped" -ForegroundColor DarkGray
            continue
        }
        $out = Join-Path $dest "$name.exe"
        Copy-Item $exe $out -Force
        $kb = [math]::Round((Get-Item $out).Length / 1KB, 1)
        Write-Host "    OK  $name.exe  ($kb KB)" -ForegroundColor Green
    }
    Write-Host ""
    Write-Host "Build finished." -ForegroundColor Green
}
finally {
    Pop-Location
}
