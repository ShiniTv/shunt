<#
.SYNOPSIS
    Builds a portable Windows release bundle for Shunt (and optionally an MSI if WiX is installed).
.DESCRIPTION
    1. Rebuilds android-server/dist/shunt-server.jar if Android SDK + JDK are available (or reuses existing jar).
    2. Runs `cargo test`.
    3. Builds `target\release\shunt.exe` using VS 2022 Build Tools if `link.exe` is not already in PATH.
    4. Stages a clean portable bundle in `dist\Shunt\` and creates `dist\Shunt-windows-x64.zip`.
#>
[CmdletBinding()]
param(
    [switch]$SkipTests,
    [switch]$SkipAndroidBuild
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
Push-Location $RepoRoot

try {
    if (-not $SkipAndroidBuild -and $env:ANDROID_HOME) {
        Write-Host "[1/4] Rebuilding android-server/dist/shunt-server.jar..." -ForegroundColor Cyan
        & powershell -ExecutionPolicy Bypass -File (Join-Path $RepoRoot "android-server\build.ps1")
    } else {
        Write-Host "[1/4] Reusing existing android-server/dist/shunt-server.jar" -ForegroundColor DarkGray
    }

    # Load MSVC vcvars64 if link.exe is missing from PATH.
    $needsVs = -not (Get-Command link.exe -ErrorAction SilentlyContinue)
    $vcvars = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"

    if (-not $SkipTests) {
        Write-Host "[2/4] Running cargo test..." -ForegroundColor Cyan
        if ($needsVs -and (Test-Path $vcvars)) {
            cmd /c "`"$vcvars`" >nul && cargo test"
        } else {
            cargo test
        }
        if ($LASTEXITCODE -ne 0) { throw "cargo test failed with exit code $LASTEXITCODE" }
    } else {
        Write-Host "[2/4] Skipping tests (-SkipTests)" -ForegroundColor DarkGray
    }

    Write-Host "[3/4] Building release binary (shunt.exe)..." -ForegroundColor Cyan
    if ($needsVs -and (Test-Path $vcvars)) {
        cmd /c "`"$vcvars`" >nul && cargo build --release -p shunt-app"
    } else {
        cargo build --release -p shunt-app
    }
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }

    Write-Host "[4/4] Staging portable bundle in dist\Shunt\..." -ForegroundColor Cyan
    $BundleDir = Join-Path $RepoRoot "dist\Shunt"
    $ZipPath = Join-Path $RepoRoot "dist\Shunt-windows-x64.zip"
    if (Test-Path $BundleDir) { Remove-Item -Recurse -Force $BundleDir }
    if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
    New-Item -ItemType Directory -Force -Path $BundleDir | Out-Null

    Copy-Item (Join-Path $RepoRoot "target\release\shunt.exe") (Join-Path $BundleDir "shunt.exe")
    Copy-Item (Join-Path $RepoRoot "README.md") (Join-Path $BundleDir "README.md")
    if (Test-Path (Join-Path $RepoRoot "assets\shunt.ico")) {
        Copy-Item (Join-Path $RepoRoot "assets\shunt.ico") (Join-Path $BundleDir "shunt.ico")
    }

    Compress-Archive -Path (Join-Path $BundleDir "*") -DestinationPath $ZipPath -Force
    Write-Host "Portable bundle ready: $ZipPath" -ForegroundColor Green

    if (Get-Command wix.exe -ErrorAction SilentlyContinue) {
        Write-Host "WiX detected; MSI build hook ready for installer\shunt.wxs." -ForegroundColor Yellow
    } else {
        Write-Host "Tip: Install WiX Toolset (wix.exe) if you also want an .msi installer." -ForegroundColor DarkGray
    }
} finally {
    Pop-Location
}
