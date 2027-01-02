# Stop the optional rocolatey-server service before upgrading so its binary can be replaced.
$ErrorActionPreference = 'Stop'
. (Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Definition) 'RocoServiceHelper.ps1')

Stop-RocoService
