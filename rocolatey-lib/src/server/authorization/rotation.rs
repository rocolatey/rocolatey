use base64::Engine;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const ROTATION_CADENCE_DAYS: i64 = 90;
pub const OVERLAP_WINDOW_DAYS: i64 = 30;
pub const ROTATION_JITTER_MAX_SECONDS: i64 = 7 * 24 * 60 * 60; // 7 days

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct RotationWindow {
    pub issued_at: DateTime<Utc>,
    pub rotate_after: DateTime<Utc>,
    pub overlap_until: DateTime<Utc>,
    pub jitter_seconds: i64,
}

pub fn deterministic_rotation_jitter_seconds(seed: &str) -> i64 {
    let mut hasher = Sha256::new();
    hasher.update(seed.as_bytes());
    let digest = hasher.finalize();

    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    let raw = u64::from_be_bytes(bytes);

    let span = (ROTATION_JITTER_MAX_SECONDS * 2 + 1) as u64;
    let offset = (raw % span) as i64;
    offset - ROTATION_JITTER_MAX_SECONDS
}

pub fn compute_rotation_window(
    issued_at: DateTime<Utc>,
    deterministic_seed: &str,
) -> RotationWindow {
    let jitter_seconds = deterministic_rotation_jitter_seconds(deterministic_seed);
    let rotate_after =
        issued_at + Duration::days(ROTATION_CADENCE_DAYS) + Duration::seconds(jitter_seconds);
    let overlap_until = rotate_after + Duration::days(OVERLAP_WINDOW_DAYS);

    RotationWindow {
        issued_at,
        rotate_after,
        overlap_until,
        jitter_seconds,
    }
}

pub fn build_continuity_proof(previous_fingerprint: &str, next_fingerprint: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(previous_fingerprint.as_bytes());
    hasher.update(b"->");
    hasher.update(next_fingerprint.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hasher.finalize())
}

pub fn verify_continuity_proof(
    previous_fingerprint: &str,
    next_fingerprint: &str,
    proof: &str,
) -> bool {
    build_continuity_proof(previous_fingerprint, next_fingerprint) == proof
}
