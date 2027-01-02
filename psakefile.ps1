function Test-IsWindowsHost {
	# Windows PowerShell 5.1 has no $IsWindows variable and only runs on Windows.
	if (Get-Variable -Name IsWindows -ErrorAction SilentlyContinue) {
		return [bool]$IsWindows
	}
	return $true
}

Task GenerateLicenseInfo {
	Remove-Item ./THIRDPARTY.json -ErrorAction SilentlyContinue
	Exec {
		cargo bundle-licenses --format json --output THIRDPARTY.json
	}
}

Task BuildWin -depends GenerateLicenseInfo {
	Exec {
		cargo build --target x86_64-pc-windows-gnu --release
	}
}

Task Build -depends GenerateLicenseInfo {
	Exec {
		cargo build --release
	}
}

Task Pack -depends Build, BuildWin {
	$binPath = if (Test-IsWindowsHost) { '.\target\release' } else { '.\target\x86_64-pc-windows-gnu\release' }
	Remove-Item nuget\tools\*.exe -ErrorAction SilentlyContinue
	Copy-Item "$binPath\*.exe" nuget\tools\.
	Copy-Item .\rocolatey-cli\completions\_roco.ps1 nuget\tools\RocoTabCompletion.psm1
	Copy-Item .\LICENSE.txt nuget\tools\LICENSE.txt
	Copy-Item .\rocolatey-server\LICENSE nuget\tools\LICENSE-server.txt
	Copy-Item .\THIRDPARTY.json nuget\tools\THIRDPARTY.json

	Remove-Item .\target\rocolatey.*.nupkg -ErrorAction SilentlyContinue
	Exec {
		if (Test-IsWindowsHost) {
			choco pack nuget/rocolatey.nuspec
		}
		else {
			docker run -t --rm -v "${PWD}:/tmp" -w /tmp chocolatey/choco /bin/bash -c 'choco pack nuget/rocolatey.nuspec'
		}
	}

	Remove-Item .\target\*.nupkg -ErrorAction SilentlyContinue
	Move-Item .\rocolatey.*.nupkg .\target\.
}

Task Clean {
	Remove-Item .\target\release\* -Recurse -ErrorAction SilentlyContinue
	Remove-Item nuget\tools\*.exe -ErrorAction SilentlyContinue
	Remove-Item nuget\tools\LICENSE.txt, nuget\tools\LICENSE-server.txt, nuget\tools\THIRDPARTY.json -ErrorAction SilentlyContinue
	Remove-Item ./THIRDPARTY.json -ErrorAction SilentlyContinue
	cargo clean
}
