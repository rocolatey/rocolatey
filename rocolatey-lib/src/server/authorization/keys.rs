use std::path::Path;

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct AuthorizedKeysWarning {
    pub line_number: usize,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct AuthorizedKeysParseResult {
    pub fingerprints: Vec<String>,
    pub warnings: Vec<AuthorizedKeysWarning>,
}

pub fn parse_authorized_keys_with_warnings(content: &str) -> AuthorizedKeysParseResult {
    let mut fingerprints = Vec::new();
    let mut warnings = Vec::new();

    for (idx, raw_line) in content.lines().enumerate() {
        let line_number = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if line.split_whitespace().count() != 1 {
            warnings.push(AuthorizedKeysWarning {
                line_number,
                message: "expected one fingerprint token per line".to_string(),
            });
            continue;
        }

        if !line
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        {
            warnings.push(AuthorizedKeysWarning {
                line_number,
                message: "invalid fingerprint: only base64url characters are allowed".to_string(),
            });
            continue;
        }

        fingerprints.push(line.to_string());
    }

    AuthorizedKeysParseResult {
        fingerprints,
        warnings,
    }
}

/// Parse and validate authorized_keys content with strict policy:
/// - one token per line
/// - comments and blank lines are ignored
/// - fingerprints must be base64url
pub fn parse_authorized_keys_strict(content: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();

    for (idx, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if line.split_whitespace().count() != 1 {
            return Err(format!(
                "invalid authorized_keys format at line {}: expected one fingerprint token per line",
                idx + 1
            ));
        }

        if !line
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
        {
            return Err(format!(
                "invalid authorized_keys fingerprint at line {}: only base64url characters are allowed",
                idx + 1
            ));
        }

        out.push(line.to_string());
    }

    Ok(out)
}

pub fn load_authorized_keys_with_warnings(
    path: &Path,
) -> Result<AuthorizedKeysParseResult, Box<dyn std::error::Error>> {
    let content = std::fs::read_to_string(path)?;
    Ok(parse_authorized_keys_with_warnings(&content))
}

/// Compute the SPKI SHA-256 fingerprint of a DER-encoded X.509 certificate in base64url format.
/// Hashing canonical DER (instead of PEM text) keeps fingerprints identical across platforms
/// and text encodings.
pub fn fingerprint_cert_der(cert_der: &[u8]) -> Result<String, Box<dyn std::error::Error>> {
    let (_, cert) = x509_parser::parse_x509_certificate(cert_der)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    let digest = Sha256::digest(cert.public_key().raw);
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest.as_slice()))
}

/// Compute the SPKI SHA-256 fingerprint of a PEM-encoded X.509 certificate.
pub fn fingerprint_from_cert(cert_pem: &[u8]) -> Result<String, Box<dyn std::error::Error>> {
    let (_, pem) = x509_parser::pem::parse_x509_pem(cert_pem)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    fingerprint_cert_der(&pem.contents)
}

/// Get the short form of a fingerprint (first 12 characters)
pub fn short_fingerprint(full_fp: &str) -> String {
    full_fp.chars().take(12).collect()
}
