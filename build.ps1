# Builds the self-contained exe and the installer.
# Needs the .NET 10 (or newer) SDK and Inno Setup 6.
#   .\build.ps1            -> publish\ClaudeProfiles.exe and dist\ClaudeProfiles-Setup-<versie>.exe
param([string]$Version)

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

if (-not $Version) {
    $Version = ([xml](Get-Content ClaudeProfiles.csproj)).Project.PropertyGroup.Version | Where-Object { $_ } | Select-Object -First 1
}

dotnet publish ClaudeProfiles.csproj -c Release -r win-x64 --self-contained `
    -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true -p:EnableCompressionInSingleFile=true `
    -p:Version=$Version -o publish
if ($LASTEXITCODE) { throw "dotnet publish failed" }

$iscc = @(
    (Get-Command iscc -ErrorAction SilentlyContinue).Source,
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe",
    "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
    "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 niet gevonden (winget install JRSoftware.InnoSetup)" }

& $iscc "/DAppVersion=$Version" installer\ClaudeProfiles.iss
if ($LASTEXITCODE) { throw "ISCC failed" }

Get-ChildItem dist\*.exe
