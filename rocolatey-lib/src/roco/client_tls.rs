use crate::server::ClientTlsConfig;
use std::path::Path;

/// Check if TLS client materials exist (cert and key files).
pub fn client_tls_materials_exist(cert_path: &Path, key_path: &Path) -> bool {
    cert_path.exists() && key_path.exists()
}

/// Get diagnostics about client TLS setup status
pub fn get_client_diagnostics() -> ClientTlsDiagnostics {
    let config = ClientTlsConfig::default();

    ClientTlsDiagnostics {
        cert_path: config.cert_path.clone(),
        cert_exists: config.cert_exists(),
        key_path: config.key_path.clone(),
        key_exists: config.key_exists(),
        known_server_keys_path: config.known_server_keys_path.clone(),
        known_server_keys_exist: config.known_server_keys_exist(),
        materials_ready: config.cert_exists() && config.key_exists(),
    }
}

#[derive(Debug, Clone)]
pub struct ClientTlsDiagnostics {
    pub cert_path: std::path::PathBuf,
    pub cert_exists: bool,
    pub key_path: std::path::PathBuf,
    pub key_exists: bool,
    pub known_server_keys_path: std::path::PathBuf,
    pub known_server_keys_exist: bool,
    pub materials_ready: bool,
}
