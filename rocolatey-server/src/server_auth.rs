// Copyright (c) 2026 Manfred Wallner
// SPDX-License-Identifier: BUSL-1.1

use chrono::Utc;
use std::sync::OnceLock;
use uuid::Uuid;
use warp::http::StatusCode;
use warp::Filter;

use crate::authorized_keys_runtime::AuthorizedKeysRuntime;
use rocolatey_lib::server::{audit, authorization};
use rocolatey_lib::server::{
    RocoServerDenyCode, RocoServerDenyResponse, RocoServerTrustMode, RocoServerTrustStateResponse,
    ROCO_SERVER_SCHEMA_VERSION,
};

static AUTH_RUNTIME: OnceLock<AuthorizedKeysRuntime> = OnceLock::new();

pub(crate) fn install_authorization_runtime(runtime: AuthorizedKeysRuntime) {
    let _ = AUTH_RUNTIME.set(runtime);
}

pub(crate) fn get_authorization_runtime() -> AuthorizedKeysRuntime {
    AUTH_RUNTIME.get().cloned().unwrap_or_else(|| {
        let default_path = rocolatey_lib::server::default_server_authorized_keys_path();
        AuthorizedKeysRuntime::from_file(&default_path)
            .unwrap_or_else(|_| AuthorizedKeysRuntime::empty_unhealthy(&default_path))
    })
}

fn new_request_id() -> String {
    Uuid::new_v4().to_string()
}

pub(crate) fn with_request_id(
) -> impl Filter<Extract = (String,), Error = std::convert::Infallible> + Clone {
    warp::any().map(new_request_id)
}

pub(crate) fn deny_as_rejection(
    request_id: &str,
    code: RocoServerDenyCode,
    message: String,
    enrollment_hint: Option<String>,
) -> warp::Rejection {
    deny_as_rejection_with_status(
        request_id,
        code,
        message,
        enrollment_hint,
        StatusCode::FORBIDDEN,
    )
}

pub(crate) fn deny_as_rejection_with_status(
    request_id: &str,
    code: RocoServerDenyCode,
    message: String,
    enrollment_hint: Option<String>,
    status: StatusCode,
) -> warp::Rejection {
    let response = authorization::build_deny_response(
        request_id.to_string(),
        code,
        message,
        None,
        enrollment_hint,
    );
    warp::reject::custom(PhaseAuthError { response, status })
}

fn deny_with_audit(
    request_id: &str,
    code: RocoServerDenyCode,
    message: String,
    hint: Option<String>,
    fingerprint: Option<&str>,
    event: Option<audit::AuditEvent>,
) -> warp::Rejection {
    if let Some(event) = event {
        audit::emit_audit_event(&audit::server_audit_log_path(), &event);
    }
    warp::reject::custom(PhaseAuthError {
        response: authorization::build_deny_response(
            request_id.to_string(),
            code,
            message,
            fingerprint,
            hint,
        ),
        status: StatusCode::FORBIDDEN,
    })
}

