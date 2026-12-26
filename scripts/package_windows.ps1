# Build and package Vet for Windows (portable .zip + SHA256SUMS + manifest).
# Usage (from the repository root in PowerShell):
#   powershell -ExecutionPolicy Bypass -File .\scripts\package_windows.ps1
# Optional: pass -NoGpu to build the software tiny-skia fallback binary instead of wgpu.
# Optional: pass -SkipTests when tests have already been run in CI.

param(
    [switch]$NoGpu,
    [switch]$SkipTests,
    [string]$OutDir = "target\dist"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot

try {
    $Version = (Select-String -Path "Cargo.toml" -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches.Groups[1].Value
    if (-not $Version) { throw "Could not determine version from Cargo.toml" }

    if (-not $SkipTests) {
        Write-Host "Running workspace tests..."
        cargo test --workspace --locked
    }

    Write-Host "Building Vet $Version for Windows..."
    if ($NoGpu) {
        cargo build --release -p vet --no-default-features --locked
    } else {
        cargo build --release -p vet --locked
    }

    $BinPath = Join-Path $RepoRoot "target\release\vet.exe"
    if (-not (Test-Path $BinPath)) { throw "Expected binary not found at $BinPath" }

    Write-Host "Verifying --help and --paths..."
    & $BinPath --help | Out-Null
    $PathsOut = (& $BinPath --paths) -join "`n"
    if (-not ($PathsOut -match "app_id=com\.vet\.app")) {
        throw "Unexpected --paths output: $PathsOut"
    }

    $Arch = if ([Environment]::Is64BitOperatingSystem) { "x86_64" } else { "x86" }
    $Suffix = if ($NoGpu) { "-software" } else { "" }
    $PkgName = "vet-$Version-windows-$Arch$Suffix"
    $OutPath = Join-Path $RepoRoot $OutDir
    $StageDir = Join-Path $OutPath $PkgName
    $ZipName = "$PkgName.zip"
    $ZipPath = Join-Path $OutPath $ZipName

    New-Item -ItemType Directory -Force -Path $OutPath | Out-Null
    if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
    if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

    Copy-Item $BinPath (Join-Path $StageDir "vet.exe")
    Copy-Item (Join-Path $RepoRoot "README.md") (Join-Path $StageDir "README.md")
    if (Test-Path (Join-Path $RepoRoot "LICENSE")) {
        Copy-Item (Join-Path $RepoRoot "LICENSE") (Join-Path $StageDir "LICENSE")
    }
    if (Test-Path (Join-Path $RepoRoot "packaging\THIRD_PARTY_NOTICES.md")) {
        Copy-Item (Join-Path $RepoRoot "packaging\THIRD_PARTY_NOTICES.md") (Join-Path $StageDir "THIRD_PARTY_NOTICES.md")
    }

    Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath -CompressionLevel Optimal
    Remove-Item -Recurse -Force $StageDir

    $Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    "$Hash  $ZipName" | Set-Content -Encoding Ascii (Join-Path $OutPath "SHA256SUMS")

    $ManifestContent = @"
channel=stable
platform=windows
arch=$Arch
version=$Version
artifact=$ZipName
sha256=$Hash
---
Vet $Version Windows release archive.
"@
    $ManifestPath = Join-Path $OutPath "vet-windows-$Arch$Suffix.manifest"
    $ManifestContent | Set-Content -Encoding Utf8 $ManifestPath

    Write-Host "Packaged successfully:"
    Write-Host "  Archive:  $ZipPath"
    Write-Host "  Manifest: $ManifestPath"
    Write-Host "  SHA-256:  $Hash"
}
finally {
    Pop-Location
}
