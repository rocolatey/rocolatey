<#
  Optional setup for the rocolatey-server Windows service.

  This script is NOT run by the Chocolatey package install. Run it explicitly
  (e.g. from the Chocolatey tools directory) if you want to run rocolatey-server
  as a Windows service.

  BSL 1.1 Notice: rocolatey-server.exe is licensed under the Business Source License 1.1.
  Individual non-commercial use is free. Organizations require a commercial license.
  Contact rocolatey@mwallner.net for licensing.

  Usage:
    .\setup-server.ps1                   # install & start the service
    .\setup-server.ps1 -Action Stop      # stop the service
    .\setup-server.ps1 -Action Uninstall # stop & delete the service
#>
param(
	[ValidateSet('Install', 'Stop', 'Uninstall')]
	[string]$Action = 'Install',
	[string]$ToolsPath = $PSScriptRoot
)

$ErrorActionPreference = 'Stop'
$serviceName = 'Rocolatey-Server'

function Test-RocoService {
	& sc.exe query $serviceName > $null 2>&1
	return $LASTEXITCODE -eq 0
}

function Stop-RocoService {
	if (-not (Test-RocoService)) {
		Write-Host "Service '$serviceName' not installed; nothing to stop."
		return
	}

	Write-Host "Service '$serviceName' installed. Attempting to stop..."
	try {
		& sc.exe stop $serviceName > $null 2>&1
	}
	catch {
		Write-Warning "Failed to send stop command to service '$serviceName': $_"
	}

	for ($i = 0; $i -lt 15; $i++) {
		Start-Sleep -Seconds 1
		$out = & sc.exe query $serviceName 2>$null
		if ($out -match 'STATE\s*:\s*\d+\s+STOPPED') {
			Write-Host "Service '$serviceName' stopped."
			return
		}
	}

	Write-Warning "Service '$serviceName' did not stop within timeout; it may still be running."
}

function Resolve-RocoExecutable {
	param([string]$Name)

	$inTools = Join-Path $ToolsPath $Name
	if (Test-Path $inTools) {
		return $inTools
	}

	# When run from the server crate folder in a source checkout, fall back to
	# the local cargo build output.
	$repoRoot = Split-Path $PSScriptRoot -Parent
	foreach ($buildProfile in @('release', 'debug')) {
		$candidate = Join-Path $repoRoot "target\$buildProfile\$Name"
		if (Test-Path $candidate) {
			return $candidate
		}
	}

	return $null
}

switch ($Action) {
	'Stop' {
		Stop-RocoService
	}
	'Uninstall' {
		Stop-RocoService
		if (Test-RocoService) {
			Write-Host "Deleting service '$serviceName'..."
			try {
				& sc.exe delete $serviceName > $null 2>&1
				Write-Host "Service '$serviceName' deletion requested."
			}
			catch {
				Write-Warning "Failed to delete service '$serviceName': $_"
			}
		}
	}
	'Install' {
		$serverExe = Resolve-RocoExecutable 'rocolatey-server.exe'
		if (-not $serverExe) {
			throw "rocolatey-server.exe not found in '$ToolsPath' or in target\release / target\debug."
		}

		Write-Host "Found rocolatey-server.exe at $serverExe. Installing Windows service '$serviceName'..."
		$serviceCreated = $false
		try {
			# prefer sc.exe for maximum compatibility
			$binPathQuoted = '"' + $serverExe + '"'
			if (-not (Test-RocoService)) {
				Write-Host "Creating service '$serviceName' pointing to $serverExe"
				& sc.exe create $serviceName binPath= $binPathQuoted DisplayName= '"Rocolatey-Server"' start= auto
				if ($LASTEXITCODE -ne 0) {
					throw "sc.exe create failed with exit code $LASTEXITCODE."
				}
				$serviceCreated = $true
				Write-Host "Service '$serviceName' created."
			}
			else {
				Write-Host "Service '$serviceName' already exists; skipping installation."
			}

			$rocoExe = Resolve-RocoExecutable 'roco.exe'
			if ($rocoExe) {
				Write-Host 'Bootstrapping installer-account scoped local key exchange...'
				& $rocoExe server --bootstrap-local-trust
				if ($LASTEXITCODE -ne 0) {
					throw "Local key exchange bootstrap failed. Run 'roco server --bootstrap-local-trust' manually and retry."
				}
				Write-Host 'Local key exchange bootstrap completed.'
			}
			else {
				Write-Warning 'roco.exe not found; skipping local key exchange bootstrap.'
			}

			if ($serviceCreated) {
				& sc.exe start $serviceName > $null 2>&1
				Write-Host "Service '$serviceName' started."
			}
		}
		catch {
			Write-Error "Failed to configure service '$serviceName' and local trust bootstrap: $_"
			throw
		}
	}
}
