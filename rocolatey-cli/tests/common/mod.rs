#![allow(dead_code)]

use std::fs;
use std::net::TcpListener;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rocolatey_lib::server::{ClientTlsConfig, ServerTlsConfig};

static SERVER_BINARY_ONCE: OnceLock<PathBuf> = OnceLock::new();

/// Temporary directory owned by a test, removed even if the test panics.
pub struct TempDirGuard {
    pub path: PathBuf,
}

impl TempDirGuard {
    pub fn new(prefix: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time before epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "rocolatey-{}-{}-{}",
            prefix,
            std::process::id(),
            unique
        ));
        fs::create_dir_all(&path).expect("create temporary test directory");
        Self { path }
    }
}

impl Deref for TempDirGuard {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TempDirGuard {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Server child process killed on drop so panics never leak test servers.
pub struct ServerProcess {
    child: Child,
}

impl Deref for ServerProcess {
    type Target = Child;

    fn deref(&self) -> &Child {
        &self.child
    }
}

impl DerefMut for ServerProcess {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl Drop for ServerProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

pub fn reserve_free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("failed to reserve an ephemeral port")
        .local_addr()
        .expect("failed to read reserved local address")
        .port()
}

pub fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create destination directory");
    for entry in fs::read_dir(src).expect("read source directory") {
        let entry = entry.expect("read directory entry");
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        let metadata = entry.metadata().expect("read directory metadata");
        if metadata.is_dir() {
            copy_dir_recursive(&src_path, &dst_path);
        } else {
            fs::copy(&src_path, &dst_path).expect("copy file");
        }
    }
}

pub fn rewrite_choco_config(home: &Path, local_repo: &Path) {
    let config_path = home.join("config/chocolatey.config");
    let config = fs::read_to_string(&config_path).expect("read fake chocolatey.config");
    let local_repo_value = local_repo.to_string_lossy().replace('&', "&amp;");
    let config = config
        .replace(
            r#"<source id="chocolatey" value="https://chocolatey.org/api/v2" disabled="false""#,
            r#"<source id="chocolatey" value="https://chocolatey.org/api/v2" disabled="true""#,
        )
        .replace(
            r#"<source id="nuget.org" value="https://api.nuget.org/v3/index.json" disabled="false""#,
            r#"<source id="nuget.org" value="https://api.nuget.org/v3/index.json" disabled="true""#,
        )
        .replace(
            r#"<source id="local-dev" value="c:/local-pkgs" disabled="true""#,
            &format!(
                r#"<source id="local-dev" value="{}" disabled="false""#,
                local_repo_value
            ),
        );
    fs::write(&config_path, config).expect("write fake chocolatey.config");
}

/// Copy the fake Chocolatey home into a unique temp directory and point its
/// `local-dev` source at `local_repo`.
pub fn prepare_choco_home(prefix: &str, local_repo: &Path) -> TempDirGuard {
    let home = TempDirGuard::new(prefix);
    copy_dir_recursive(&repo_root().join("test/fake_choco_home"), &home);
    fs::create_dir_all(home.join("lib-bad")).expect("create empty lib-bad directory");
    rewrite_choco_config(&home, local_repo);
    home
}

pub fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout must be valid UTF-8")
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("stderr must be valid UTF-8")
}

pub fn has_ansi_escape(text: &str) -> bool {
    text.contains('\x1b')
}

pub fn assert_ansi_free(output: &Output, label: &str) -> String {
    assert!(
        output.status.success(),
        "{} failed: stderr={}",
        label,
        stderr(output)
    );
    let text = stdout(output);
    assert!(
        !has_ansi_escape(&text),
        "{} must not contain ANSI escapes, got: {:?}",
        label,
        text
    );
    text
}

pub fn parse_json(output: &Output, label: &str) -> serde_json::Value {
    let text = assert_ansi_free(output, label);
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{} emitted invalid JSON ({}): {:?}", label, e, text))
}

