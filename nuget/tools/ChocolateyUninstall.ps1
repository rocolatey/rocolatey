# Remove the optional rocolatey-server Windows service (installed by setup-server.ps1
# or `roco server --bootstrap-server-setup`) and clean up the profile import.
$ErrorActionPreference = 'Stop'
. (Join-Path (Split-Path -Parent $MyInvocation.MyCommand.Definition) 'RocoServiceHelper.ps1')

Remove-RocoService

# Remove the tab-completion import added by ChocolateyInstall.ps1, if present.
if ($profile -and (Test-Path $profile)) {
	$lines = @(Get-Content -Path $profile)
	$remaining = @($lines | Where-Object {
		$_ -notmatch '### RocolateyTabCompletion ###' -and
		$_ -notmatch '^\s*Import-Module\s+"?[^"]*RocoTabCompletion\.psm1"?'
	})
	if ($remaining.Count -ne $lines.Count) {
		Set-Content -Path $profile -Value $remaining -Encoding utf8
	}
}
