// Copyright (c) 2026 Manfred Wallner
// SPDX-License-Identifier: BUSL-1.1

use rocolatey_lib::bootstrap;
use rocolatey_lib::server::{audit, authorization, ServerTlsConfig};

use crate::{authorized_keys_runtime::AuthorizedKeysRuntime, server_auth, serverimpl, tls};

/// Bootstrap and validate all trust material, then install the runtime authorization state.
/// Fail-closed: any error returns a message and the caller must refuse to start.
pub(crate) fn prepare_server_trust() -> Result<ServerTlsConfig, String> {
    // Bootstrap TLS materials if they don't exist (MANDATORY - fail-closed on TLS errors)
    match tls::ensure_server_tls_materials() {
        Ok(_) => {
            println!(" server TLS materials ready");
            emit_audit(
                audit::AuditEventKind::Bootstrap,
                "Server TLS materials bootstrapped and ready",
            );
        }
        Err(e) => {
            emit_audit(
                audit::AuditEventKind::Bootstrap,
                format!("FAIL-CLOSED: bootstrap failed: {}", e),
            );
            return Err(format!(
                "Failed to bootstrap TLS materials: {}. Secure-only transport requires valid TLS materials. Set ROCO_SERVER_TRUST_DIR to a writable directory.",
                e
            ));
        }
    }

    // Prune audit log at startup to enforce 14-day retention policy
    if let Err(e) = audit::prune_audit_log_if_due(&audit::server_audit_log_path()) {
        eprintln!("[AUDIT] prune failed (non-fatal): {}", e);
    }

    let tls_config = ServerTlsConfig::default();

    // Check if authorized_keys is valid (empty file is OK, unreadable/invalid is not)
    match bootstrap::validate_authorized_keys_file(&tls_config) {
        Ok(0) => {
            println!(" server in EMPTY ENROLLMENT MODE (no authorized clients)");
            emit_audit(
                audit::AuditEventKind::Enrollment,
                "Server started in empty enrollment mode (0 authorized clients)",
            );
        }
        Ok(entry_count) => {
            println!(" server has {} authorized client(s)", entry_count);
            emit_audit(
                audit::AuditEventKind::Enrollment,
                format!("Server started with {} authorized client(s)", entry_count),
            );
        }
        Err(e) => {
            return Err(format!(
                "Failed to validate authorized_keys file: {}. Path: {}",
                e,
                tls_config.authorized_keys_path.display()
            ));
        }
    }

    match bootstrap::auto_rotate_server_tls_if_due(&tls_config) {
        Ok(true) => {
            println!(
                " server identity auto-rotated from deterministic schedule (90d + jitter), overlap window active"
            );
            emit_audit(
                audit::AuditEventKind::Rotation,
                "Server identity auto-rotated per deterministic schedule (90d + jitter). Overlap window active.",
            );
        }
        Ok(false) => {}
        Err(e) => {
            return Err(format!(
                "Fail-closed: automatic rotation check failed: {}",
                e
            ))
        }
    }

    match bootstrap::validate_server_continuity_proof(&tls_config) {
        Ok(Some(proof)) => {
            let old_short = authorization::short_fingerprint(&proof.previous_identity_fingerprint);
            let new_short = authorization::short_fingerprint(&proof.new_identity_fingerprint);
            println!(
                " server continuity proof verified: {} -> {}",
                old_short, new_short
            );
            emit_audit(
                audit::AuditEventKind::ContinuityCheck,
                format!(
                    "Continuity proof verified: {} -> {} (full: {} -> {})",
                    old_short,
                    new_short,
                    proof.previous_identity_fingerprint,
                    proof.new_identity_fingerprint
                ),
            );
        }
        Ok(None) => {}
        Err(e) => {
            return Err(format!(
                "Fail-closed: continuity proof validation failed: {}",
                e
            ))
        }
    }

    let pem = std::fs::read(&tls_config.cert_path).map_err(|e| {
        format!(
            "Fail-closed: could not read server certificate at {}: {}",
            tls_config.cert_path.display(),
            e
        )
    })?;
    match authorization::evaluate_certificate_time_now(&pem) {
        Ok(authorization::CertificateTimeStatus::Valid) => {}
        Ok(authorization::CertificateTimeStatus::Expired) => {
            emit_audit(
                audit::AuditEventKind::ExpiryFailure,
                "FAIL-CLOSED: server certificate expired at startup. Service cannot start.",
            );
            return Err("Fail-closed: server certificate expired.".to_string());
        }
        Ok(authorization::CertificateTimeStatus::TimeSkewExceeded) => {
            emit_audit(
                audit::AuditEventKind::ExpiryFailure,
                "FAIL-CLOSED: system clock skew exceeds 8 minutes at startup. Check NTP synchronization.",
            );
            return Err("Fail-closed: system clock skew exceeds 8 minutes.".to_string());
        }
        Err(e) => {
            return Err(format!(
                "Fail-closed: could not validate server certificate time: {}",
                e
            ));
        }
    }

    let auth_runtime =
        AuthorizedKeysRuntime::from_file(&tls_config.authorized_keys_path).map_err(|e| {
            format!(
                "Failed to initialize authorized_keys runtime from {}: {}",
                tls_config.authorized_keys_path.display(),
                e
            )
        })?;
    auth_runtime.start_watcher();
    server_auth::install_authorization_runtime(auth_runtime);

    Ok(tls_config)
}

