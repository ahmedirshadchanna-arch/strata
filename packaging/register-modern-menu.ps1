# Puts the "Strata" submenu in the top level of the Windows 11 context menu.
#
# Requires Developer Mode (Settings > System > For developers), which allows an
# unsigned package to be registered for the current user. Turn it on yourself if
# you accept that. To ship to others, sign an MSIX with a real certificate instead.
#
#   .\packaging\register-modern-menu.ps1              # register
#   .\packaging\register-modern-menu.ps1 -Unregister  # remove
param([switch]$Unregister)

$ErrorActionPreference = 'Stop'

if ($Unregister) {
    Get-AppxPackage -Name Strata.Archiver | Remove-AppxPackage
    Write-Host 'Removed.'
    return
}

$root = Split-Path $PSScriptRoot -Parent
$release = Join-Path $root 'target\release'
foreach ($file in 'strata-app.exe', 'strata_shell.dll') {
    if (-not (Test-Path (Join-Path $release $file))) {
        throw "$file is not built. See README.md, Building."
    }
}

$stage = Join-Path $env:LOCALAPPDATA 'StrataMenu'
New-Item -ItemType Directory -Force (Join-Path $stage 'icons') | Out-Null
Copy-Item (Join-Path $release 'strata-app.exe'), (Join-Path $release 'strata_shell.dll') $stage
Copy-Item (Join-Path $PSScriptRoot 'AppxManifest.xml') $stage
Copy-Item (Join-Path $root 'app\src-tauri\icons\32x32.png'), (Join-Path $root 'app\src-tauri\icons\128x128.png') (Join-Path $stage 'icons')

Add-AppxPackage -Register (Join-Path $stage 'AppxManifest.xml') -ExternalLocation $stage
Write-Host 'Registered. Restart Explorer (or sign out and in) to see the menu.'
