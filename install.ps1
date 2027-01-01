$ErrorActionPreference = 'Stop'
$exe = Join-Path $PSScriptRoot 'dist\StickyTodo.exe'
if (Get-Process StickyTodo -ErrorAction SilentlyContinue) { throw 'StickyTodo is running. Quit it from its menu first.' }
New-Item -ItemType Directory -Force (Split-Path $exe) | Out-Null
Copy-Item (Join-Path $PSScriptRoot 'target\release\stickytodo.exe') $exe -Force

$link = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'StickyTodo.lnk'))
$link.TargetPath = $exe
$link.Save()
Start-Process $exe
