<#
.SYNOPSIS
    Downloads prebuilt llama.cpp (llama-server.exe) for Windows into Vendor\llama\.

.PARAMETER Backend
    Choose the compute backend:
      - cuda   : NVIDIA CUDA 12.4 (best for NVIDIA GPUs; also supports hybrid GPU + RAM offload via --n-gpu-layers)
      - vulkan : Universal GPU acceleration (NVIDIA, AMD, Intel) + RAM offload
      - cpu    : Pure CPU / System RAM hosting (no GPU drivers required)

.PARAMETER ReleaseTag
    Optional llama.cpp release tag (e.g. "b5000"). Defaults to the latest release.

.EXAMPLE
    .\scripts\bootstrap-llama.ps1 -Backend cuda
    .\scripts\bootstrap-llama.ps1 -Backend cpu
#>
param(
    [ValidateSet("cuda", "vulkan", "cpu")]
    [string]$Backend = "cuda",

    [string]$ReleaseTag = "latest"
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

$repoRoot = Split-Path -Parent $PSScriptRoot
$vendorDir = Join-Path $repoRoot "Vendor\llama"
$tmpDir = Join-Path $repoRoot "Vendor\_tmp"

Write-Host "==> Fetching llama.cpp release metadata ($ReleaseTag)..." -ForegroundColor Cyan
$headers = @{ "User-Agent" = "LocalModelLauncher-Windows" }
if ($ReleaseTag -eq "latest") {
    $releases = Invoke-RestMethod -Uri "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10" -Headers $headers
    $release = $releases | Where-Object { $_.assets | Where-Object { $_.name -match "bin-win-" } } | Select-Object -First 1
    if (-not $release) { throw "Could not find a recent llama.cpp release with Windows binaries." }
} else {
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/ggml-org/llama.cpp/releases/tags/$ReleaseTag" -Headers $headers
}
$tag = $release.tag_name
Write-Host "    Release: $tag" -ForegroundColor Gray

$assets = $release.assets
$downloads = @()

switch ($Backend) {
    "cuda" {
        # Detect highest CUDA version supported by the installed NVIDIA driver (e.g. 13.5 on RTX 50-series)
        $preferCuda13 = $false
        if (Get-Command nvidia-smi -ErrorAction SilentlyContinue) {
            $smi = (& nvidia-smi 2>$null | Out-String)
            if ($smi -match "CUDA (?:UMD )?Version:\s*(\d+)\.(\d+)") {
                $maj = [int]$Matches[1]
                $min = [int]$Matches[2]
                if ($maj -gt 13 -or ($maj -eq 13 -and $min -ge 5)) {
                    $preferCuda13 = $true
                }
            }
        }

        if ($preferCuda13) {
            $main = $assets | Where-Object { $_.name -match "^llama-.*bin-win-cuda-13\.5-x64\.zip$" } | Select-Object -First 1
            $cudart = $assets | Where-Object { $_.name -match "^cudart-llama-bin-win-cuda-13\.5-x64\.zip$" } | Select-Object -First 1
        }
        if (-not $main) {
            $main = $assets | Where-Object { $_.name -match "^llama-.*bin-win-cuda-12\.4-x64\.zip$" } | Select-Object -First 1
            $cudart = $assets | Where-Object { $_.name -match "^cudart-llama-bin-win-cuda-12\.4-x64\.zip$" } | Select-Object -First 1
        }
        if (-not $main) {
            $main = $assets | Where-Object { $_.name -match "^llama-.*bin-win-cuda.*-x64\.zip$" } | Select-Object -First 1
            $cudart = $assets | Where-Object { $_.name -match "^cudart-llama-bin-win-cuda.*-x64\.zip$" } | Select-Object -First 1
        }
        if (-not $main) { throw "Could not find Windows CUDA x64 asset in llama.cpp release $tag." }
        $downloads += $main
        if ($cudart) { $downloads += $cudart }
    }
    "vulkan" {
        $main = $assets | Where-Object { $_.name -match "bin-win-vulkan-x64\.zip$" } | Select-Object -First 1
        if (-not $main) { throw "Could not find Windows Vulkan x64 asset in llama.cpp release $tag." }
        $downloads += $main
    }
    "cpu" {
        $main = $assets | Where-Object { $_.name -match "bin-win-cpu-x64\.zip$" } | Select-Object -First 1
        if (-not $main) {
            $main = $assets | Where-Object { $_.name -match "bin-win-avx2-x64\.zip$" } | Select-Object -First 1
        }
        if (-not $main) { throw "Could not find Windows CPU x64 asset in llama.cpp release $tag." }
        $downloads += $main
    }
}

if (Test-Path $tmpDir) { Remove-Item -Recurse -Force $tmpDir }
if (Test-Path $vendorDir) { Remove-Item -Recurse -Force $vendorDir }
New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null
New-Item -ItemType Directory -Force -Path $vendorDir | Out-Null

foreach ($asset in $downloads) {
    $zipPath = Join-Path $tmpDir $asset.name
    Write-Host "==> Downloading $($asset.name)..." -ForegroundColor Cyan
    if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
        & curl.exe -fL --retry 3 -A "LocalModelLauncher-Windows" -o $zipPath $asset.browser_download_url
        if ($LASTEXITCODE -ne 0) { throw "curl.exe failed to download $($asset.name)" }
    } else {
        Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zipPath -Headers $headers
    }
    Write-Host "==> Extracting $($asset.name)..." -ForegroundColor Cyan
    Expand-Archive -Path $zipPath -DestinationPath $vendorDir -Force
}

Remove-Item -Recurse -Force $tmpDir

$serverExe = Join-Path $vendorDir "llama-server.exe"
if (-not (Test-Path $serverExe)) {
    # Some archives nest files inside a subdirectory; flatten if needed.
    $found = Get-ChildItem -Path $vendorDir -Filter "llama-server.exe" -Recurse | Select-Object -First 1
    if ($found) {
        Get-ChildItem -Path $found.Directory.FullName | Move-Item -Destination $vendorDir -Force
    }
}

if (-not (Test-Path $serverExe)) {
    throw "llama-server.exe was not found after extraction in $vendorDir."
}

Write-Host ""
Write-Host "Ready! llama-server.exe ($Backend, $tag) installed at:" -ForegroundColor Green
Write-Host "  $serverExe" -ForegroundColor White