pub fn run_roco_with_env(
    args: &[&str],
    chocolatey_home: &Path,
    port: Option<u16>,
    extra_env: &[(&str, &str)],
) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roco"));
    cmd.env("ChocolateyInstall", chocolatey_home);
    if let Some(port) = port {
        cmd.env("ROCO_SERVER_IP", "127.0.0.1")
            .env("ROCO_SERVER_PORT", port.to_string());
    }
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    cmd.args(args);
    cmd.output().expect("run roco command")
}

pub fn run_roco(args: &[&str], chocolatey_home: &Path, port: Option<u16>) -> Output {
    run_roco_with_env(args, chocolatey_home, port, &[])
}

pub fn resolve_server_binary_path() -> PathBuf {
    SERVER_BINARY_ONCE
        .get_or_init(|| {
            let repo_root = repo_root();
            let server_binary = {
                #[cfg(windows)]
                {
                    repo_root.join("target/debug/rocolatey-server.exe")
                }
                #[cfg(not(windows))]
                {
                    repo_root.join("target/debug/rocolatey-server")
                }
            };

            if !server_binary.exists() {
                let status = Command::new("cargo")
                    .current_dir(&repo_root)
                    .args(["build", "-q", "-p", "rocolatey-server"])
                    .status()
                    .expect("failed to prebuild rocolatey-server binary");
                assert!(status.success(), "failed to build rocolatey-server binary");
            }

            assert!(
                server_binary.exists(),
                "rocolatey-server binary not found at {}",
                server_binary.display()
            );

            server_binary
        })
        .clone()
}

pub fn start_server_with_env(
    port: u16,
    chocolatey_home: &Path,
    extra_env: &[(&str, &str)],
) -> ServerProcess {
    let mut command = Command::new(resolve_server_binary_path());
    command.env("ChocolateyInstall", chocolatey_home);
    for (key, value) in extra_env {
        command.env(key, value);
    }

    let child = command
        .args(["--address", "127.0.0.1", "--port", &port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("failed to start rocolatey-server binary");
    ServerProcess { child }
}

pub fn wait_for_remote_tls_deny(
    chocolatey_home: &Path,
    port: u16,
    extra_env: &[(&str, &str)],
) -> Output {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let output = run_roco_with_env(
            &["source", "--json"],
            chocolatey_home,
            Some(port),
            extra_env,
        );
        let output_stderr = stderr(&output);
        if output_stderr.contains("NotEnrolledClient")
            || output_stderr.contains("empty enrollment mode")
        {
            return output;
        }

        if Instant::now() > deadline {
            panic!(
                "server did not reach the expected deny state; last stderr was: {}",
                output_stderr
            );
        }

        thread::sleep(Duration::from_millis(250));
    }
}

pub fn wait_for_remote_tls_success(
    chocolatey_home: &Path,
    port: u16,
    extra_env: &[(&str, &str)],
) -> Output {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let output = run_roco_with_env(
            &["source", "--json"],
            chocolatey_home,
            Some(port),
            extra_env,
        );

        if output.status.success() {
            let output_stdout = stdout(&output);
            let output_stderr = stderr(&output);
            let has_ready_payload = output_stdout.contains("\"schema_version\":1")
                || output_stdout.contains("\"schema_version\": 1")
                || output_stdout.contains("local-dev");
            let has_transport_error = output_stderr.contains("Request to ")
                || output_stderr.contains("Error fetching")
                || output_stderr.contains("Connection refused")
                || output_stderr.contains("error trying to connect");

            if has_ready_payload && !has_transport_error {
                return output;
            }
        }

        if Instant::now() > deadline {
            panic!(
                "server did not reach the expected success state; last stderr was: {}",
                stderr(&output)
            );
        }

        thread::sleep(Duration::from_millis(250));
    }
}

pub fn wait_for_remote_request_without_refused(
    args: &[&str],
    chocolatey_home: &Path,
    port: u16,
    extra_env: &[(&str, &str)],
) -> Output {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        let output = run_roco_with_env(args, chocolatey_home, Some(port), extra_env);
        let output_stderr = stderr(&output);

        // Retry only for startup transport refusals; TLS verification failures should return immediately.
        if !output_stderr.contains("Connection refused")
            && !output_stderr.contains("tcp connect error")
        {
            return output;
        }

        if Instant::now() > deadline {
            panic!(
                "server never progressed past connection-refused startup window; last stderr was: {}",
                output_stderr
            );
        }

        thread::sleep(Duration::from_millis(250));
    }
}

