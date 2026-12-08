# Installs Ferry for this Windows user, no admin needed. In PowerShell:
#   irm https://raw.githubusercontent.com/Vecnasurvivor/ferry/main/install.ps1 | iex
# Run it again to update. Remove it from Settings > Apps, like any other app.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue' # the progress bar makes downloads many times slower
$dir = Join-Path $env:LOCALAPPDATA 'Ferry'
$zip = Join-Path $env:TEMP 'ferry-windows.zip'

Write-Host 'Downloading Ferry...'
Invoke-WebRequest 'https://github.com/Vecnasurvivor/ferry/releases/latest/download/ferry-windows-x86_64.zip' -OutFile $zip
# An older Ferry (or its adb) that is still running would keep its files locked.
Get-Process ferry-desktop, ferry, adb -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" } | Stop-Process -Force
Expand-Archive $zip $dir -Force
Remove-Item $zip

$exe = Join-Path $dir 'ferry-desktop.exe'
$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'Ferry.lnk'))
$shortcut.TargetPath = $exe
$shortcut.WorkingDirectory = $dir
$shortcut.IconLocation = Join-Path $dir 'ferry.ico'
$shortcut.Save()

# Listed in Settings > Apps, with a working Uninstall button.
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Ferry'
New-Item $key -Force | Out-Null
Set-ItemProperty $key DisplayName 'Ferry'
Set-ItemProperty $key Publisher 'Minh'
Set-ItemProperty $key DisplayIcon (Join-Path $dir 'ferry.ico')
Set-ItemProperty $key InstallLocation $dir
Set-ItemProperty $key UninstallString "powershell -NoProfile -ExecutionPolicy Bypass -File `"$dir\uninstall.ps1`""
Set-ItemProperty $key NoModify 1
Set-ItemProperty $key NoRepair 1

Write-Host 'Ferry is installed and in your Start menu. Opening it now.'
Write-Host "For AI agents: claude mcp add ferry -- `"$dir\ferry.exe`""
Start-Process $exe
