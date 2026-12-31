$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    cargo build --release --locked -j 6 --quiet
    if ($LASTEXITCODE) { throw 'Build failed.' }
    rustc --edition 2021 tools\embed_icon.rs -o target\embed_icon.exe
    if ($LASTEXITCODE) { throw 'Icon tool build failed.' }
    Copy-Item target\release\PersonalVPN.exe target\PersonalVPN.exe -Force
    & .\target\embed_icon.exe target\PersonalVPN.exe
    if ($LASTEXITCODE) { throw 'Icon packaging failed.' }
    Copy-Item target\PersonalVPN.exe .\PersonalVPN.exe -Force
} finally { Pop-Location }
