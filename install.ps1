# Installs Ferry for this Windows user, no admin needed. In PowerShell:
#   irm https://raw.githubusercontent.com/Vecnasurvivor/ferry/main/install.ps1 | iex
# It runs the same Ferry-Setup.exe you can download yourself, without the clicks. Run it again to update.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # the progress bar makes downloads many times slower
$setup = Join-Path $env:TEMP 'Ferry-Setup.exe'
Write-Host 'Downloading Ferry...'
Invoke-WebRequest 'https://github.com/Vecnasurvivor/ferry/releases/latest/download/Ferry-Setup.exe' -OutFile $setup
Write-Host 'Installing...'
Start-Process $setup -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
Remove-Item $setup
Remove-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Ferry' -ErrorAction SilentlyContinue # left by Ferry 0.2.0's script
Write-Host 'Ferry is installed and in your Start menu. Opening it now.'
Write-Host "For AI agents: claude mcp add ferry -- `"$env:LOCALAPPDATA\Ferry\ferry.exe`""
Start-Process "$env:LOCALAPPDATA\Ferry\ferry-desktop.exe"
