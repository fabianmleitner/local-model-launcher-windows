<#
.SYNOPSIS
    Builds a compact single-binary release of LocalModelLauncher.exe into dist\.
#>
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    Write-Host "==> Building LocalModelLauncher (release)..." -ForegroundColor Cyan
    cargo build --release

    $distDir = Join-Path $repoRoot "dist"
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null

    $builtExe = Join-Path $repoRoot "target\release\LocalModelLauncher.exe"
    $destExe = Join-Path $distDir "LocalModelLauncher.exe"
    Copy-Item -Path $builtExe -Destination $destExe -Force

    $vendorLlama = Join-Path $repoRoot "Vendor\llama"
    if (Test-Path (Join-Path $vendorLlama "llama-server.exe")) {
        $destHelper = Join-Path $distDir "helpers\llama"
        New-Item -ItemType Directory -Force -Path $destHelper | Out-Null
        Copy-Item -Path (Join-Path $vendorLlama "*") -Destination $destHelper -Recurse -Force
        Write-Host "==> Copied llama-server helpers to dist\helpers\llama\" -ForegroundColor Gray
    }

    $sizeMb = [math]::Round((Get-Item $destExe).Length / 1MB, 2)
    Write-Host ""
    Write-Host "Built: $destExe ($sizeMb MB)" -ForegroundColor Green
} finally {
    Pop-Location
}
