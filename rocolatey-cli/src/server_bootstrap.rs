use rocolatey_lib::bootstrap;
use rocolatey_lib::server::{ClientTlsConfig, ServerTlsConfig};
use std::fs;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BootstrapOutcome {
    pub(crate) account: String,
    pub(crate) fingerprint: String,
    pub(crate) added_fingerprint: bool,
    pub(crate) client_cert_path: String,
    pub(crate) client_key_path: String,
    pub(crate) known_server_keys_path: String,
    pub(crate) authorized_keys_path: String,
}

pub(crate) fn print_bootstrap_outcome(outcome: &BootstrapOutcome) {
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

pub(crate) fn bootstrap_local_trust() -> Result<BootstrapOutcome, Box<dyn std::error::Error>> {
    let client_cfg = ClientTlsConfig::default();
    let server_cfg = ServerTlsConfig::default();
    bootstrap_local_trust_with_configs(&client_cfg, &server_cfg)
}

pub(crate) fn bootstrap_local_trust_with_configs(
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
    use std::path::Path;

    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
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
            Self(dir)
        }
    }

    impl std::ops::Deref for TempDir {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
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
    fn bootstrap_local_trust_with_configs_is_idempotent() {
        let dir = TempDir::new("bootstrap-idempotent");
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
    }

    #[test]
    fn bootstrap_local_trust_rejects_invalid_authorized_keys() {
        let dir = TempDir::new("bootstrap-invalid");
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
    }
}
