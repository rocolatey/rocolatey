$ErrorActionPreference = 'Stop'
$toolsPath = Split-Path $MyInvocation.MyCommand.Definition

# 'Get-ChocolateyPath' is only available starting in choco 1.2+
# ... thus we cannot rely on it being available :-/
# $pkgBase = Get-ChocolateyPath -PathType 'PackagePath'
$rocoTabCompletion = Join-Path $env:ChocolateyInstall "lib\${env:ChocolateyPackageName}\tools\RocoTabCompletion.psm1"
if ($profile -and (Test-Path $profile)) {
	if (-not ((Get-Content $profile) -match '### RocolateyTabCompletion ###')) {
		@"
`n
### RocolateyTabCompletion ###
Import-Module "$rocoTabCompletion" -ErrorAction SilentlyContinue
`n
"@ | Out-File $profile -Append -Encoding utf8
	}
}
