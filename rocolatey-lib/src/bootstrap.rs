/// Bootstrap and key generation utilities for TLS certificate setup
use super::*;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::Digest;
use sha2::Sha256;
/// Certificate validity period in days
const CERT_VALIDITY_DAYS: u32 = 360;
/// PEM-encoded certificate and private key material from a previous rotation.
pub type OverlapWindowMaterials = (Vec<u8>, Vec<u8>);
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RotationStateRecord {
    pub identity_fingerprint: String,
    pub issued_at_utc: chrono::DateTime<chrono::Utc>,
    pub rotate_after_utc: chrono::DateTime<chrono::Utc>,
    pub overlap_until_utc: chrono::DateTime<chrono::Utc>,
    pub jitter_seconds: i64,
    pub previous_identity_fingerprint: Option<String>,
    pub continuity_proof: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerContinuityProofRecord {
    pub previous_identity_fingerprint: String,
    pub new_identity_fingerprint: String,
    pub continuity_proof: String,
    pub issued_at_utc: chrono::DateTime<chrono::Utc>,
}
const MAX_BACKUPS_PER_TARGET: usize = 3;
fn write_rotation_state(
    rotation_state_path: &Path,
    cert_pem: &[u8],
    previous_identity_fingerprint: Option<String>,
) -> Result<RotationStateRecord, Box<dyn std::error::Error>> {
    let identity_fingerprint = fingerprint_full(cert_pem)?;
    let issued_at_utc = chrono::Utc::now();
    let window =
        server::authorization::compute_rotation_window(issued_at_utc, &identity_fingerprint);
    let continuity_proof = previous_identity_fingerprint
        .as_ref()
        .map(|old| server::authorization::build_continuity_proof(old, &identity_fingerprint));
    let record = RotationStateRecord {
        identity_fingerprint,
        issued_at_utc,
        rotate_after_utc: window.rotate_after,
        overlap_until_utc: window.overlap_until,
        jitter_seconds: window.jitter_seconds,
        previous_identity_fingerprint,
        continuity_proof,
    };
    let serialized = serde_json::to_vec_pretty(&record)?;
    write_atomic_with_backup(rotation_state_path, &serialized)?;
    Ok(record)
}
pub fn load_rotation_state(
    rotation_state_path: &Path,
) -> Result<Option<RotationStateRecord>, Box<dyn std::error::Error>> {
    if !rotation_state_path.exists() {
        return Ok(None);
    }
    let content = std::fs::read_to_string(rotation_state_path)?;
    let state = serde_json::from_str::<RotationStateRecord>(&content)?;
    Ok(Some(state))
}
/// Check if the server is currently within the overlap window after a rotation.
/// Returns Ok(Some((prev_cert_pem, prev_key_pem))) if in overlap window,
/// Ok(None) if not in overlap window or no previous materials exist.
pub fn check_overlap_window(
    config: &server::ServerTlsConfig,
) -> Result<Option<OverlapWindowMaterials>, Box<dyn std::error::Error>> {
    let state = match load_rotation_state(&config.rotation_state_path())? {
        Some(s) => s,
        None => return Ok(None),
    };
    let now = chrono::Utc::now();
    // In overlap window if: rotation has happened (rotate_after has passed) and overlap hasn't expired
    if now < state.rotate_after_utc || now >= state.overlap_until_utc {
        return Ok(None);
    }
    // Load previous cert and key
    let prev_cert_path = config.prev_cert_path();
    let prev_key_path = config.prev_key_path();
    if !prev_cert_path.exists() || !prev_key_path.exists() {
        return Ok(None);
    }
    let prev_cert = std::fs::read(&prev_cert_path)?;
    let prev_key = std::fs::read(&prev_key_path)?;
    Ok(Some((prev_cert, prev_key)))
}
pub fn auto_rotate_server_tls_if_due(
    config: &server::ServerTlsConfig,
) -> Result<bool, Box<dyn std::error::Error>> {
    if !config.cert_exists() || !config.key_exists() {
        return Ok(false);
    }
    let state = load_rotation_state(&config.rotation_state_path())?;
    let state = match state {
        Some(v) => v,
        None => {
            let cert_pem = std::fs::read(&config.cert_path)?;
            write_rotation_state(&config.rotation_state_path(), &cert_pem, None)?;
            return Ok(false);
        }
    };
    if chrono::Utc::now() >= state.rotate_after_utc {
        regenerate_server_tls_with_backup(config)?;
        return Ok(true);
    }
    Ok(false)
}
pub fn read_server_continuity_proof(
    config: &server::ServerTlsConfig,
) -> Result<Option<ServerContinuityProofRecord>, Box<dyn std::error::Error>> {
    let path = config.continuity_proof_path();
    if !path.exists() {
        return Ok(None);
    }
    let content = std::fs::read_to_string(path)?;
    let record = serde_json::from_str::<ServerContinuityProofRecord>(&content)?;
    Ok(Some(record))
}
pub fn validate_server_continuity_proof(
    config: &server::ServerTlsConfig,
) -> Result<Option<ServerContinuityProofRecord>, Box<dyn std::error::Error>> {
    let Some(record) = read_server_continuity_proof(config)? else {
        return Ok(None);
    };
    let expected = server::authorization::build_continuity_proof(
        &record.previous_identity_fingerprint,
        &record.new_identity_fingerprint,
    );
    if expected != record.continuity_proof {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "server continuity proof mismatch",
        )
        .into());
    }
    let current_cert = std::fs::read(&config.cert_path)?;
    let current_fp = fingerprint_full(&current_cert)?;
    if current_fp != record.new_identity_fingerprint {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "server continuity proof does not match current server certificate fingerprint",
        )
        .into());
    }
    Ok(Some(record))
}
/// Generate a self-signed certificate and private key for TLS.
/// Returns (cert_pem, key_pem) tuple.
pub fn generate_self_signed_cert(
    subject_cn: &str,
    days_valid: u32,
) -> Result<(Vec<u8>, Vec<u8>), Box<dyn std::error::Error>> {
    use rcgen::{Certificate, CertificateParams, DistinguishedName, DnType};
    // Generate a simple self-signed certificate
    let subject_alt_names = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    let mut params = CertificateParams::new(subject_alt_names);
    params.distinguished_name = DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, subject_cn);
    // Set validity period
    let not_before = time::OffsetDateTime::now_utc();
    let not_after = not_before + time::Duration::days(days_valid as i64);
    params.not_before = not_before;
    params.not_after = not_after;
    let cert = Certificate::from_params(params)?;
    let cert_pem = cert.serialize_pem()?;
    let key_pem = cert.serialize_private_key_pem();
    Ok((cert_pem.into_bytes(), key_pem.into_bytes()))
}
/// Write a file atomically using a temporary file and rename.
/// If the target file exists, creates a timestamped backup first.
pub fn write_atomic_with_backup(
    target_path: &Path,
    content: &[u8],
) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    // Create parent directory if needed
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut backup_path = None;
    // If file exists, create timestamped backup
    if target_path.exists() {
        let stem = target_path.file_stem().ok_or("Invalid file path")?;
        let ext = target_path.extension().unwrap_or_default();
        let parent = target_path.parent().unwrap_or_else(|| Path::new("."));
        let now = chrono::Utc::now().timestamp_millis();
        let backup_name = if !ext.is_empty() {
            format!(
                "{}.{}.{}",
                stem.to_string_lossy(),
                now,
                ext.to_string_lossy()
            )
        } else {
            format!("{}.{}", stem.to_string_lossy(), now)
        };
        let backup = parent.join(&backup_name);
        fs::copy(target_path, &backup)?;
        backup_path = Some(backup);
        prune_backups_for_target(target_path, MAX_BACKUPS_PER_TARGET)?;
    }
    // Write to temporary file (unique name prevents concurrent-write corruption)
    let temp_path = {
        let mut path = target_path.to_path_buf();
        let file_name = path
            .file_name()
            .ok_or("Invalid file name")?
            .to_string_lossy()
            .to_string();
        let unique_suffix = uuid::Uuid::new_v4().as_simple().to_string();
        path.pop();
        path.push(format!(".tmp.{}.{}", file_name, unique_suffix));
        path
    };
    fs::write(&temp_path, content)?;
    // Atomic rename
    fs::rename(&temp_path, target_path)?;
    Ok(backup_path)
}
fn prune_backups_for_target(
    target_path: &Path,
    keep_latest: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let parent = match target_path.parent() {
        Some(p) => p,
        None => return Ok(()),
    };
    let stem = target_path
        .file_stem()
        .ok_or("Invalid file path")?
        .to_string_lossy()
        .to_string();
    let ext = target_path
        .extension()
        .map(|e| e.to_string_lossy().to_string());
    let prefix = format!("{}.", stem);
    let suffix = ext.as_ref().map(|e| format!(".{}", e)).unwrap_or_default();
    let mut backups: Vec<(i64, PathBuf)> = Vec::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        if !file_name.starts_with(&prefix) {
            continue;
        }
        if !suffix.is_empty() && !file_name.ends_with(&suffix) {
            continue;
        }
        let middle_end = if suffix.is_empty() {
            file_name.len()
        } else {
            file_name.len() - suffix.len()
        };
        if middle_end <= prefix.len() {
            continue;
        }
        let middle = &file_name[prefix.len()..middle_end];
        if middle.is_empty() || !middle.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        // Use embedded timestamp from filename for reliable sorting across filesystems
        let embedded_ts = middle.parse::<i64>().unwrap_or(0);
        backups.push((embedded_ts, path));
    }
    backups.sort_by_key(|b| std::cmp::Reverse(b.0));
    for (_, path) in backups.into_iter().skip(keep_latest) {
        let _ = fs::remove_file(path);
    }
    Ok(())
}
/// Compute SHA256 fingerprint of a certificate in base64url format (short form)
pub fn fingerprint_short(cert_pem: &[u8]) -> Result<String, Box<dyn std::error::Error>> {
    let mut hasher = Sha256::new();
    hasher.update(cert_pem);
    let digest = hasher.finalize();
    let base64_digest = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest.as_slice());
    // Return first 12 chars for short fingerprint
    Ok(base64_digest.chars().take(12).collect())
}
/// Compute full SHA256 fingerprint in base64url format
pub fn fingerprint_full(cert_pem: &[u8]) -> Result<String, Box<dyn std::error::Error>> {
    let mut hasher = Sha256::new();
    hasher.update(cert_pem);
    let digest = hasher.finalize();
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest.as_slice()))
}
fn bootstrap_tls_material(
    cert_path: &Path,
    key_path: &Path,
    rotation_state_path: &Path,
    common_name: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let cert_exists = cert_path.exists();
    let key_exists = key_path.exists();
    // If both cert and key exist, no bootstrap needed
    if cert_exists && key_exists {
        return Ok(());
    }
    // If only one exists (partial state from interrupted bootstrap), remove it
    // before regenerating to avoid inconsistent material on disk
    if cert_exists {
        let _ = fs::remove_file(cert_path);
    }
    if key_exists {
        let _ = fs::remove_file(key_path);
    }
    let (cert_pem, key_pem) = generate_self_signed_cert(common_name, CERT_VALIDITY_DAYS)?;
    write_atomic_with_backup(cert_path, &cert_pem)?;
    write_atomic_with_backup(key_path, &key_pem)?;
    write_rotation_state(rotation_state_path, &cert_pem, None)?;
    Ok(())
}
/// Bootstrap client TLS materials if they don't exist
pub fn bootstrap_client_tls(
    config: &server::ClientTlsConfig,
) -> Result<(), Box<dyn std::error::Error>> {
    bootstrap_tls_material(
        &config.cert_path,
        &config.key_path,
        &config.rotation_state_path(),
        "roco-client",
    )
}
/// Bootstrap server TLS materials if they don't exist
pub fn bootstrap_server_tls(
    config: &server::ServerTlsConfig,
) -> Result<(), Box<dyn std::error::Error>> {
    bootstrap_tls_material(
        &config.cert_path,
        &config.key_path,
        &config.rotation_state_path(),
        "rocolatey-server",
    )?;
    // Ensure authorized_keys file exists (empty is OK)
    if !config.authorized_keys_exist() {
        write_atomic_with_backup(&config.authorized_keys_path, b"")?;
    }
    Ok(())
}
/// Regenerate TLS materials with timestamped backup
pub fn regenerate_server_tls_with_backup(
    config: &server::ServerTlsConfig,
) -> Result<(Option<PathBuf>, Option<PathBuf>), Box<dyn std::error::Error>> {
    let previous_identity = std::fs::read(&config.cert_path)
        .ok()
        .and_then(|pem| fingerprint_full(&pem).ok());
    // Save previous cert/key for overlap window renewal before overwriting
    if let Ok(prev_cert) = std::fs::read(&config.cert_path) {
        let _ = write_atomic_with_backup(&config.prev_cert_path(), &prev_cert);
    }
    if let Ok(prev_key) = std::fs::read(&config.key_path) {
        let _ = write_atomic_with_backup(&config.prev_key_path(), &prev_key);
    }
    let (cert_pem, key_pem) = generate_self_signed_cert("rocolatey-server", CERT_VALIDITY_DAYS)?;
    let cert_backup = write_atomic_with_backup(&config.cert_path, &cert_pem)?;
    let key_backup = write_atomic_with_backup(&config.key_path, &key_pem)?;
    let record = write_rotation_state(&config.rotation_state_path(), &cert_pem, previous_identity)?;
    if let (Some(old_fp), Some(proof)) = (
        record.previous_identity_fingerprint.clone(),
        record.continuity_proof.clone(),
    ) {
        let continuity = ServerContinuityProofRecord {
            previous_identity_fingerprint: old_fp,
            new_identity_fingerprint: record.identity_fingerprint,
            continuity_proof: proof,
            issued_at_utc: record.issued_at_utc,
        };
        write_atomic_with_backup(
            &config.continuity_proof_path(),
            serde_json::to_string_pretty(&continuity)?.as_bytes(),
        )?;
    }
    Ok((cert_backup, key_backup))
}
/// Get server TLS diagnostics for setup and troubleshooting
pub fn get_server_diagnostics() -> server::ServerTlsDiagnostics {
    get_server_diagnostics_with_config(&server::ServerTlsConfig::default())
}
/// Get server TLS diagnostics for a specific trust configuration
pub fn get_server_diagnostics_with_config(
    config: &server::ServerTlsConfig,
) -> server::ServerTlsDiagnostics {
    let cert_exists = config.cert_exists();
    let key_exists = config.key_exists();
    let authorized_keys_exist = config.authorized_keys_exist();
    let (authorized_keys_valid, authorized_keys_entry_count) = if authorized_keys_exist {
        match validate_authorized_keys_file(config) {
            Ok(count) => (true, count),
            Err(_) => (false, 0),
        }
    } else {
        (false, 0)
    };
    server::ServerTlsDiagnostics {
        cert_path: config.cert_path.clone(),
        cert_exists,
        key_path: config.key_path.clone(),
        key_exists,
        authorized_keys_path: config.authorized_keys_path.clone(),
        authorized_keys_exist,
        authorized_keys_valid,
        authorized_keys_entry_count,
        materials_ready: cert_exists && key_exists && authorized_keys_valid,
        in_empty_enrollment_mode: authorized_keys_valid && authorized_keys_entry_count == 0,
    }
}
/// Validate authorized_keys file and return number of active entries.
///
/// Accepted format:
/// - one fingerprint token per line
/// - blank lines and lines starting with '#' are ignored
/// - fingerprint tokens must use base64url charset ([A-Za-z0-9_-])
pub fn validate_authorized_keys_file(
    config: &server::ServerTlsConfig,
) -> Result<usize, Box<dyn std::error::Error>> {
    let parsed =
        server::authorization::load_authorized_keys_with_warnings(&config.authorized_keys_path)?;
    Ok(parsed.fingerprints.len())
}
