mod common;

use common::*;
use std::fs;
use std::path::{Path, PathBuf};

fn prepare_fake_chocolatey_home() -> TempDirGuard {
    common::prepare_choco_home("phase4-test", &common::repo_root().join("test/fake_repo"))
}

fn prepare_tls_test_roots() -> (TempDirGuard, PathBuf, PathBuf, PathBuf, PathBuf) {
    common::prepare_tls_test_roots("phase7-tls")
}

fn assert_local_and_server_match(chocolatey_home: &Path, args: &[&str], expect_ansi: bool) {
    // Set up TLS for server (required by secure-only transport model)
    let (_workspace, client_home, server_root, _fake_home, _) = prepare_tls_test_roots();
    let tls_env = TlsTestEnv::new(&client_home, &server_root);
    let shared_env = tls_env.pairs();

    // Generate TLS certificates
    generate_certs(chocolatey_home, &shared_env);

    // Set up client trust for server certificate
    let client_cfg = client_tls_config(&client_home);
    let server_cfg = server_tls_config(&server_root);
    let server_cert = read_server_certificate_pem(&server_cfg.cert_path);
    fs::write(&client_cfg.known_server_keys_path, server_cert).expect("write pinned server cert");

    // Enroll client automatically
    enroll_client(&client_cfg, &server_cfg);

    let port = reserve_free_port();
    let _server = start_server_with_env(port, chocolatey_home, &shared_env);

    // Wait for TLS server to be ready
    let ready_output = wait_for_remote_tls_success(chocolatey_home, port, &shared_env);
    assert!(
        ready_output.status.success(),
        "server did not become ready with TLS; stderr: {}",
        stderr(&ready_output)
    );

    // Run local command (no server, no TLS needed)
    let local = run_roco(args, chocolatey_home, None);

    // Run remote command (against TLS server with enrolled client)
    let remote = run_roco_with_env(args, chocolatey_home, Some(port), &shared_env);

    let local_stdout = stdout(&local);
    let remote_stdout = stdout(&remote);
    let local_stderr = stderr(&local);
    let remote_stderr = stderr(&remote);

    assert!(local.status.success(), "local command failed: {:?}", local);
    assert!(
        remote.status.success(),
        "server command failed: stderr={:?}",
        remote_stderr
    );
    assert_eq!(
        local_stdout, remote_stdout,
        "local and server output diverged\nlocal stderr: {:?}\nremote stderr: {:?}",
        local_stderr, remote_stderr
    );
    assert_eq!(has_ansi_escape(&local_stdout), expect_ansi);
    assert_eq!(has_ansi_escape(&remote_stdout), expect_ansi);
}

#[test]
fn list_server_backed_output_matches_local_renderer() {
    let chocolatey_home = prepare_fake_chocolatey_home();
    assert_local_and_server_match(&chocolatey_home, &["--color", "always", "list"], true);
}

#[test]
fn list_dependency_tree_server_backed_output_matches_local_renderer() {
    let chocolatey_home = prepare_fake_chocolatey_home();
    assert_local_and_server_match(
        &chocolatey_home,
        &["--color", "always", "list", "--dependency-tree"],
        true,
    );
}

#[test]
fn bad_server_backed_output_matches_local_renderer() {
    let chocolatey_home = prepare_fake_chocolatey_home();
    assert_local_and_server_match(&chocolatey_home, &["--color", "always", "bad"], true);
}

#[test]
fn source_server_backed_output_matches_local_renderer() {
    let chocolatey_home = prepare_fake_chocolatey_home();
    assert_local_and_server_match(&chocolatey_home, &["--color", "always", "source"], true);
}

#[test]
fn outdated_server_backed_output_matches_local_renderer() {
    let chocolatey_home = prepare_fake_chocolatey_home();
    assert_local_and_server_match(
        &chocolatey_home,
        &["--color", "always", "outdated", "Firefox"],
        true,
    );
}

#[test]
fn search_server_backed_output_matches_local_renderer() {
    let chocolatey_home = prepare_fake_chocolatey_home();
    assert_local_and_server_match(
        &chocolatey_home,
        &["--color", "always", "search", "Firefox"],
        false,
    );
}

#[test]
fn server_json_and_limitoutput_remain_ansi_free() {
    let chocolatey_home = prepare_fake_chocolatey_home();

    // Set up TLS for server (required by secure-only transport model)
    let (_workspace, client_home, server_root, _fake_home, _) = prepare_tls_test_roots();
    let tls_env = TlsTestEnv::new(&client_home, &server_root);
    let shared_env = tls_env.pairs();

    // Generate TLS certificates
    generate_certs(&chocolatey_home, &shared_env);

    // Set up client trust for server certificate
    let client_cfg = client_tls_config(&client_home);
    let server_cfg = server_tls_config(&server_root);
    let server_cert = read_server_certificate_pem(&server_cfg.cert_path);
    fs::write(&client_cfg.known_server_keys_path, server_cert).expect("write pinned server cert");

    // Enroll client automatically
    enroll_client(&client_cfg, &server_cfg);

    let port = reserve_free_port();
    let _server = start_server_with_env(port, &chocolatey_home, &shared_env);

    // Wait for TLS server to be ready
    let ready_output = wait_for_remote_tls_success(&chocolatey_home, port, &shared_env);
    assert!(
        ready_output.status.success(),
        "server did not become ready with TLS"
    );

    let json_output = run_roco_with_env(
        &["--color", "always", "list", "--json"],
        &chocolatey_home,
        Some(port),
        &shared_env,
    );
    let limit_output = run_roco_with_env(
        &["--color", "always", "outdated", "Firefox", "-r"],
        &chocolatey_home,
        Some(port),
        &shared_env,
    );

    let json_stdout = stdout(&json_output);
    let limit_stdout = stdout(&limit_output);

    assert!(
        json_output.status.success(),
        "json command failed: {:?}",
        json_output
    );
    assert!(
        limit_output.status.success(),
        "limitoutput command failed: {:?}",
        limit_output
    );
    assert!(
        !has_ansi_escape(&json_stdout),
        "json output must stay plain text"
    );
    assert!(
        !has_ansi_escape(&limit_stdout),
        "limitoutput must stay plain text"
    );
    assert!(json_stdout.contains("\"schema_version\":1"));
}

#[test]
fn live_tls_source_request_denies_then_succeeds_after_enrollment() {
    let (_workspace, client_home, server_root, fake_home, _) = prepare_tls_test_roots();

    let tls_env = TlsTestEnv::new(&client_home, &server_root);
    let shared_env = tls_env.pairs();

    generate_certs(&fake_home, &shared_env);

    let client_cfg = client_tls_config(&client_home);
    let server_cfg = server_tls_config(&server_root);
    let server_cert = read_server_certificate_pem(&server_cfg.cert_path);
    fs::write(&client_cfg.known_server_keys_path, server_cert).expect("write pinned server cert");

    let port = reserve_free_port();
    let _server = start_server_with_env(port, &fake_home, &shared_env);

    let deny_output = wait_for_remote_tls_deny(&fake_home, port, &shared_env);
    let deny_stderr = stderr(&deny_output);
    assert!(
        deny_stderr.contains("NotEnrolledClient") || deny_stderr.contains("empty enrollment mode")
    );

    enroll_client(&client_cfg, &server_cfg);

    let success_output = wait_for_remote_tls_success(&fake_home, port, &shared_env);
    let success_stdout = stdout(&success_output);
    assert!(
        success_output.status.success(),
        "source request should succeed after enrollment"
    );
    assert!(success_stdout.contains("schema_version") || success_stdout.contains("local-dev"));
}
