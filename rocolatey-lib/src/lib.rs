use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::roco::roco_server;

pub mod roco;

pub static ROCO_VERBOSE: AtomicBool = AtomicBool::new(false);
pub static ROCO_REQUIRE_SSL: AtomicBool = AtomicBool::new(false);

pub mod server;

pub mod bootstrap;

pub fn set_ssl_enabled(enable_ssl: bool) {
    ROCO_REQUIRE_SSL.store(enable_ssl, Ordering::Relaxed);
}

pub fn is_ssl_required() -> bool {
    ROCO_REQUIRE_SSL.load(Ordering::Relaxed)
}

pub fn set_verbose_mode(verbose: bool) {
    ROCO_VERBOSE.store(verbose, Ordering::Relaxed);
}

pub fn is_verbose_mode() -> bool {
    ROCO_VERBOSE.load(Ordering::Relaxed)
}

pub fn println_verbose(text: &str) {
    if is_verbose_mode() {
        anstream::println!("VERBOSE: {}", text);
    }
}

/// Execute a Chocolatey command, choosing between local and server execution.
///
/// Parameters:
/// - `choco_args`: Arguments supplied to the choco command (first element
///   may be treated as the command name).
/// - `package_names`: Package names appended to the command arguments.
///
/// Returns `true` if the invoked execution path (local or server) reports
/// success, `false` on failure.
pub async fn run_choco(choco_args: &[&str], package_names: &[&str]) -> i32 {
    // If we are already elevated, run locally (preferred for admin access).
    if crate::is_elevated().unwrap_or(false) {
        return run_local(choco_args, package_names).await;
    }

    // If we are not elevated, only use the server path when a
    // chocolatey server executable is colocated with the current executable.
    let use_server = match std::env::current_exe() {
        Ok(path) => {
            if let Some(dir) = path.parent() {
                let bases = ["rocolatey-server"];
                bases.iter().any(|b| {
                    let plain = dir.join(b);
                    let with_exe = dir.join(format!("{}.exe", b));
                    plain.exists() || with_exe.exists()
                })
            } else {
                false
            }
        }
        Err(_) => false,
    };

    if use_server {
        roco_server::run_on_server_poll(choco_args, package_names).await
    } else {
        run_local(choco_args, package_names).await
    }
}

/// Run `choco.exe` locally with the given arguments and package names.
///
/// Behavior:
/// - Spawns `choco.exe` with `choco_args` and `package_names`.
/// - Inherits `stdin`, `stdout`, and `stderr` from the parent process,
///   so output and errors are streamed live to the caller's console
///   (they are not captured or returned).
/// - Blocks until the process exits and returns `true` if the
///   process exited successfully (`exit code == 0`).
///
/// Note: inheriting `stdin` allows interactive prompts from `choco.exe`.
async fn run_local(choco_args: &[&str], package_names: &[&str]) -> i32 {
    let status = Command::new("choco.exe")
        .args(choco_args)
        .args(package_names)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .expect("Failed to run choco command");

    status.code().unwrap_or(-1)
}

