#[cfg(windows)]
use crate::server_bootstrap::{bootstrap_local_trust, print_bootstrap_outcome};
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::process::Command;

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServiceState {
    NotInstalled,
    Stopped,
    Running,
    Unknown,
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct ScCommandResult {
    success: bool,
    exit_code: Option<i32>,
    stdout: String,
    stderr: String,
}

pub(crate) fn bootstrap_server_setup() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(not(windows))]
    {
        Err("`roco server --bootstrap-server-setup` is only supported on Windows.".into())
    }

    #[cfg(windows)]
    {
        const SERVICE_NAME: &str = "Rocolatey-Server";
        let server_exe = resolve_server_exe_for_service()?;
        let bin_path_quoted = format!("\"{}\"", server_exe.display());

        ensure_windows_service_admin_context()?;

        let state = query_windows_service_state(SERVICE_NAME)?;
        let mut created = false;
        match state {
            ServiceState::NotInstalled => {
                anstream::println!(
                    "Creating Windows service '{}' pointing to {}",
                    SERVICE_NAME,
                    server_exe.display()
                );
                run_sc_checked(
                    &sc_create_args(SERVICE_NAME, &bin_path_quoted),
                    "create service",
                )?;
                anstream::println!("[OK] Service '{}' created.", SERVICE_NAME);
                created = true;
            }
            ServiceState::Stopped => {
                anstream::println!("[OK] Service '{}' already exists (stopped).", SERVICE_NAME);
            }
            ServiceState::Running => {
                anstream::println!("[OK] Service '{}' already exists (running).", SERVICE_NAME);
            }
            ServiceState::Unknown => {
                return Err(format!(
                    "Service '{}' is in an unknown state; refusing to modify it. Check: sc.exe query {}",
                    SERVICE_NAME, SERVICE_NAME
                )
                .into());
            }
        }

        // Bootstrap local trust materials/enrollment for the current account.
        let outcome = bootstrap_local_trust()?;
        print_bootstrap_outcome(&outcome);

        let state_after_bootstrap = query_windows_service_state(SERVICE_NAME)?;
        if state_after_bootstrap != ServiceState::Running {
            anstream::println!("Starting service '{}'...", SERVICE_NAME);
            if let Err(e) = run_sc_checked(
                &["start".to_string(), SERVICE_NAME.to_string()],
                "start service",
            ) {
                let remediation = if created {
                    format!(
                        "Service '{}' was created but failed to start. Fix the issue, then run 'sc.exe start {}' or rerun 'roco server --bootstrap-server-setup'. To remove the service: 'sc.exe delete {}'.",
                        SERVICE_NAME, SERVICE_NAME, SERVICE_NAME
                    )
                } else {
                    format!(
                        "Service '{}' exists but failed to start. Fix the issue, then run 'sc.exe start {}' or rerun 'roco server --bootstrap-server-setup'.",
                        SERVICE_NAME, SERVICE_NAME
                    )
                };
                return Err(format!("{} {}", e, remediation).into());
            }
            anstream::println!("[OK] Service '{}' start requested.", SERVICE_NAME);
        } else {
            anstream::println!("[OK] Service '{}' is already running.", SERVICE_NAME);
        }

        anstream::println!("[OK] Server setup complete. Verify with: roco server --setup-tls-help");
        Ok(())
    }
}

#[cfg(windows)]
fn ensure_windows_service_admin_context() -> Result<(), Box<dyn std::error::Error>> {
    // Probe SCM access; non-admin shells commonly fail with access denied (5).
    let args = ["sdshow".to_string(), "SCMANAGER".to_string()];
    let probe = run_sc(&args)?;
    if probe.success {
        return Ok(());
    }
    let msg = format_sc_error("check service control manager access", &args, &probe);
    if is_access_denied(&probe) {
        return Err(format!(
            "{}. Run this command from an elevated (Administrator) PowerShell/cmd session.",
            msg
        )
        .into());
    }
    Err(msg.into())
}

#[cfg(windows)]
fn resolve_server_exe_for_service() -> Result<PathBuf, Box<dyn std::error::Error>> {
    let dir = match std::env::var("ROCO_TOOLS_PATH") {
        Ok(tools_path) if !tools_path.trim().is_empty() => PathBuf::from(tools_path),
        _ => std::env::current_exe()?
            .parent()
            .ok_or("Could not determine roco executable directory")?
            .to_path_buf(),
    };
    let candidate = dir.join("rocolatey-server.exe");
    if candidate.exists() {
        return Ok(candidate);
    }
    Err(format!(
        "rocolatey-server.exe not found in '{}'. Place rocolatey-server.exe next to roco (or set ROCO_TOOLS_PATH) and rerun.",
        candidate.display()
    )
    .into())
}

#[cfg(windows)]
fn run_sc(args: &[String]) -> Result<ScCommandResult, Box<dyn std::error::Error>> {
    let out = Command::new("sc.exe").args(args).output()?;
    Ok(ScCommandResult {
        success: out.status.success(),
        exit_code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).to_string(),
        stderr: String::from_utf8_lossy(&out.stderr).to_string(),
    })
}

