# Vet (Very Easy Terminal) installer & updater script for Windows 10/11.
# Run in PowerShell:
#   irm https://raw.githubusercontent.com/dawiisss/vet/main/install.ps1 | iex

$ErrorActionPreference = "Stop"

$RepoOwner = "dawiisss"
$RepoName = "vet"
$FallbackVersion = "2.0.0"

Write-Host "=== Vet (Very Easy Terminal) Windows Installer ===" -ForegroundColor Cyan

# 1. Resolve latest release tag from GitHub API
$TagName = ""
try {
    $Release = Invoke-RestMethod -Uri "https://api.github.com/repos/$RepoOwner/$RepoName/releases/latest" -Headers @{ "User-Agent" = "vet-installer" }
    $TagName = $Release.tag_name
} catch {
    Write-Host "Could not query GitHub API; falling back to v$FallbackVersion." -ForegroundColor Yellow
}

if ([string]::IsNullOrWhiteSpace($TagName)) {
    $Version = $FallbackVersion
    $TagName = "v$FallbackVersion"
} else {
    $Version = $TagName.TrimStart('v')
    Write-Host "Found latest release: $TagName" -ForegroundColor Green
}

$Arch = if ([Environment]::Is64BitOperatingSystem) { "x86_64" } else { "x86" }
$ZipName = "vet-$Version-windows-$Arch.zip"
$BaseUrl = "https://github.com/$RepoOwner/$RepoName/releases/download/$TagName"
$ZipUrl = "$BaseUrl/$ZipName"
$ShaUrl = "$BaseUrl/SHA256SUMS-vet-windows.txt"

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("vet-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $ZipName
    Write-Host "Downloading $ZipUrl..."
    Invoke-WebRequest -Uri $ZipUrl -OutFile $ZipPath -UseBasicParsing

    # Verify SHA-256 if checksum manifest is published
    try {
        $ShaText = (Invoke-WebRequest -Uri $ShaUrl -UseBasicParsing).Content
        $Match = ($ShaText -split "`r?`n") | Where-Object { $_ -match ([regex]::Escape($ZipName) + '$') } | Select-Object -First 1
        if ($Match) {
            $Expected = ($Match.Trim() -split '\s+')[0].ToLowerInvariant()
            $Actual = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($Actual -ne $Expected) {
                throw "SHA-256 mismatch for $ZipName (expected $Expected, got $Actual)"
            }
            Write-Host "SHA-256 verified ($ZipName)." -ForegroundColor Green
        }
    } catch {
        if ($_.Exception.Message -like "SHA-256 mismatch*") { throw }
    }

    $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Vet"
    $Existing = Test-Path (Join-Path $InstallDir "vet.exe")
    if ($Existing) {
        Write-Host "Updating existing Vet installation in $InstallDir..." -ForegroundColor Cyan
    } else {
        Write-Host "Installing Vet $TagName to $InstallDir..." -ForegroundColor Cyan
    }

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Expand-Archive -Path $ZipPath -DestinationPath $InstallDir -Force

    # Add install directory to current user's PATH if not present
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $PathParts = if ($UserPath) { $UserPath -split ';' | Where-Object { $_ } } else { @() }
    if (-not ($PathParts | Where-Object { $_.TrimEnd('\') -ieq $InstallDir.TrimEnd('\') })) {
        $NewPath = (($PathParts + $InstallDir) -join ';')
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        $env:Path = "$InstallDir;$env:Path"
        Write-Host "Added $InstallDir to your user PATH." -ForegroundColor Green
    }

    # Create or update Start Menu shortcut
    try {
        $StartMenuDir = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
        $ShortcutPath = Join-Path $StartMenuDir "Vet.lnk"
        $Wsh = New-Object -ComObject WScript.Shell
        $Shortcut = $Wsh.CreateShortcut($ShortcutPath)
        $Shortcut.TargetPath = Join-Path $InstallDir "vet.exe"
        $Shortcut.WorkingDirectory = $env:USERPROFILE
        $Shortcut.Description = "Vet — GPU-Accelerated Terminal and Developer Workspace"
        $Shortcut.Save()
    } catch {
        Write-Host "Note: Could not create Start Menu shortcut ($($_.Exception.Message))." -ForegroundColor Yellow
    }

    Write-Host ""
    Write-Host "Vet $TagName installed successfully!" -ForegroundColor Green
    Write-Host "Launch 'vet' from a new terminal or open Vet from the Start Menu."
}
finally {
    if (Test-Path $TmpDir) {
        Remove-Item -Recurse -Force $TmpDir
    }
}
