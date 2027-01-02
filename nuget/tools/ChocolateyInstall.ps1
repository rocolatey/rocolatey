$ErrorActionPreference = 'Stop'
$toolsPath = Split-Path -Parent $MyInvocation.MyCommand.Definition

$rocoTabCompletion = Join-Path $toolsPath 'RocoTabCompletion.psm1'
if ($profile -and (Test-Path $profile)) {
	$profileContent = Get-Content -Path $profile -Raw
	if ($profileContent -notmatch '### RocolateyTabCompletion ###') {
		@"

### RocolateyTabCompletion ###
Import-Module "$rocoTabCompletion" -ErrorAction SilentlyContinue
"@ | Out-File -FilePath $profile -Append -Encoding utf8
	}
}
