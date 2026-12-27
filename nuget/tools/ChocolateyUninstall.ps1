<#
  Chocolatey handles package uninstall; no custom uninstall steps required.
  If the optional rocolatey-server Windows service is installed, remove it:
    sc.exe stop Rocolatey-Server
    sc.exe delete Rocolatey-Server
  (or, if installed via setup script: .\setup-server.ps1 -Action Uninstall)
#>
$ErrorActionPreference = 'Stop'
