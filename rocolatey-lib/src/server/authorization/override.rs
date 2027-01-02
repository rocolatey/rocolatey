use std::path::Path;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

pub const EMERGENCY_TRUST_OVERRIDE_ENV: &str = "ROCO_EMERGENCY_TRUST_OVERRIDE";
pub const EMERGENCY_TRUST_OVERRIDE_TTL_SECONDS: i64 = 15 * 60;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct EmergencyOverrideRecord {
    pub fingerprint: String,
    pub expires_at_utc: DateTime<Utc>,
    pub remaining_uses: u32,
    pub last_used_request_id: Option<String>,
}

pub fn emergency_trust_override_enabled() -> bool {
    std::env::var(EMERGENCY_TRUST_OVERRIDE_ENV)
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
}

pub fn configured_emergency_override_fingerprint() -> Option<String> {
    std::env::var(EMERGENCY_TRUST_OVERRIDE_ENV)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn is_base64url_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

pub fn configured_emergency_override_matches(client_fingerprint: &str) -> bool {
    configured_emergency_override_fingerprint()
        .filter(|fp| is_base64url_token(fp))
        .map(|fp| fp == client_fingerprint)
        .unwrap_or(false)
}

pub fn load_emergency_override_record(
    path: &Path,
) -> Result<Option<EmergencyOverrideRecord>, Box<dyn std::error::Error>> {
    if !path.exists() {
        return Ok(None);
    }

    let content = std::fs::read_to_string(path)?;
    let record = serde_json::from_str::<EmergencyOverrideRecord>(&content)?;
    Ok(Some(record))
}

fn write_emergency_override_record(
    path: &Path,
    record: &EmergencyOverrideRecord,
) -> Result<(), Box<dyn std::error::Error>> {
    let content = serde_json::to_vec_pretty(record)?;
    crate::bootstrap::write_atomic_with_backup(path, &content)?;
    Ok(())
}

pub fn consume_emergency_override(
    path: &Path,
    client_fingerprint: &str,
    request_id: &str,
    now: DateTime<Utc>,
) -> Result<bool, Box<dyn std::error::Error>> {
    if !configured_emergency_override_matches(client_fingerprint) {
        return Ok(false);
    }

    let mut record = match load_emergency_override_record(path)? {
        Some(existing) if existing.fingerprint != client_fingerprint => return Ok(false),
        Some(existing) if existing.expires_at_utc > now => existing,
        _ => EmergencyOverrideRecord {
            fingerprint: client_fingerprint.to_string(),
            expires_at_utc: now + Duration::seconds(EMERGENCY_TRUST_OVERRIDE_TTL_SECONDS),
            remaining_uses: 1,
            last_used_request_id: None,
        },
    };

    if record.remaining_uses == 0 || record.expires_at_utc <= now {
        return Ok(false);
    }

    record.remaining_uses -= 1;
    record.last_used_request_id = Some(request_id.to_string());
    write_emergency_override_record(path, &record)?;
    Ok(true)
}