/// Returns Ok(true) if the current user/process is allowed to elevate,
/// Ok(false) if not allowed, Err(...) on unexpected failures.
/// Unix: true if uid==0 or `sudo -n true` succeeds.
/// Windows: true if group list contains Administrators (SID S-1-5-32-544 or name).
pub fn can_elevate() -> Result<bool, String> {
    #[cfg(unix)]
    {
        // fast check: are we already root?
        match Command::new("id").arg("-u").output() {
            Ok(out) if out.status.success() => {
                let uid = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if uid == "0" {
                    return Ok(true);
                }
            }
            Ok(_) => {}
            Err(e) => return Err(format!("failed to run `id -u`: {}", e)),
        }

        // try passwordless sudo (non-interactive)
        match Command::new("sudo").arg("-n").arg("true").output() {
            Ok(out) => Ok(out.status.success()),
            Err(e) => Err(format!("failed to run `sudo -n true`: {}", e)),
        }
    }

    #[cfg(windows)]
    {
        match Command::new("whoami").arg("/groups").output() {
            Ok(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
                // check for Administrators SID or the group name
                if text.contains("s-1-5-32-544") || text.contains("administrators") {
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr);
                Err(format!("whoami returned non-zero: {}", err))
            }
            Err(e) => Err(format!("failed to run `whoami /groups`: {}", e)),
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        Err("unsupported platform".into())
    }
}

/// Returns Ok(true) if the current process is already elevated,
/// Ok(false) if not elevated, Err(...) on unexpected failures.
/// Unix: true if uid==0.
/// Windows: uses PowerShell to check if process is running as Administrator.
pub fn is_elevated() -> Result<bool, String> {
    #[cfg(unix)]
    {
        // fast check: are we already root?
        match Command::new("id").arg("-u").output() {
            Ok(out) if out.status.success() => {
                let uid = String::from_utf8_lossy(&out.stdout).trim().to_string();
                Ok(uid == "0")
            }
            Ok(_) => Ok(false),
            Err(e) => Err(format!("failed to run `id -u`: {}", e)),
        }
    }

    #[cfg(windows)]
    {
        // Use PowerShell to ask the .NET APIs whether we're running as Administrator.
        // This returns "True" or "False" on stdout.
        let ps_cmd = "(New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)";
        match Command::new("powershell")
            .arg("-NoProfile")
            .arg("-Command")
            .arg(ps_cmd)
            .output()
        {
            Ok(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
                if text.contains("true") {
                    Ok(true)
                } else {
                    Ok(false)
                }
            }
            Ok(out) => {
                // powerhsell ran but returned non-zero; include stderr
                let err = String::from_utf8_lossy(&out.stderr);
                Err(format!("powershell returned non-zero: {}", err))
            }
            Err(e) => Err(format!("failed to run `powershell -Command ...`: {}", e)),
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        Err("unsupported platform".into())
    }
}

#[cfg(test)]
mod tests {
    use super::bootstrap::*;

    fn backup_files_for(target_path: &std::path::Path) -> Vec<std::path::PathBuf> {
        let parent = target_path.parent().unwrap();
        let stem = target_path
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .to_string();
        let ext = target_path
            .extension()
            .map(|e| e.to_string_lossy().to_string());
        let prefix = format!("{}.", stem);
        let suffix = ext.as_ref().map(|e| format!(".{}", e)).unwrap_or_default();

        let mut out = Vec::new();
        for entry in std::fs::read_dir(parent).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if !name.starts_with(&prefix) {
                continue;
            }
            if !suffix.is_empty() && !name.ends_with(&suffix) {
                continue;
            }
            let middle_end = if suffix.is_empty() {
                name.len()
            } else {
                name.len() - suffix.len()
            };
            if middle_end <= prefix.len() {
                continue;
            }
            let middle = &name[prefix.len()..middle_end];
            if middle.chars().all(|c| c.is_ascii_digit()) {
                out.push(path);
            }
        }
        out
    }

    #[test]
    fn test_generated_certificate_validity_period() {
        let (cert_pem, _key_pem) =
            generate_self_signed_cert("test-cert", 360).expect("Failed to generate certificate");

        // Verify we got cert
        assert!(!cert_pem.is_empty(), "Certificate PEM should not be empty");

        // Parse the certificate and verify validity period
        let (_, pem) =
            x509_parser::pem::parse_x509_pem(&cert_pem).expect("Failed to parse certificate PEM");
        let (_, cert) = x509_parser::parse_x509_certificate(&pem.contents)
            .expect("Failed to parse x509 certificate");

        let not_before_ts = cert.validity().not_before.timestamp();
        let not_after_ts = cert.validity().not_after.timestamp();

        // Calculate the difference in days
        let diff_seconds = not_after_ts - not_before_ts;
        let diff_days = diff_seconds / 86400; // seconds per day

        // Verify the validity period is 360 days (allowing some tolerance for clock skew)
        assert_eq!(
            diff_days, 360,
            "Certificate validity period should be exactly 360 days"
        );
    }

    #[test]
    fn write_atomic_with_backup_prunes_to_last_three() {
        let temp_root =
            std::env::temp_dir().join(format!("roco-backup-prune-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp_root).unwrap();
        let target = temp_root.join("state.json");

        write_atomic_with_backup(&target, br#"{"v":1}"#).unwrap();
        for i in 2..=7 {
            std::thread::sleep(std::time::Duration::from_millis(2));
            let payload = format!("{{\"v\":{}}}", i);
            write_atomic_with_backup(&target, payload.as_bytes()).unwrap();
        }

        let backups = backup_files_for(&target);
        assert_eq!(backups.len(), 3, "should keep exactly 3 backups");

        let _ = std::fs::remove_dir_all(temp_root);
    }
}