/// Start the renewal-only listener on `bind_port + 1` when the overlap window is active.
pub(crate) fn spawn_renewal_server_if_overlap(
    tls_config: &ServerTlsConfig,
    bind_addr: &str,
    bind_port: u16,
) {
    match bootstrap::check_overlap_window(tls_config) {
        Ok(Some((prev_cert, _prev_key))) => {
            let state =
                bootstrap::load_rotation_state(&tls_config.rotation_state_path()).unwrap_or(None);
            let Some(state) = state else {
                return;
            };
            let Some(renew_port) = bind_port.checked_add(1) else {
                eprintln!(
                    "[WARN] Cannot start renewal listener: bind port {} is at maximum",
                    bind_port
                );
                return;
            };
            let renew_socket = match parse_socket_addr(bind_addr, renew_port) {
                Ok(addr) => addr,
                Err(e) => {
                    eprintln!("[WARN] Cannot start renewal listener: {}", e);
                    return;
                }
            };

            let new_cert_pem = std::fs::read_to_string(&tls_config.cert_path).unwrap_or_default();
            let prev_fingerprint =
                authorization::fingerprint_from_cert(&prev_cert).unwrap_or_default();
            let renewal_filter = serverimpl::create_renewal_filter(
                new_cert_pem,
                state.continuity_proof.clone().unwrap_or_default(),
                prev_fingerprint,
                state.identity_fingerprint.clone(),
                state.issued_at_utc.to_rfc3339(),
            );

            let prev_cert_path = tls_config.prev_cert_path();
            let prev_key_path = tls_config.prev_key_path();
            let auth_runtime = server_auth::get_authorization_runtime();

            tokio::spawn(async move {
                println!(
                    " renewal server binding on port {} (overlap window active)",
                    renew_port
                );
                emit_audit(
                    audit::AuditEventKind::Bootstrap,
                    format!(
                        "Renewal server started on port {} for overlap window",
                        renew_port
                    ),
                );
                if let Err(e) = crate::tls::serve_mtls(
                    renewal_filter,
                    renew_socket,
                    &prev_cert_path,
                    &prev_key_path,
                    auth_runtime,
                )
                .await
                {
                    eprintln!("[WARN] renewal server failed: {}", e);
                }
            });
        }
        Ok(None) => {}
        Err(e) => eprintln!("[WARN] Failed to check overlap window: {}", e),
    }
}

/// Verify TLS materials exist and load successfully before serving.
pub(crate) fn ensure_tls_materials_loadable(tls_config: &ServerTlsConfig) -> Result<(), String> {
    if !tls::tls_materials_exist(&tls_config.cert_path, &tls_config.key_path) {
        return Err(format!(
            "Fail-closed: TLS materials not found at {} and {}",
            tls_config.cert_path.display(),
            tls_config.key_path.display()
        ));
    }
    tls::load_server_tls_config(&tls_config.cert_path, &tls_config.key_path)
        .map_err(|e| format!("Failed to load TLS config: {}", e))
}

/// Parse a bind IPv4 address and port with actionable errors instead of panicking.
pub(crate) fn parse_socket_addr(
    bind_addr: &str,
    bind_port: u16,
) -> Result<std::net::SocketAddr, String> {
    let server_ip: std::net::Ipv4Addr = bind_addr
        .parse()
        .map_err(|_| format!("Invalid IPv4 bind address '{}'", bind_addr))?;
    Ok(std::net::SocketAddr::new(
        std::net::IpAddr::V4(server_ip),
        bind_port,
    ))
}

fn emit_audit(kind: audit::AuditEventKind, message: impl Into<String>) {
    audit::emit_audit_event(
        &audit::server_audit_log_path(),
        &audit::AuditEvent::new(kind, message),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_socket_addr_accepts_ipv4() {
        assert_eq!(
            parse_socket_addr("127.0.0.1", 29295).unwrap(),
            "127.0.0.1:29295".parse::<std::net::SocketAddr>().unwrap()
        );
    }

    #[test]
    fn parse_socket_addr_rejects_invalid_and_ipv6() {
        assert!(parse_socket_addr("not-an-ip", 29295).is_err());
        assert!(parse_socket_addr("::1", 29295).is_err());
    }
}
