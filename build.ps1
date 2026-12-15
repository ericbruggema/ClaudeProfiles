# Builds the exe and the installer.
# Needs Rust (stable, x86_64-pc-windows-msvc) and Inno Setup 6.
#   .\build.ps1            -> publish\ClaudeProfiles.exe and dist\ClaudeProfiles-Setup-<versie>.exe
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# The version comes from Cargo.toml.
$Version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value

cargo build --release
if ($LASTEXITCODE) { throw "cargo build failed" }

New-Item -ItemType Directory -Force publish | Out-Null
Copy-Item target\release\ClaudeProfiles.exe publish\ClaudeProfiles.exe -Force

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