/// Check authorization for a protected route.
///
/// Real mTLS is enforced at the TLS layer (client cert required + fingerprint
/// verified against authorized_keys, or emergency override fingerprint in empty
/// enrollment). This function performs defense-in-depth checks and produces the
/// structured deny/audit behavior.
pub(crate) fn check_protected_route_auth(
    request_id: &str,
    client_fingerprint: Option<String>,
) -> Result<(), warp::Rejection> {
    if cfg!(test) {
        return Ok(());
    }

    let auth_runtime = get_authorization_runtime();

    let server_cert = match std::fs::read(rocolatey_lib::server::default_server_cert_path()) {
        Ok(v) => v,
        Err(err) => {
            return Err(deny_with_audit(
                request_id,
                RocoServerDenyCode::ServerTrustMismatch,
                format!("Server trust material read failed: {}", err),
                None,
                None,
                None,
            ));
        }
    };

    match authorization::evaluate_certificate_time_now(&server_cert) {
        Ok(authorization::CertificateTimeStatus::Valid) => {}
        Ok(authorization::CertificateTimeStatus::Expired) => {
            return Err(deny_with_audit(
                request_id,
                RocoServerDenyCode::ClientCertificateExpired,
                "Server certificate has expired. Fail-closed policy denied the request."
                    .to_string(),
                Some("Rotate server identity material and restart the service.".to_string()),
                None,
                Some(
                    audit::AuditEvent::new(
                        audit::AuditEventKind::ExpiryFailure,
                        "DENY: server certificate expired",
                    )
                    .with_request_id(request_id),
                ),
            ));
        }
        Ok(authorization::CertificateTimeStatus::TimeSkewExceeded) => {
            return Err(deny_with_audit(
                request_id,
                RocoServerDenyCode::TimeSkewExceeded,
                "Clock skew exceeded 8 minutes. Fail-closed policy denied the request.".to_string(),
                Some(
                    "Check host time synchronization and retry after correcting system clock."
                        .to_string(),
                ),
                None,
                Some(
                    audit::AuditEvent::new(
                        audit::AuditEventKind::DenyDecision,
                        "DENY: clock skew exceeded 8 minutes",
                    )
                    .with_request_id(request_id),
                ),
            ));
        }
        Err(err) => {
            return Err(deny_with_audit(
                request_id,
                RocoServerDenyCode::ClientCertificateInvalid,
                format!("Certificate validation failed: {}", err),
                None,
                None,
                Some(
                    audit::AuditEvent::new(
                        audit::AuditEventKind::DenyDecision,
                        format!("DENY: certificate validation failed: {}", err),
                    )
                    .with_request_id(request_id),
                ),
            ));
        }
    }

    if !auth_runtime.watcher_healthy() {
        eprintln!(
            "[HIGH] authorized_keys watcher unhealthy. Operating with last known good key set. request_id={}",
            request_id
        );
    }

    let Some(client_fingerprint) = client_fingerprint else {
        return Err(deny_with_audit(
            request_id,
            RocoServerDenyCode::ClientCertificateMissing,
            "Client certificate is required for this endpoint.".to_string(),
            Some(
                "Present a client certificate trusted by this server (mTLS required).".to_string(),
            ),
            None,
            Some(
                audit::AuditEvent::new(
                    audit::AuditEventKind::DenyDecision,
                    "DENY: missing client certificate fingerprint from TLS layer",
                )
                .with_request_id(request_id),
            ),
        ));
    };

    let authorized_keys = auth_runtime.authorized_keys();

    if authorized_keys.is_empty() {
        let override_path =
            rocolatey_lib::server::ServerTlsConfig::default().emergency_override_path();
        match authorization::consume_emergency_override(
            &override_path,
            &client_fingerprint,
            request_id,
            Utc::now(),
        ) {
            Ok(true) => {
                eprintln!(
                    "[HIGH][AUDIT] emergency trust override accepted. request_id={} fingerprint={}",
                    request_id,
                    authorization::short_fingerprint(&client_fingerprint)
                );
                audit::emit_audit_event(
                    &audit::server_audit_log_path(),
                    &audit::AuditEvent::new(
                        audit::AuditEventKind::EmergencyOverride,
                        format!(
                            "EMERGENCY TRUST OVERRIDE accepted for fingerprint {}",
                            authorization::short_fingerprint(&client_fingerprint)
                        ),
                    )
                    .with_request_id(request_id)
                    .with_fingerprint(&client_fingerprint),
                );
                return Ok(());
            }
            Ok(false) => {}
            Err(err) => {
                return Err(deny_with_audit(
                    request_id,
                    RocoServerDenyCode::InternalAuthorizationError,
                    format!("Emergency override state invalid: {}", err),
                    None,
                    Some(&client_fingerprint),
                    Some(
                        audit::AuditEvent::new(
                            audit::AuditEventKind::EmergencyOverride,
                            format!("EMERGENCY TRUST OVERRIDE failed: {}", err),
                        )
                        .with_request_id(request_id)
                        .with_fingerprint(&client_fingerprint)
                        .with_deny_code("internal_authorization_error"),
                    ),
                ));
            }
        }

        return Err(deny_with_audit(
            request_id,
            RocoServerDenyCode::NotEnrolledClient,
            "Server is in empty enrollment mode. No clients are authorized yet.".to_string(),
            Some("An administrator must add authorized client fingerprints. Emergency override requires an explicit fingerprint-scoped environment override and is limited to one audited use within a short TTL window.".to_string()),
            Some(&client_fingerprint),
            Some(
                audit::AuditEvent::new(
                    audit::AuditEventKind::DenyDecision,
                    "DENY: server in empty enrollment mode",
                )
                .with_request_id(request_id)
                .with_fingerprint(&client_fingerprint),
            ),
        ));
    }

    if let Some(deny) = authorization::check_fingerprint_authorization(
        request_id.to_string(),
        &client_fingerprint,
        &authorized_keys,
    ) {
        audit::emit_audit_event(
            &audit::server_audit_log_path(),
            &audit::AuditEvent::new(
                audit::AuditEventKind::DenyDecision,
                format!(
                    "DENY: client not authorized ({})",
                    authorization::short_fingerprint(&client_fingerprint)
                ),
            )
            .with_request_id(request_id)
            .with_fingerprint(&client_fingerprint)
            .with_deny_code("not_enrolled_client"),
        );
        return Err(warp::reject::custom(PhaseAuthError {
            response: deny,
            status: StatusCode::FORBIDDEN,
        }));
    }

    Ok(())
}

