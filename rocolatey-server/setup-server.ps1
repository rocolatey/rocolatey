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
$ToolsPath = (Resolve-Path -LiteralPath $ToolsPath).ProviderPath
$serviceName = 'Rocolatey-Server'

function Test-RocoService {
	& sc.exe query $serviceName > $null 2>&1
	return $LASTEXITCODE -eq 0
}

function Get-RocoServiceState {
	if (-not (Test-RocoService)) {
		return $null
	}
	$output = & sc.exe query $serviceName 2>$null
	# Numeric state 1 == STOPPED is culture-independent (sc.exe state words can be localized).
	if ($output -match 'STATE\s*:\s*(\d+)\b') {
		return [int]$Matches[1]
	}
	return $null
}

function Get-RocoServiceBinaryPath {
	$output = & sc.exe qc $serviceName 2>$null
	if ($LASTEXITCODE -ne 0) {
		return $null
	}
	foreach ($line in $output) {
		if ($line -match 'BINARY_PATH_NAME\s*:\s*(.+)$') {
			return $Matches[1].Trim().Trim('"')
		}
	}
	return $null
}

function Stop-RocoService {
	if (-not (Test-RocoService)) {
		Write-Host "Service '$serviceName' not installed; nothing to stop."
		return
	}
	if ((Get-RocoServiceState) -eq 1) {
		Write-Host "Service '$serviceName' already stopped."
		return
	}

	Write-Host "Service '$serviceName' installed. Attempting to stop..."
	try {
		& sc.exe stop $serviceName > $null 2>&1
		if ($LASTEXITCODE -ne 0) {
			Write-Warning "Failed to send stop command to service '$serviceName' (exit code $LASTEXITCODE)."
		}
	}
	catch {
		Write-Warning "Failed to send stop command to service '$serviceName': $_"
	}

	for ($i = 0; $i -lt 15; $i++) {
		Start-Sleep -Seconds 1
		if ((Get-RocoServiceState) -eq 1) {
			Write-Host "Service '$serviceName' stopped."
			return
		}
	}

	Write-Warning "Service '$serviceName' did not stop within timeout; it may still be running."
}

function Remove-RocoService {
	Stop-RocoService
	if (-not (Test-RocoService)) {
		return
	}

	Write-Host "Deleting service '$serviceName'..."
	try {
		& sc.exe delete $serviceName > $null 2>&1
		if ($LASTEXITCODE -ne 0) {
			Write-Warning "Failed to delete service '$serviceName' (exit code $LASTEXITCODE)."
		}
		else {
			Write-Host "Service '$serviceName' deletion requested."
			for ($i = 0; $i -lt 10 -and (Test-RocoService); $i++) {
				Start-Sleep -Seconds 1
			}
			if (Test-RocoService) {
				Write-Warning "Service '$serviceName' is still registered; reboot may be required before reinstalling."
			}
		}
	}
	catch {
		Write-Warning "Failed to delete service '$serviceName': $_"
	}
}

function Resolve-RocoToolsDir {
	# Prefer the directory where the script lives (Chocolatey tools directory).
	# When run from the server crate folder in a source checkout, fall back to
	# the local cargo build output.
	$candidates = @($ToolsPath)
	$repoRoot = Split-Path $ToolsPath -Parent
	foreach ($buildProfile in @('release', 'debug')) {
		$candidates += Join-Path $repoRoot "target\$buildProfile"
	}

	foreach ($dir in $candidates) {
		if ((Test-Path (Join-Path $dir 'roco.exe')) -and
			(Test-Path (Join-Path $dir 'rocolatey-server.exe'))) {
			return (Resolve-Path -LiteralPath $dir).ProviderPath
		}
	}
	return $null
}

switch ($Action) {
	'Stop' {
		Stop-RocoService
	}
	'Uninstall' {
		Remove-RocoService
	}
	'Install' {
		# Single owner for service creation, local trust bootstrap, and start:
		# `roco.exe server --bootstrap-server-setup` handles all three.
		$resolvedTools = Resolve-RocoToolsDir
		if (-not $resolvedTools) {
			throw "roco.exe and rocolatey-server.exe must be in the same directory ('$ToolsPath' or target\release / target\debug)."
		}
		$rocoExe = Join-Path $resolvedTools 'roco.exe'
		$serverExe = Join-Path $resolvedTools 'rocolatey-server.exe'

		if (Test-RocoService) {
			$registeredPath = Get-RocoServiceBinaryPath
			if ($registeredPath -and
				-not [string]::Equals($registeredPath, $serverExe, [System.StringComparison]::OrdinalIgnoreCase)) {
				Write-Warning "Service '$serviceName' currently points to '$registeredPath' instead of '$serverExe'."
				Write-Warning "Run '.\setup-server.ps1 -Action Uninstall' followed by '.\setup-server.ps1 -Action Install' to update the service binary path."
			}
		}

		$hadToolsPath = Test-Path Env:ROCO_TOOLS_PATH
		$previousToolsPath = if ($hadToolsPath) { $env:ROCO_TOOLS_PATH }
		$env:ROCO_TOOLS_PATH = $resolvedTools
		try {
			& $rocoExe server --bootstrap-server-setup
			if ($LASTEXITCODE -ne 0) {
				throw "roco server --bootstrap-server-setup failed with exit code $LASTEXITCODE."
			}
		}
		catch {
			Write-Error "Failed to configure service '$serviceName' and local trust bootstrap: $_"
			throw
		}
		finally {
			if ($hadToolsPath) {
				$env:ROCO_TOOLS_PATH = $previousToolsPath
			}
			else {
				Remove-Item Env:ROCO_TOOLS_PATH -ErrorAction SilentlyContinue
			}
		}
	}
}
