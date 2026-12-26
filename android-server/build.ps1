# Builds `android-server/dist/shunt-server.jar` (tiny DEX jar for Android `app_process`).
$ErrorActionPreference = "Stop"

$jdk = (Get-ChildItem "C:\Program Files\Microsoft" -Directory -Filter "jdk-17*" | Select-Object -First 1 -ExpandProperty FullName)
if (-not $jdk) { throw "OpenJDK 17 not found under C:\Program Files\Microsoft" }

$sdk = "$env:LOCALAPPDATA\Android\Sdk"
$androidJar = "$sdk\platforms\android-33\android.jar"
$d8 = "$sdk\build-tools\34.0.0\d8.bat"

if (-not (Test-Path $androidJar)) { throw "Missing $androidJar" }
if (-not (Test-Path $d8)) { throw "Missing $d8" }

$env:JAVA_HOME = $jdk
$env:PATH = "$jdk\bin;$env:PATH"

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$classes = "$root\build\classes"
$dist = "$root\dist"

Remove-Item -Recurse -Force "$root\build", $dist -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $classes, $dist | Out-Null

$sources = Get-ChildItem -Path "$root\src" -Recurse -Filter "*.java" | Select-Object -ExpandProperty FullName
Write-Output "Compiling $($sources.Count) Java sources..."
& "$jdk\bin\javac.exe" --release 11 -cp $androidJar -d $classes $sources
if ($LASTEXITCODE -ne 0) { throw "javac failed" }

$classFiles = Get-ChildItem -Path $classes -Recurse -Filter "*.class" | Select-Object -ExpandProperty FullName
Write-Output "Dexing with d8 -> shunt-server.jar..."
& $d8 --min-api 29 --lib $androidJar --output "$dist\shunt-server.jar" $classFiles
if ($LASTEXITCODE -ne 0) { throw "d8 failed" }

$sizeKb = [Math]::Round((Get-Item "$dist\shunt-server.jar").Length / 1KB, 1)
Write-Output "Built $dist\shunt-server.jar ($sizeKb KB)"
