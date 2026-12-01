# Build the release app and package it for Windows, in dist\: the installer (creme.wxs, needs WiX 3's
# candle and light in PATH) and the portable folder dist\<package> (creme.exe), which the release
# zips. Both network variants install side by side.
# Usage: powershell -File packaging\windows\msi.ps1 [-Network mainnet|testnet]
param(
    [ValidateSet("mainnet", "testnet")]
    [string]$Network = "mainnet"
)
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..\..")
if ($env:VERSION) {
    $version = $env:VERSION
} else {
    $tag = git describe --tags --abbrev=0 --match "v*"
    if ($LASTEXITCODE -ne 0) { throw "no v* git tag found; tag a release or set VERSION" }
    $version = $tag.TrimStart("v")
}

if ($Network -eq "mainnet") {
    $package = "creme"
    $display = "Creme"
    $upgrade = "61137d5b-1ecd-4b0f-a793-19505b2187ac"
    $appGuid = "32f5b71e-5045-4bd9-a601-4ed3f7cd90b9"
    $menuGuid = "a4c18db7-dd62-4ba2-a787-fb1e0b883365"
    $linkGuid = "ca21c419-f90c-4aec-a62f-b937d62370bb"
    cargo build --release --bin creme --no-default-features --features mainnet
} else {
    $package = "creme-testnet"
    $display = "Creme Testnet"
    $upgrade = "c45f37f0-bfea-404a-8c91-ba7c3d982528"
    $appGuid = "997e2019-a190-4074-8aa0-67391b404d8e"
    $menuGuid = "3f51ae94-7648-4483-979e-a9cdcb4b3f1e"
    $linkGuid = "5f7361da-1821-485c-9985-57d3d9018e3c"
    cargo build --release --bin creme --features testnet
}
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory

New-Item -ItemType Directory -Force -Path "dist\$package" | Out-Null
Copy-Item "$target\release\creme.exe" "dist\$package\creme.exe"

$obj = Join-Path $env:TEMP "$package.wixobj"
candle -nologo -arch x64 "-dVersion=$version" "-dProductName=$display" "-dPackage=$package" `
    "-dUpgradeCode=$upgrade" "-dAppGuid=$appGuid" "-dMenuGuid=$menuGuid" "-dLinkGuid=$linkGuid" `
    "-dExe=dist\$package\creme.exe" "-dIcon=packaging\windows\creme.ico" `
    -out $obj packaging\windows\creme.wxs
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
light -nologo -out "dist\$package-$version.msi" $obj
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