pub fn wait_for_server_exit(
    child: &mut Child,
    timeout: Duration,
) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {
                if Instant::now() > deadline {
                    return None;
                }
            }
            Err(_) => return None,
        }
        thread::sleep(Duration::from_millis(50));
    }
}

pub fn read_client_certificate_fingerprint(client_cert_path: &Path) -> String {
    let cert_pem = fs::read(client_cert_path).expect("read client cert");
    rocolatey_lib::bootstrap::fingerprint_full(&cert_pem).expect("fingerprint client cert")
}

pub fn read_server_certificate_pem(server_cert_path: &Path) -> Vec<u8> {
    fs::read(server_cert_path).expect("read server cert")
}

pub fn client_tls_config(client_home: &Path) -> ClientTlsConfig {
    ClientTlsConfig::new(
        client_home.join("rocolatey/client/client.crt.pem"),
        client_home.join("rocolatey/client/client.key.pem"),
        client_home.join("rocolatey/client/known_server_keys"),
    )
}

pub fn server_tls_config(server_root: &Path) -> ServerTlsConfig {
    ServerTlsConfig::new(
        server_root.join("server.crt.pem"),
        server_root.join("server.key.pem"),
        server_root.join("authorized_keys"),
    )
}

/// Owned environment values for isolated client/server trust roots.
pub struct TlsTestEnv {
    client_root: String,
    server_trust: String,
}

impl TlsTestEnv {
    pub fn new(client_home: &Path, server_root: &Path) -> Self {
        Self {
            client_root: client_home.to_string_lossy().into_owned(),
            server_trust: server_root.to_string_lossy().into_owned(),
        }
    }

    pub fn pairs(&self) -> [(&str, &str); 3] {
        [
            ("XDG_CONFIG_HOME", self.client_root.as_str()),
            ("APPDATA", self.client_root.as_str()),
            ("ROCO_SERVER_TRUST_DIR", self.server_trust.as_str()),
        ]
    }
}

/// Create isolated client/server trust roots and a fake Chocolatey home.
/// The returned `workspace` guard deletes all of them on drop.
pub fn prepare_tls_test_roots(prefix: &str) -> (TempDirGuard, PathBuf, PathBuf, PathBuf, PathBuf) {
    let workspace = TempDirGuard::new(prefix);
    let client_home = workspace.join("client-home");
    let server_root = workspace.join("server-root");
    let fake_home = workspace.join("fake-choco-home");
    let fake_repo = repo_root().join("test/fake_repo");

    fs::create_dir_all(&client_home).expect("create client root");
    fs::create_dir_all(&server_root).expect("create server root");
    copy_dir_recursive(&repo_root().join("test/fake_choco_home"), &fake_home);
    fs::create_dir_all(fake_home.join("lib-bad")).expect("create empty lib-bad directory");
    rewrite_choco_config(&fake_home, &fake_repo);

    (workspace, client_home, server_root, fake_home, fake_repo)
}

/// Generate local TLS trust material via `roco server --gen-cert`.
pub fn generate_certs(fake_home: &Path, shared_env: &[(&str, &str)]) {
    let output = run_roco_with_env(&["server", "--gen-cert"], fake_home, None, shared_env);
    assert!(
        output.status.success(),
        "certificate generation failed: stdout={:?} stderr={:?}",
        stdout(&output),
        stderr(&output)
    );
}

pub fn enroll_client(client_cfg: &ClientTlsConfig, server_cfg: &ServerTlsConfig) {
    let client_fingerprint = read_client_certificate_fingerprint(&client_cfg.cert_path);
    fs::write(
        &server_cfg.authorized_keys_path,
        format!("{}\n", client_fingerprint),
    )
    .expect("write enrolled client fingerprint");
}
