use crate::roco::{Feed, OutdatedInfo, Package};
use std::path::PathBuf;
pub mod audit;
pub mod authorization;
pub const ROCO_SERVER_DEFAULT_PORT: &str = "29295"; // derived from "ro" = 0x726F;
pub const ROCO_SERVER_SCHEMA_VERSION: u32 = 1;
pub const ROCO_TRUST_DIR_NAME: &str = "rocolatey";
pub const ROCO_CLIENT_TRUST_DIR_NAME: &str = "client";
pub const ROCO_SERVER_TRUST_DIR_NAME: &str = "server";
pub const ROCO_SERVER_CERT_FILE: &str = "server.crt.pem";
pub const ROCO_SERVER_KEY_FILE: &str = "server.key.pem";
pub const ROCO_SERVER_PREV_CERT_FILE: &str = "server.crt.pem.prev";
pub const ROCO_SERVER_PREV_KEY_FILE: &str = "server.key.pem.prev";
pub const ROCO_SERVER_AUTHORIZED_KEYS_FILE: &str = "authorized_keys";
pub const ROCO_SERVER_ROTATION_STATE_FILE: &str = "server_rotation_state.json";
pub const ROCO_SERVER_CONTINUITY_PROOF_FILE: &str = "server_key_continuity.json";
pub const ROCO_SERVER_EMERGENCY_OVERRIDE_FILE: &str = "emergency_override.json";
pub const ROCO_CLIENT_CERT_FILE: &str = "client.crt.pem";
pub const ROCO_CLIENT_KEY_FILE: &str = "client.key.pem";
pub const ROCO_CLIENT_KNOWN_SERVER_KEYS_FILE: &str = "known_server_keys";
pub const ROCO_CLIENT_ROTATION_STATE_FILE: &str = "client_rotation_state.json";
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RocoServerDenyCode {
    NotEnrolledClient,
    ClientCertificateMissing,
    ClientCertificateInvalid,
    ClientCertificateExpired,
    TimeSkewExceeded,
    ServerTrustMismatch,
    InvalidRequest,
    ForbiddenOperation,
    ResourceNotFound,
    InternalAuthorizationError,
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct RocoServerDenyResponse {
    pub schema_version: u32,
    pub request_id: String,
    pub code: RocoServerDenyCode,
    pub message: String,
    pub enrollment_hint: Option<String>,
    pub short_fingerprint: Option<String>,
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RocoServerTrustMode {
    EmptyEnrollment,
    Enforced,
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct RocoServerTrustStateResponse {
    pub schema_version: u32,
    pub request_id: String,
    pub trust_mode: RocoServerTrustMode,
    pub server_key_present: bool,
    pub server_cert_present: bool,
    pub authorized_key_count: usize,
    pub authorized_keys_watcher_healthy: bool,
    pub emergency_override_active: bool,
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct RocoServerTrustRenewResponse {
    pub schema_version: u32,
    pub new_server_cert_pem: String,
    pub continuity_proof: String,
    pub previous_fingerprint: String,
    pub new_fingerprint: String,
    pub issued_at_utc: String,
}
#[derive(Serialize, Deserialize, Clone)]
pub enum JobStatus {
    Pending,
    Running,
    Completed { exit_code: i32 },
    Failed { error: String },
}
#[derive(Serialize, Deserialize, Clone)]
pub struct JobState {
    pub id: Uuid,
    pub status: JobStatus,
    pub created_at: std::time::SystemTime,
    pub logs: Vec<String>, // store recent log lines
}
use serde::{Deserialize, Serialize};
use uuid::Uuid;
#[derive(Debug, Deserialize, Serialize)]
pub struct RocoServerChocoCommandRequest {
    pub command: String,
    pub args: Vec<String>,
}
#[derive(Serialize, Deserialize)]
pub struct RocoServerChocoJobIdResponse {
    pub id: String,
    pub status: String,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct RocoServerOutdatedRequest {
    pub pkg: String,
    pub pre: bool,
    pub ignore_pinned: bool,
    pub ignore_unfound: bool,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct RocoServerListRequest {
    pub filter: String,
}
#[derive(Debug, Deserialize, Serialize)]
pub struct RocoServerSearchRequest {
    pub terms: Vec<String>,
    pub prerelease: bool,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RocoServerPackagesResponse {
    pub schema_version: u32,
    pub total_count: Option<usize>,
    pub data: Vec<Package>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RocoServerFeedsResponse {
    pub schema_version: u32,
    pub data: Vec<Feed>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RocoServerOutdatedResponse {
    pub schema_version: u32,
    pub data: Vec<OutdatedInfo>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RocoServerDependencyTreeResponse {
    pub schema_version: u32,
    pub data: Vec<DependencyTreeNode>,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DependencyTreeNode {
    pub id: String,
    pub version: String,
    pub depth: usize,
    pub parent_id: Option<String>,
    pub missing: bool,
}
pub fn get_server_port() -> (bool, String) {
    std::env::var("ROCO_SERVER_PORT")
        .map(|v| (true, v))
        .unwrap_or_else(|_| (false, ROCO_SERVER_DEFAULT_PORT.to_string()))
}
pub fn get_server_ip() -> (bool, String) {
    std::env::var("ROCO_SERVER_IP")
        .map(|v| (true, v))
        .unwrap_or_else(|_| (false, "127.0.0.1".into()))
}
pub fn get_server_poll_interval_millis() -> u64 {
    std::env::var("ROCO_SERVER_POLL_MILLIS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(500)
}
#[cfg(windows)]
fn default_windows_config_root() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .map(|p| p.join("AppData").join("Roaming"))
        })
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
}
#[cfg(not(windows))]
fn default_linux_config_root() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|p| p.join(".config"))
        })
        .unwrap_or_else(|| PathBuf::from("/etc"))
}
pub fn default_client_trust_dir() -> PathBuf {
    #[cfg(windows)]
    {
        default_windows_config_root()
            .join(ROCO_TRUST_DIR_NAME)
            .join(ROCO_CLIENT_TRUST_DIR_NAME)
    }
    #[cfg(not(windows))]
    {
        default_linux_config_root()
            .join(ROCO_TRUST_DIR_NAME)
            .join(ROCO_CLIENT_TRUST_DIR_NAME)
    }
}
pub fn default_server_trust_dir() -> PathBuf {
    if let Some(override_dir) = std::env::var_os("ROCO_SERVER_TRUST_DIR") {
        return PathBuf::from(override_dir);
    }
    #[cfg(windows)]
    {
        std::env::var_os("PROGRAMDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
            .join(ROCO_TRUST_DIR_NAME)
            .join(ROCO_SERVER_TRUST_DIR_NAME)
    }
    #[cfg(not(windows))]
    {
        PathBuf::from("/etc")
            .join(ROCO_TRUST_DIR_NAME)
            .join(ROCO_SERVER_TRUST_DIR_NAME)
    }
}
pub fn default_client_cert_path() -> PathBuf {
    default_client_trust_dir().join(ROCO_CLIENT_CERT_FILE)
}
pub fn default_client_key_path() -> PathBuf {
    default_client_trust_dir().join(ROCO_CLIENT_KEY_FILE)
}
pub fn default_client_known_server_keys_path() -> PathBuf {
    default_client_trust_dir().join(ROCO_CLIENT_KNOWN_SERVER_KEYS_FILE)
}
pub fn default_server_cert_path() -> PathBuf {
    default_server_trust_dir().join(ROCO_SERVER_CERT_FILE)
}
pub fn default_server_key_path() -> PathBuf {
    default_server_trust_dir().join(ROCO_SERVER_KEY_FILE)
}
pub fn default_server_authorized_keys_path() -> PathBuf {
    default_server_trust_dir().join(ROCO_SERVER_AUTHORIZED_KEYS_FILE)
}
pub fn default_server_rotation_state_path() -> PathBuf {
    default_server_trust_dir().join(ROCO_SERVER_ROTATION_STATE_FILE)
}
pub fn default_server_continuity_proof_path() -> PathBuf {
    default_server_trust_dir().join(ROCO_SERVER_CONTINUITY_PROOF_FILE)
}
pub fn default_client_rotation_state_path() -> PathBuf {
    default_client_trust_dir().join(ROCO_CLIENT_ROTATION_STATE_FILE)
}
#[derive(Debug, Clone)]
pub struct ServerTlsConfig {
    pub cert_path: PathBuf,
    pub key_path: PathBuf,
    pub authorized_keys_path: PathBuf,
}
impl ServerTlsConfig {
    pub fn new(cert_path: PathBuf, key_path: PathBuf, authorized_keys_path: PathBuf) -> Self {
        ServerTlsConfig {
            cert_path,
            key_path,
            authorized_keys_path,
        }
    }
    pub fn cert_exists(&self) -> bool {
        self.cert_path.exists()
    }
    pub fn key_exists(&self) -> bool {
        self.key_path.exists()
    }
    pub fn authorized_keys_exist(&self) -> bool {
        self.authorized_keys_path.exists()
    }
    pub fn read_cert_pem(&self) -> Result<Vec<u8>, std::io::Error> {
        std::fs::read(&self.cert_path)
    }
    pub fn read_key_pem(&self) -> Result<Vec<u8>, std::io::Error> {
        std::fs::read(&self.key_path)
    }
    pub fn read_authorized_keys(&self) -> Result<String, std::io::Error> {
        std::fs::read_to_string(&self.authorized_keys_path)
    }
    pub fn rotation_state_path(&self) -> PathBuf {
        self.cert_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join(ROCO_SERVER_ROTATION_STATE_FILE)
    }
    pub fn continuity_proof_path(&self) -> PathBuf {
        self.cert_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join(ROCO_SERVER_CONTINUITY_PROOF_FILE)
    }
    pub fn emergency_override_path(&self) -> PathBuf {
        self.cert_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join(ROCO_SERVER_EMERGENCY_OVERRIDE_FILE)
    }
    pub fn prev_cert_path(&self) -> PathBuf {
        self.cert_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join(ROCO_SERVER_PREV_CERT_FILE)
    }
    pub fn prev_key_path(&self) -> PathBuf {
        self.key_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join(ROCO_SERVER_PREV_KEY_FILE)
    }
}
impl Default for ServerTlsConfig {
    fn default() -> Self {
        ServerTlsConfig {
            cert_path: default_server_cert_path(),
            key_path: default_server_key_path(),
            authorized_keys_path: default_server_authorized_keys_path(),
        }
    }
}
#[derive(Debug, Clone)]
pub struct ClientTlsConfig {
    pub cert_path: PathBuf,
    pub key_path: PathBuf,
    pub known_server_keys_path: PathBuf,
}
impl ClientTlsConfig {
    pub fn new(cert_path: PathBuf, key_path: PathBuf, known_server_keys_path: PathBuf) -> Self {
        ClientTlsConfig {
            cert_path,
            key_path,
            known_server_keys_path,
        }
    }
    pub fn cert_exists(&self) -> bool {
        self.cert_path.exists()
    }
    pub fn key_exists(&self) -> bool {
        self.key_path.exists()
    }
    pub fn known_server_keys_exist(&self) -> bool {
        self.known_server_keys_path.exists()
    }
    pub fn read_cert_pem(&self) -> Result<Vec<u8>, std::io::Error> {
        std::fs::read(&self.cert_path)
    }
    pub fn read_key_pem(&self) -> Result<Vec<u8>, std::io::Error> {
        std::fs::read(&self.key_path)
    }
    pub fn read_known_server_keys(&self) -> Result<String, std::io::Error> {
        std::fs::read_to_string(&self.known_server_keys_path)
    }
    pub fn rotation_state_path(&self) -> PathBuf {
        self.cert_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join(ROCO_CLIENT_ROTATION_STATE_FILE)
    }
}
impl Default for ClientTlsConfig {
    fn default() -> Self {
        ClientTlsConfig {
            cert_path: default_client_cert_path(),
            key_path: default_client_key_path(),
            known_server_keys_path: default_client_known_server_keys_path(),
        }
    }
}
/// Server TLS diagnostics for setup and troubleshooting
#[derive(Debug, Clone)]
pub struct ServerTlsDiagnostics {
    pub cert_path: PathBuf,
    pub cert_exists: bool,
    pub key_path: PathBuf,
    pub key_exists: bool,
    pub authorized_keys_path: PathBuf,
    pub authorized_keys_exist: bool,
    pub authorized_keys_valid: bool,
    pub authorized_keys_entry_count: usize,
    pub materials_ready: bool,
    pub in_empty_enrollment_mode: bool,
}
