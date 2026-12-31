use std::path::Path;

use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const EMERGENCY_TRUST_OVERRIDE_HEADER: &str = "x-roco-client-fingerprint";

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

/// Parse the authorized_keys file and return a set of valid fingerprints.
/// Lines starting with '#' or blank lines are ignored.
/// Each line should contain a single SPKI SHA-256 fingerprint in base64url format.
pub fn parse_authorized_keys(content: &str) -> Vec<String> {
    content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.to_string())
        .collect()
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

/// Load authorized keys from file path
pub fn load_authorized_keys(path: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let content = std::fs::read_to_string(path)?;
    Ok(parse_authorized_keys(&content))
}

pub fn load_authorized_keys_with_warnings(
    path: &Path,
) -> Result<AuthorizedKeysParseResult, Box<dyn std::error::Error>> {
    let content = std::fs::read_to_string(path)?;
    Ok(parse_authorized_keys_with_warnings(&content))
}

pub fn load_authorized_keys_strict(path: &Path) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let content = std::fs::read_to_string(path)?;
    parse_authorized_keys_strict(&content)
        .map_err(|msg| std::io::Error::new(std::io::ErrorKind::InvalidData, msg).into())
}

/// Compute the SPKI SHA-256 fingerprint of a certificate in base64url format
pub fn fingerprint_from_cert(cert_pem: &[u8]) -> Result<String, Box<dyn std::error::Error>> {
    let mut hasher = Sha256::new();
    hasher.update(cert_pem);
    let digest = hasher.finalize();
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest.as_slice()))
}

/// Get the short form of a fingerprint (first 12 characters)
pub fn short_fingerprint(full_fp: &str) -> String {
    full_fp.chars().take(12).collect()
}

/// Check if a certificate fingerprint is in the authorized keys file
pub fn is_authorized(
    cert_fingerprint: &str,
    authorized_keys_path: &Path,
) -> Result<bool, Box<dyn std::error::Error>> {
    if !authorized_keys_path.exists() {
        return Ok(false);
    }

    let authorized_keys = load_authorized_keys(authorized_keys_path)?;
    Ok(authorized_keys.contains(&cert_fingerprint.to_string()))
}

/// Get the count of authorized keys
pub fn authorized_key_count(
    authorized_keys_path: &Path,
) -> Result<usize, Box<dyn std::error::Error>> {
    if !authorized_keys_path.exists() {
        return Ok(0);
    }

    let content = std::fs::read_to_string(authorized_keys_path)?;
    let keys = parse_authorized_keys(&content);
    Ok(keys.len())
}

/// Check if the system is in empty enrollment mode (0 authorized keys)
pub fn is_empty_enrollment_mode(
    authorized_keys_path: &Path,
) -> Result<bool, Box<dyn std::error::Error>> {
    let count = authorized_key_count(authorized_keys_path)?;
    Ok(count == 0)
}
