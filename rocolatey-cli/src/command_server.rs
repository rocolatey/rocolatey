use rocolatey_lib::bootstrap;
use rocolatey_lib::server::{ClientTlsConfig, ServerTlsConfig, ServerTlsDiagnostics};
use std::fs;
use std::path::Path;
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
struct BootstrapOutcome {
    account: String,
    fingerprint: String,
    added_fingerprint: bool,
    client_cert_path: String,
    client_key_path: String,
    known_server_keys_path: String,
    authorized_keys_path: String,
}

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

pub async fn server(matches: &clap::ArgMatches) {
    rocolatey_lib::set_verbose_mode(matches.get_flag("verbose"));

    if matches.get_flag("setup-tls-help") {
        setup_tls_help();
        return;
    }

    if matches.get_flag("gen-cert") {
        let force = matches.get_flag("force");
        gen_cert(force);
        return;
    }

    if matches.get_flag("bootstrap-local-trust") {
        match bootstrap_local_trust() {
            Ok(outcome) => print_bootstrap_outcome(&outcome),
            Err(e) => {
                anstream::eprintln!("[ERROR] Failed to bootstrap local trust: {}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    if matches.get_flag("bootstrap-server-setup") {
        if let Err(e) = bootstrap_server_setup() {
            anstream::eprintln!("[ERROR] Failed to bootstrap server setup: {}", e);
            std::process::exit(1);
        }
        return;
    }

    anstream::eprintln!(
        "roco server: use --setup-tls-help, --gen-cert, --bootstrap-local-trust, or --bootstrap-server-setup"
    );
    std::process::exit(1);
}

fn setup_tls_help() {
    anstream::println!("\n=== roco Server TLS Setup Guide ===\n");
    let client_cfg = rocolatey_lib::server::ClientTlsConfig::default();
    let server_cfg = ServerTlsConfig::default();
    anstream::println!("Setup instructions:");
    anstream::println!("  1. Run on client host: roco server --gen-cert");
    anstream::println!("  2. Run on server host: roco server --gen-cert");
    anstream::println!("  2a. Single-host bootstrap (installer account scope): roco server --bootstrap-local-trust");
    anstream::println!("  2b. Windows service setup (admin): roco server --bootstrap-server-setup");
    anstream::println!(
        "  3. Copy the server's certificate PEM to the client's known_server_keys file:"
    );
    anstream::println!(
        "     scp server:{} {}",
        server_cfg.cert_path.display(),
        client_cfg.known_server_keys_path.display()
    );
    anstream::println!(
        "  4. Add one enrolled client fingerprint per line in server authorized_keys:"
    );
    anstream::println!("     (see fingerprint printed by 'roco server --gen-cert')");
    anstream::println!("     Path: {}", server_cfg.authorized_keys_path.display());
    anstream::println!("  5. Start rocolatey-server and verify enrollment mode clears\n");
    anstream::println!(
        "  6. Emergency override (audited only): set {}=<client_fingerprint> only during incident recovery\n",
        rocolatey_lib::server::authorization::EMERGENCY_TRUST_OVERRIDE_ENV,
    );

    let client_diags = rocolatey_lib::roco::client_tls::get_client_diagnostics();
    anstream::println!("--- Client TLS Materials ---");
    print_tls_diagnostics(&client_diags);

    let mut actionable_problem = false;

    if !client_diags.materials_ready {
        actionable_problem = true;
        anstream::println!("\n[WARN] Client materials missing or incomplete.");
        anstream::println!("\nTo generate client TLS materials, run:");
        anstream::println!("  roco server --gen-cert");
    } else {
        anstream::println!("\n[OK] Client materials OK\n");
    }

    match get_server_diagnostics_safe() {
        Ok(server_diags) => {
            anstream::println!("--- Server TLS Materials ---");
            print_server_diagnostics(&server_diags);
            if !server_diags.materials_ready {
                actionable_problem = true;
            }
            if server_diags.in_empty_enrollment_mode {
                actionable_problem = true;
                anstream::println!(
                    "\n[WARN] Server is in EMPTY ENROLLMENT MODE (no authorized clients)."
                );
                anstream::println!("Enroll at least one client fingerprint into authorized_keys.");
            } else if server_diags.materials_ready {
                anstream::println!("\n[OK] Server materials OK\n");
            }
        }
        Err(e) => {
            actionable_problem = true;
            anstream::println!("--- Server TLS Materials ---");
            anstream::println!("[WARN] Cannot access server materials: {}", e);
        }
    }

    anstream::println!("\nEnrollment steps:");
    anstream::println!("  1. Generate certs on each client host: roco server --gen-cert");
    anstream::println!(
        "  2. Read each client cert fingerprint and append to server authorized_keys"
    );
    anstream::println!(
        "  3. Keep one fingerprint token per line (base64url, comments with # allowed)"
    );
    anstream::println!("  4. Restart rocolatey-server if needed\n");

    if actionable_problem {
        std::process::exit(1);
    }
}

fn print_tls_diagnostics(diags: &rocolatey_lib::roco::client_tls::ClientTlsDiagnostics) {
    anstream::println!("Certificate: {}", diags.cert_path.display());
    anstream::println!("  Exists: {}", if diags.cert_exists { "yes" } else { "no" });
    anstream::println!("Private key: {}", diags.key_path.display());
    anstream::println!("  Exists: {}", if diags.key_exists { "yes" } else { "no" });
}

fn print_server_diagnostics(diags: &ServerTlsDiagnostics) {
    anstream::println!("Certificate: {}", diags.cert_path.display());
    anstream::println!("  Exists: {}", if diags.cert_exists { "yes" } else { "no" });
    anstream::println!("Private key: {}", diags.key_path.display());
    anstream::println!("  Exists: {}", if diags.key_exists { "yes" } else { "no" });
    anstream::println!("Authorized keys: {}", diags.authorized_keys_path.display());
    anstream::println!(
        "  Exists: {}",
        if diags.authorized_keys_exist {
            "yes"
        } else {
            "no"
        }
    );
    anstream::println!(
        "  Valid: {}",
        if diags.authorized_keys_valid {
            "yes"
        } else {
            "no"
        }
    );
    anstream::println!("  Entry count: {}", diags.authorized_keys_entry_count);
}

fn get_server_diagnostics_safe() -> Result<ServerTlsDiagnostics, String> {
    let config = ServerTlsConfig::default();
    let cert_dir = config.cert_path.parent().unwrap_or_else(|| Path::new("/"));
    if !cert_dir.exists() {
        return Err("Server trust directories not found".to_string());
    }
    Ok(bootstrap::get_server_diagnostics_with_config(&config))
}

fn gen_cert(force: bool) {
    match bootstrap::bootstrap_client_tls(&ClientTlsConfig::default()) {
        Ok(_) => {
            anstream::println!("[OK] Client TLS materials ready");
            print_cert_fingerprint("Client", &ClientTlsConfig::default().cert_path);
        }
        Err(e) => {
            anstream::eprintln!("[ERROR] Failed to generate client TLS materials: {}", e);
            std::process::exit(1);
        }
    }

    match gen_server_certs(force) {
        Ok((cert_backup, key_backup)) => {
            anstream::println!("[OK] Server TLS materials ready");
            print_cert_fingerprint("Server", &ServerTlsConfig::default().cert_path);

            if force {
                // Auto-update local client's pinned server cert after forced rotation
                let server_cfg = ServerTlsConfig::default();
                let client_cfg = ClientTlsConfig::default();
                if let Ok(server_cert) = fs::read(&server_cfg.cert_path) {
                    if let Err(e) = bootstrap::write_atomic_with_backup(
                        &client_cfg.known_server_keys_path,
                        &server_cert,
                    ) {
                        anstream::eprintln!(
                            "[WARN] Could not update local pinned server cert: {}. Manual update required.",
                            e
                        );
                    } else {
                        anstream::println!(
                            "[OK] Local client pinned server cert updated automatically"
                        );
                    }
                }

                anstream::println!("[WARN] Forced server key rotation executed.");
                anstream::println!("Remediation for remote clients:");
                anstream::println!("  1. Distribute updated server fingerprint to remote clients");
                anstream::println!(
                    "  2. Remote clients must re-pin the server cert in known_server_keys"
                );
                anstream::println!("  3. Keep backups until all clients can re-authenticate");
                if let Some(path) = cert_backup {
                    anstream::println!("  Backup certificate: {}", path.display());
                }
                if let Some(path) = key_backup {
                    anstream::println!("  Backup key: {}", path.display());
                }
                anstream::println!(
                    "  Continuity proof: {}",
                    ServerTlsConfig::default().continuity_proof_path().display()
                );
            }
        }
        Err(e) => {
            anstream::eprintln!("[WARN] Could not generate server TLS materials: {}", e);
        }
    }
}

fn print_cert_fingerprint(label: &str, cert_path: &std::path::Path) {
    match std::fs::read(cert_path) {
        Ok(cert_pem) => {
            let short = bootstrap::fingerprint_short(&cert_pem);
            let full = bootstrap::fingerprint_full(&cert_pem);
            match (short, full) {
                (Ok(s), Ok(f)) => {
                    anstream::println!("{} certificate fingerprint (short): {}", label, s);
                    anstream::println!("{} certificate fingerprint (full): {}", label, f);
                }
                (Err(e), _) | (_, Err(e)) => {
                    anstream::eprintln!(
                        "[WARN] Could not compute {} certificate fingerprint: {}",
                        label,
                        e
                    );
                }
            }
        }
        Err(e) => {
            anstream::eprintln!(
                "[WARN] Could not read {} certificate for fingerprint output: {}",
                label,
                e
            );
        }
    }
}

fn gen_server_certs(
    force: bool,
) -> Result<(Option<std::path::PathBuf>, Option<std::path::PathBuf>), Box<dyn std::error::Error>> {
    let config = ServerTlsConfig::default();
    if config.cert_exists() && config.key_exists() && !force {
        return Ok((None, None));
    }
    if force {
        bootstrap::regenerate_server_tls_with_backup(&config)
    } else {
        bootstrap::bootstrap_server_tls(&config)?;
        Ok((None, None))
    }
}

fn bootstrap_server_setup() -> Result<(), Box<dyn std::error::Error>> {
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
    let probe = run_sc(&["sdshow".to_string(), "SCMANAGER".to_string()])?;
    if probe.success {
        return Ok(());
    }
    let msg = format_sc_error(
        "check service control manager access",
        &["sdshow".to_string(), "SCMANAGER".to_string()],
        &probe,
    );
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

fn print_bootstrap_outcome(outcome: &BootstrapOutcome) {
    if outcome.added_fingerprint {
        anstream::println!(
            "[OK] Local trust bootstrap complete for account '{}': client fingerprint enrolled.",
            outcome.account
        );
    } else {
        anstream::println!(
            "[OK] Local trust bootstrap complete for account '{}': client fingerprint already enrolled.",
            outcome.account
        );
    }
    anstream::println!("Client fingerprint: {}", outcome.fingerprint);
    anstream::println!("Client cert: {}", outcome.client_cert_path);
    anstream::println!("Client key: {}", outcome.client_key_path);
    anstream::println!(
        "Pinned server cert store: {}",
        outcome.known_server_keys_path
    );
    anstream::println!("Server enrollment file: {}", outcome.authorized_keys_path);
}

fn bootstrap_local_trust() -> Result<BootstrapOutcome, Box<dyn std::error::Error>> {
    let client_cfg = ClientTlsConfig::default();
    let server_cfg = ServerTlsConfig::default();
    bootstrap_local_trust_with_configs(&client_cfg, &server_cfg)
}

fn bootstrap_local_trust_with_configs(
    client_cfg: &ClientTlsConfig,
    server_cfg: &ServerTlsConfig,
) -> Result<BootstrapOutcome, Box<dyn std::error::Error>> {
    // Ensure trust directories exist before any read/write operations
    if let Some(parent) = client_cfg.cert_path.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Some(parent) = server_cfg.cert_path.parent() {
        fs::create_dir_all(parent)?;
    }

    // Account-scoped by design: client paths come from the current process user profile
    // while server trust remains machine/global via ServerTlsConfig default path.
    bootstrap::bootstrap_client_tls(client_cfg)?;
    bootstrap::bootstrap_server_tls(server_cfg)?;

    let server_cert = fs::read(&server_cfg.cert_path)?;
    bootstrap::write_atomic_with_backup(&client_cfg.known_server_keys_path, &server_cert)?;

    let client_cert = fs::read(&client_cfg.cert_path)?;
    let client_fingerprint = bootstrap::fingerprint_full(&client_cert)?;

    let authorized_keys_current = if server_cfg.authorized_keys_path.exists() {
        fs::read_to_string(&server_cfg.authorized_keys_path)?
    } else {
        String::new()
    };

    let existing = rocolatey_lib::server::authorization::parse_authorized_keys_strict(
        &authorized_keys_current,
    )
    .map_err(|msg| std::io::Error::new(std::io::ErrorKind::InvalidData, msg))?;

    let mut added_fingerprint = false;
    if !existing.iter().any(|v| v == &client_fingerprint) {
        let mut updated = authorized_keys_current;
        if !updated.is_empty() && !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push_str(&client_fingerprint);
        updated.push('\n');
        bootstrap::write_atomic_with_backup(&server_cfg.authorized_keys_path, updated.as_bytes())?;
        added_fingerprint = true;
    }

    let account = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .or_else(|_| {
            std::env::var("USERPROFILE").map(|p| {
                std::path::Path::new(&p)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or(p)
            })
        })
        .unwrap_or_else(|_| {
            anstream::eprintln!("[WARN] Could not detect account name from environment; using fallback 'current-user' in audit log");
            "current-user".to_string()
        });

    let audit_path = server_cfg
        .authorized_keys_path
        .parent()
        .map(|d| d.join("audit.log"))
        .unwrap_or_else(rocolatey_lib::server::audit::server_audit_log_path);
    rocolatey_lib::server::audit::emit_audit_event(
        &audit_path,
        &rocolatey_lib::server::audit::AuditEvent::new(
            rocolatey_lib::server::audit::AuditEventKind::Enrollment,
            format!(
                "Installer-account scoped local trust bootstrap for '{}'{}",
                account,
                if added_fingerprint {
                    " (fingerprint added)"
                } else {
                    " (fingerprint already present)"
                }
            ),
        )
        .with_fingerprint(client_fingerprint.clone()),
    );

    Ok(BootstrapOutcome {
        account,
        fingerprint: client_fingerprint,
        added_fingerprint,
        client_cert_path: client_cfg.cert_path.display().to_string(),
        client_key_path: client_cfg.key_path.display().to_string(),
        known_server_keys_path: client_cfg.known_server_keys_path.display().to_string(),
        authorized_keys_path: server_cfg.authorized_keys_path.display().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "roco-cmd-server-{}-{}-{}",
            name,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn test_server_cfg(dir: &Path) -> ServerTlsConfig {
        let server_dir = dir.join("server");
        ServerTlsConfig::new(
            server_dir.join("server.crt.pem"),
            server_dir.join("server.key.pem"),
            server_dir.join("authorized_keys"),
        )
    }

    fn test_client_cfg(dir: &Path) -> ClientTlsConfig {
        let client_dir = dir.join("client");
        ClientTlsConfig::new(
            client_dir.join("client.crt.pem"),
            client_dir.join("client.key.pem"),
            client_dir.join("known_server_keys"),
        )
    }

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

    #[test]
    fn bootstrap_local_trust_with_configs_is_idempotent() {
        let dir = temp_dir("bootstrap-idempotent");
        let server_cfg = test_server_cfg(&dir);
        let client_cfg = test_client_cfg(&dir);

        let first = bootstrap_local_trust_with_configs(&client_cfg, &server_cfg).unwrap();
        assert!(first.added_fingerprint);
        assert!(client_cfg.cert_path.exists());
        assert!(client_cfg.key_path.exists());
        assert!(client_cfg.known_server_keys_path.exists());
        assert!(server_cfg.authorized_keys_path.exists());

        let second = bootstrap_local_trust_with_configs(&client_cfg, &server_cfg).unwrap();
        assert!(!second.added_fingerprint);
        assert_eq!(first.fingerprint, second.fingerprint);

        let contents = fs::read_to_string(&server_cfg.authorized_keys_path).unwrap();
        let lines: Vec<_> = contents.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0], first.fingerprint);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn bootstrap_local_trust_rejects_invalid_authorized_keys() {
        let dir = temp_dir("bootstrap-invalid");
        let server_cfg = test_server_cfg(&dir);
        let client_cfg = test_client_cfg(&dir);
        fs::create_dir_all(server_cfg.cert_path.parent().unwrap()).unwrap();
        fs::create_dir_all(client_cfg.cert_path.parent().unwrap()).unwrap();
        fs::write(
            &server_cfg.authorized_keys_path,
            "not a valid fingerprint!\n",
        )
        .unwrap();

        let err = bootstrap_local_trust_with_configs(&client_cfg, &server_cfg).unwrap_err();
        assert!(
            err.to_string().contains("InvalidData")
                || err.to_string().to_lowercase().contains("invalid")
        );

        // should not clobber existing file
        let contents = fs::read_to_string(&server_cfg.authorized_keys_path).unwrap();
        assert_eq!(contents, "not a valid fingerprint!\n");
        let _ = fs::remove_dir_all(dir);
    }
}
