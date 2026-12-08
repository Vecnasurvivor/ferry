# Removes Ferry (Settings > Apps > Ferry > Uninstall runs this). Your pairing and settings stay in %APPDATA%\ferry.
$dir = $PSScriptRoot
Get-Process ferry-desktop, ferry, adb -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" } | Stop-Process -Force
Remove-Item (Join-Path ([Environment]::GetFolderPath('Programs')) 'Ferry.lnk') -ErrorAction SilentlyContinue
Remove-Item 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Ferry' -ErrorAction SilentlyContinue
Set-Location $env:TEMP
Remove-Item $dir -Recurse -Force