#[derive(Debug)]
struct PhaseAuthError {
    response: RocoServerDenyResponse,
    status: StatusCode,
}

impl warp::reject::Reject for PhaseAuthError {}

pub(crate) async fn handle_phase_auth_rejection(
    err: warp::Rejection,
) -> Result<impl warp::Reply, warp::Rejection> {
    if let Some(auth_err) = err.find::<PhaseAuthError>() {
        return Ok(warp::reply::with_status(
            warp::reply::json(&auth_err.response),
            auth_err.status,
        ));
    }
    Err(err)
}

pub(crate) fn build_trust_state_response(request_id: String) -> RocoServerTrustStateResponse {
    let auth_runtime = get_authorization_runtime();
    let server_key_present = rocolatey_lib::server::default_server_key_path().exists();
    let server_cert_present = rocolatey_lib::server::default_server_cert_path().exists();
    let authorized_key_count = auth_runtime.authorized_key_count();
    let trust_mode = if authorized_key_count == 0 {
        RocoServerTrustMode::EmptyEnrollment
    } else {
        RocoServerTrustMode::Enforced
    };

    RocoServerTrustStateResponse {
        schema_version: ROCO_SERVER_SCHEMA_VERSION,
        request_id,
        trust_mode,
        server_key_present,
        server_cert_present,
        authorized_key_count,
        authorized_keys_watcher_healthy: auth_runtime.watcher_healthy(),
        emergency_override_active: authorization::emergency_trust_override_enabled(),
    }
}

/// Common protected-route extractor: validates mTLS identity/auth and yields the request id.
pub(crate) fn authorized_request(
) -> impl Filter<Extract = (String,), Error = warp::Rejection> + Clone {
    warp::header::optional::<String>("x-roco-client-fingerprint")
        .and(with_request_id())
        .and_then(
            |fingerprint: Option<String>, request_id: String| async move {
                check_protected_route_auth(&request_id, fingerprint)?;
                Ok::<_, warp::Rejection>(request_id)
            },
        )
}

pub(crate) fn json_ok<T: serde::Serialize>(
    value: T,
    status: StatusCode,
) -> Result<impl warp::Reply, warp::Rejection> {
    Ok(warp::reply::with_status(warp::reply::json(&value), status))
}

fn internal_error(request_id: &str, err: impl std::fmt::Display) -> warp::Rejection {
    deny_as_rejection(
        request_id,
        RocoServerDenyCode::InternalAuthorizationError,
        format!("Error: {}", err),
        None,
    )
}

pub(crate) fn json_result<T: serde::Serialize, E: std::fmt::Display>(
    request_id: &str,
    result: Result<T, E>,
) -> Result<impl warp::Reply, warp::Rejection> {
    match result {
        Ok(value) => json_ok(value, StatusCode::OK),
        Err(err) => Err(internal_error(request_id, err)),
    }
}
