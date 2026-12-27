<#
  No custom before-modify steps required.
  If the optional rocolatey-server Windows service is installed, stop it before upgrading:
    sc.exe stop Rocolatey-Server
  (or, if installed via setup script: .\setup-server.ps1 -Action Stop)
#>
$ErrorActionPreference = 'Stop'