#[cfg(windows)]
fn run_sc_checked(
    args: &[String],
    action: &str,
) -> Result<ScCommandResult, Box<dyn std::error::Error>> {
    let result = run_sc(args)?;
    if result.success {
        return Ok(result);
    }
    let mut msg = format_sc_error(action, args, &result);
    if is_access_denied(&result) {
        msg.push_str(". Run this command from an elevated (Administrator) PowerShell/cmd session.");
    }
    Err(msg.into())
}

#[cfg(windows)]
fn query_windows_service_state(
    service_name: &str,
) -> Result<ServiceState, Box<dyn std::error::Error>> {
    let args = vec!["query".to_string(), service_name.to_string()];
    let result = run_sc(&args)?;
    parse_service_state(&result)
        .ok_or_else(|| format_sc_error("query service", &args, &result).into())
}

#[cfg(any(windows, test))]
fn parse_service_state(result: &ScCommandResult) -> Option<ServiceState> {
    let combined = format!("{}\n{}", result.stdout, result.stderr).to_lowercase();
    if combined.contains("does not exist")
        || combined.contains("specified service does not exist")
        || combined.contains("openservice failed 1060")
        || result.exit_code == Some(1060)
    {
        return Some(ServiceState::NotInstalled);
    }
    if combined.contains("running") {
        return Some(ServiceState::Running);
    }
    if combined.contains("stopped")
        || combined.contains("stop_pending")
        || combined.contains("start_pending")
        || combined.contains("paused")
    {
        // paused/start_pending/stop_pending are not "running"; caller can decide to start/wait.
        return Some(ServiceState::Stopped);
    }
    if result.success {
        return Some(ServiceState::Unknown);
    }
    None
}

#[cfg(any(windows, test))]
fn is_access_denied(result: &ScCommandResult) -> bool {
    let combined = format!("{}\n{}", result.stdout, result.stderr).to_lowercase();
    combined.contains("access is denied")
        || combined.contains("accessdenied")
        || combined.contains("error 5")
        || combined.contains("failed 5")
}

#[cfg(any(windows, test))]
fn format_sc_error(action: &str, args: &[String], result: &ScCommandResult) -> String {
    format!(
        "Failed to {} (`sc.exe {}`; exit {:?}). stdout: {} stderr: {}",
        action,
        args.join(" "),
        result.exit_code,
        result.stdout.trim(),
        result.stderr.trim()
    )
}

#[cfg(any(windows, test))]
fn sc_create_args(service_name: &str, bin_path_quoted: &str) -> Vec<String> {
    vec![
        "create".to_string(),
        service_name.to_string(),
        "binPath=".to_string(),
        bin_path_quoted.to_string(),
        "DisplayName=".to_string(),
        "Rocolatey-Server".to_string(),
        "start=".to_string(),
        "auto".to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sc_create_args_use_option_value_token_form() {
        let args = sc_create_args("Rocolatey-Server", "\"C:\\tools\\rocolatey-server.exe\"");
        assert_eq!(
            args,
            vec![
                "create",
                "Rocolatey-Server",
                "binPath=",
                "\"C:\\tools\\rocolatey-server.exe\"",
                "DisplayName=",
                "Rocolatey-Server",
                "start=",
                "auto",
            ]
        );
    }

    #[test]
    fn parse_service_state_detects_not_installed() {
        let r = ScCommandResult {
            success: false,
            exit_code: Some(1060),
            stdout: "".into(),
            stderr: "[SC] EnumQueryServicesStatus:OpenService FAILED 1060: The specified service does not exist as an installed service.".into(),
        };
        assert_eq!(parse_service_state(&r), Some(ServiceState::NotInstalled));
    }

    #[test]
    fn parse_service_state_detects_running_and_stopped() {
        let running = ScCommandResult {
            success: true,
            exit_code: Some(0),
            stdout: "STATE              : 4  RUNNING".into(),
            stderr: String::new(),
        };
        assert_eq!(parse_service_state(&running), Some(ServiceState::Running));
        let stopped = ScCommandResult {
            success: true,
            exit_code: Some(0),
            stdout: "STATE              : 1  STOPPED".into(),
            stderr: String::new(),
        };
        assert_eq!(parse_service_state(&stopped), Some(ServiceState::Stopped));
    }

    #[test]
    fn parse_service_state_unknown_success_returns_unknown() {
        let r = ScCommandResult {
            success: true,
            exit_code: Some(0),
            stdout: "something unexpected".into(),
            stderr: String::new(),
        };
        assert_eq!(parse_service_state(&r), Some(ServiceState::Unknown));
    }

    #[test]
    fn parse_service_state_access_denied_is_not_not_installed() {
        let r = ScCommandResult {
            success: false,
            exit_code: Some(5),
            stdout: "".into(),
            stderr: "[SC] OpenSCManager FAILED 5: Access is denied.".into(),
        };
        assert_eq!(parse_service_state(&r), None);
        assert!(is_access_denied(&r));
    }

    #[test]
    fn format_sc_error_contains_action_and_output() {
        let r = ScCommandResult {
            success: false,
            exit_code: Some(5),
            stdout: "out".into(),
            stderr: "err".into(),
        };
        let msg = format_sc_error(
            "start service",
            &["start".into(), "Rocolatey-Server".into()],
            &r,
        );
        assert!(msg.contains("start service"));
        assert!(msg.contains("sc.exe start Rocolatey-Server"));
        assert!(msg.contains("exit Some(5)"));
        assert!(msg.contains("stdout: out"));
        assert!(msg.contains("stderr: err"));
    }
}
