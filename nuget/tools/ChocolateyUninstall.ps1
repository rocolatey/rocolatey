<#
  Chocolatey handles package uninstall; no custom uninstall steps required.
  If the optional rocolatey-server Windows service is installed, remove it:
    sc.exe stop Rocolatey-Server
    sc.exe delete Rocolatey-Server
  (or, if installed via setup script: .\setup-server.ps1 -Action Uninstall)
#>
$ErrorActionPreference = 'Stop'

# Remove the tab-completion import added by ChocolateyInstall.ps1, if present.
if ($profile -and (Test-Path $profile)) {
	$remaining = @(Get-Content $profile | Where-Object {
		$_ -notmatch '### RocolateyTabCompletion ###' -and
		$_ -notmatch 'Import-Module\s+"?[^"]*RocoTabCompletion\.psm1"?' -and
		$_ -ne ''
	})
	Set-Content -Path $profile -Value $remaining -Encoding utf8
}
