# Shared helpers for managing the optional rocolatey-server Windows service.
$ErrorActionPreference = 'Stop'

$script:serviceName = 'Rocolatey-Server'

function Test-RocoService {
	& sc.exe query $script:serviceName > $null 2>&1
	return $LASTEXITCODE -eq 0
}

function Get-RocoServiceState {
	if (-not (Test-RocoService)) {
		return $null
	}
	$output = & sc.exe query $script:serviceName 2>$null
	# Numeric state 1 == STOPPED is culture-independent (sc.exe state words can be localized).
	if ($output -match 'STATE\s*:\s*(\d+)\b') {
		return [int]$Matches[1]
	}
	return $null
}

function Stop-RocoService {
	if (-not (Test-RocoService)) {
		Write-Host "Service '$script:serviceName' not installed; nothing to stop."
		return
	}
	if ((Get-RocoServiceState) -eq 1) {
		Write-Host "Service '$script:serviceName' already stopped."
		return
	}

	Write-Host "Service '$script:serviceName' installed. Attempting to stop..."
	try {
		& sc.exe stop $script:serviceName > $null 2>&1
		if ($LASTEXITCODE -ne 0) {
			Write-Warning "Failed to send stop command to service '$script:serviceName' (exit code $LASTEXITCODE)."
		}
	}
	catch {
		Write-Warning "Failed to send stop command to service '$script:serviceName': $_"
	}

	for ($i = 0; $i -lt 15; $i++) {
		Start-Sleep -Seconds 1
		if ((Get-RocoServiceState) -eq 1) {
			Write-Host "Service '$script:serviceName' stopped."
			return
		}
	}

	Write-Warning "Service '$script:serviceName' did not stop within timeout; it may still be running."
}

function Remove-RocoService {
	Stop-RocoService
	if (-not (Test-RocoService)) {
		return
	}

	Write-Host "Deleting service '$script:serviceName'..."
	try {
		& sc.exe delete $script:serviceName > $null 2>&1
		if ($LASTEXITCODE -ne 0) {
			Write-Warning "Failed to delete service '$script:serviceName' (exit code $LASTEXITCODE)."
		}
		else {
			Write-Host "Service '$script:serviceName' deletion requested."
		}
	}
	catch {
		Write-Warning "Failed to delete service '$script:serviceName': $_"
	}
}
