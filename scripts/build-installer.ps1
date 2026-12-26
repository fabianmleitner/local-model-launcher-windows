<#
.SYNOPSIS
    Compiles the Windows installer (dist\LocalModelLauncher-Setup-1.0.0.exe) using Inno Setup 6.
.PARAMETER SkipBuild
    Skip running cargo build --release if dist\LocalModelLauncher.exe already exists.
.PARAMETER BundleLlama
    Include dist\helpers\llama\* inside the installer (significantly increases installer size).
#>
param(
    [switch]$SkipBuild,
    [switch]$BundleLlama
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot

Push-Location $repoRoot
try {
    $exePath = Join-Path $repoRoot "dist\LocalModelLauncher.exe"
    if (-not $SkipBuild -or -not (Test-Path $exePath)) {
        & (Join-Path $PSScriptRoot "build-release.ps1")
    }

    $isccCandidates = @(
        (Get-Command iscc -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue),
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe",
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
    ) | Where-Object { $_ -and (Test-Path $_) }

    $iscc = $isccCandidates | Select-Object -First 1
    if (-not $iscc) {
        throw "Inno Setup 6 (ISCC.exe) not found. Install it via: winget install JRSoftware.InnoSetup"
    }

    $issFile = Join-Path $repoRoot "installer\LocalModelLauncher.iss"
    $argsList = @()
    if ($BundleLlama) {
        $argsList += "/DBUNDLE_LLAMA"
    }
    $argsList += $issFile

    Write-Host "==> Compiling Windows installer with Inno Setup..." -ForegroundColor Cyan
    & $iscc @argsList
    if ($LASTEXITCODE -ne 0) {
        throw "Inno Setup compiler failed with exit code $LASTEXITCODE"
    }

    $setupExe = Join-Path $repoRoot "dist\LocalModelLauncher-Setup-1.0.0.exe"
    if (Test-Path $setupExe) {
        $sizeMb = [math]::Round((Get-Item $setupExe).Length / 1MB, 2)
        Write-Host ""
        Write-Host "Installer built: $setupExe ($sizeMb MB)" -ForegroundColor Green
    }
} finally {
    Pop-Location
}
