use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use super::super::{RocoServerDenyCode, RocoServerDenyResponse, ROCO_SERVER_SCHEMA_VERSION};
use super::{fingerprint_from_cert, load_authorized_keys, short_fingerprint};

pub const MAX_CLOCK_SKEW_SECONDS: i64 = 8 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertificateTimeStatus {
    Valid,
    Expired,
    TimeSkewExceeded,
}

pub fn evaluate_certificate_time(
    cert_pem: &[u8],
    now: SystemTime,
) -> Result<CertificateTimeStatus, Box<dyn std::error::Error>> {
    let (_, pem) = x509_parser::pem::parse_x509_pem(cert_pem)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    let (_, cert) = x509_parser::parse_x509_certificate(&pem.contents)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;

    let not_before = cert.validity().not_before.timestamp();
    let not_after = cert.validity().not_after.timestamp();
    let now_ts = now.duration_since(UNIX_EPOCH)?.as_secs() as i64;

    if now_ts > not_after {
        return Ok(CertificateTimeStatus::Expired);
    }

    if now_ts + MAX_CLOCK_SKEW_SECONDS < not_before {
        return Ok(CertificateTimeStatus::TimeSkewExceeded);
    }

    Ok(CertificateTimeStatus::Valid)
}

pub fn evaluate_certificate_time_now(
    cert_pem: &[u8],
) -> Result<CertificateTimeStatus, Box<dyn std::error::Error>> {
    evaluate_certificate_time(cert_pem, SystemTime::now())
}

/// Build a client-facing denial response for an unauthorized or unauthenticated client
pub fn build_deny_response(
    request_id: String,
    code: RocoServerDenyCode,
    message: String,
    cert_fingerprint: Option<&str>,
    enrollment_hint: Option<String>,
) -> RocoServerDenyResponse {
    let short_fingerprint = cert_fingerprint.map(short_fingerprint);

    RocoServerDenyResponse {
        schema_version: ROCO_SERVER_SCHEMA_VERSION,
        request_id,
        code,
        message,
        enrollment_hint,
        short_fingerprint,
    }
}

/// Check client authorization for a protected route.
/// Returns None if authorized, Some(deny_response) if unauthorized.
pub fn check_authorization(
    request_id: String,
    cert_pem: Option<&[u8]>,
    authorized_keys_path: &Path,
) -> Result<Option<RocoServerDenyResponse>, Box<dyn std::error::Error>> {
    let authorized_keys = load_authorized_keys(authorized_keys_path)?;
    check_authorization_with_keys(request_id, cert_pem, &authorized_keys)
}

/// Check client authorization against a pre-loaded set of authorized fingerprints.
/// Use this overload when keys are already cached (e.g. via AuthorizedKeysRuntime)
/// to avoid redundant per-request file I/O.
pub fn check_authorization_with_keys(
    request_id: String,
    cert_pem: Option<&[u8]>,
    authorized_keys: &[String],
) -> Result<Option<RocoServerDenyResponse>, Box<dyn std::error::Error>> {
    // Check if client certificate is present
    let cert_pem = match cert_pem {
        Some(cert) => cert,
        None => {
            return Ok(Some(build_deny_response(
                request_id,
                RocoServerDenyCode::ClientCertificateMissing,
                "Client certificate is required for this endpoint".to_string(),
                None,
                Some("Please generate a client certificate and establish a mutual TLS connection. Use 'roco server --gen-cert' to generate client credentials.".to_string()),
            )));
        }
    };

    // Compute fingerprint from certificate
    let cert_fingerprint = fingerprint_from_cert(cert_pem)?;

    // Check if in empty enrollment mode
    if authorized_keys.is_empty() {
        return Ok(Some(build_deny_response(
            request_id,
            RocoServerDenyCode::NotEnrolledClient,
            format!(
                "Server is in empty enrollment mode. Your client (fingerprint: {}) is not yet enrolled.",
                short_fingerprint(&cert_fingerprint)
            ),
            Some(&cert_fingerprint),
            Some(format!(
                "Server has no authorized clients. An administrator must add your client fingerprint to the authorized_keys file. Your fingerprint is: {}",
                cert_fingerprint
            )),
        )));
    }

    // Check if client is authorized
    if !authorized_keys.contains(&cert_fingerprint) {
        return Ok(Some(build_deny_response(
            request_id,
            RocoServerDenyCode::NotEnrolledClient,
            format!(
                "Client certificate not authorized. Fingerprint: {}",
                short_fingerprint(&cert_fingerprint)
            ),
            Some(&cert_fingerprint),
            Some(format!(
                "This client is not enrolled for remote access. Contact your administrator to add your fingerprint to the authorized keys: {}",
                cert_fingerprint
            )),
        )));
    }

    Ok(None) // Client is authorized
}
