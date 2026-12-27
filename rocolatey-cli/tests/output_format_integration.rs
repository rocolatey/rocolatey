use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ODATA_FEED_XML: &[u8] = br#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:m="http://schemas.microsoft.com/ado/2007/08/dataservices/metadata" xmlns:d="http://schemas.microsoft.com/ado/2007/08/dataservices">
<entry><title>firefox</title><m:properties><d:Version>99.0.0</d:Version></m:properties></entry>
</feed>"#;

static FAKE_FEED_PORT: OnceLock<u16> = OnceLock::new();

fn fake_feed_port() -> u16 {
    *FAKE_FEED_PORT.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake NuGetV2 feed");
        let port = listener
            .local_addr()
            .expect("read fake NuGetV2 feed address")
            .port();

        // Detached thread serving the same OData response for the lifetime of the test binary.
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut stream = stream;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/atom+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    ODATA_FEED_XML.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(ODATA_FEED_XML);
                let _ = stream.flush();
            }
        });

        port
    })
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create destination directory");
    for entry in fs::read_dir(src).expect("read source directory") {
        let entry = entry.expect("read directory entry");
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if entry.metadata().expect("read directory metadata").is_dir() {
            copy_dir_recursive(&src_path, &dst_path);
        } else {
            fs::copy(&src_path, &dst_path).expect("copy file");
        }
    }
}

fn prepare_choco_home(feed_url: &str) -> PathBuf {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time before epoch")
        .as_nanos();
    let home = std::env::temp_dir().join(format!(
        "rocolatey-output-format-{}-{}",
        std::process::id(),
        unique
    ));

    copy_dir_recursive(&repo_root.join("test/fake_choco_home"), &home);

    let bad_pkg = home.join("lib-bad/badpkg");
    fs::create_dir_all(&bad_pkg).expect("create lib-bad package directory");
    fs::write(
        bad_pkg.join("badpkg.nuspec"),
        r#"<?xml version="1.0" encoding="utf-8"?><package xmlns="http://schemas.microsoft.com/packaging/2010/07/nuspec.xsd"><metadata><id>badpkg</id><version>0.1.0</version></metadata></package>"#,
    )
    .expect("write bad package nuspec");

    let pin = home.join(".chocolatey/adobeair/.pin");
    fs::create_dir_all(pin.parent().expect("pin parent")).expect("create pin directory");
    fs::write(&pin, "").expect("create .pin marker");

    let config_path = home.join("config/chocolatey.config");
    let config = fs::read_to_string(&config_path).expect("read chocolatey.config");
    let feed_url = feed_url.replace('&', "&amp;");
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
            &format!(r#"<source id="local-dev" value="{}" disabled="false""#, feed_url),
        );
    fs::write(&config_path, config).expect("write chocolatey.config");

    home
}

fn run_roco(home: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_roco"));
    cmd.env("ChocolateyInstall", home);
    cmd.env_remove("ROCO_SERVER_IP")
        .env_remove("ROCO_SERVER_PORT")
        .env_remove("NO_COLOR")
        .env_remove("CLICOLOR_FORCE");
    // Force color on globally; -r and --json must still suppress ANSI escapes.
    cmd.arg("--color").arg("always").args(args);
    cmd.output().expect("run roco command")
}

fn has_ansi_escape(text: &str) -> bool {
    text.contains('\x1b')
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("stdout must be valid UTF-8")
}

fn assert_ansi_free(output: &Output, label: &str) -> String {
    assert!(
        output.status.success(),
        "{} failed: stderr={}",
        label,
        String::from_utf8_lossy(&output.stderr)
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

fn parse_json(output: &Output, label: &str) -> serde_json::Value {
    let text = assert_ansi_free(output, label);
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{} emitted invalid JSON ({}): {:?}", label, e, text))
}

#[test]
fn list_json_emits_ansi_free_package_array() {
    let home = prepare_choco_home("http://127.0.0.1:1/unused");
    let value = parse_json(&run_roco(&home, &["list", "--json"]), "list --json");
    let packages = value.as_array().expect("list --json should emit an array");

    let firefox = packages
        .iter()
        .find(|p| p["id"] == "firefox")
        .expect("Firefox should be in list --json");
    assert_eq!(firefox["version"], "84.0.1");
    assert_eq!(firefox["pinned"], false);

    let pinned = packages
        .iter()
        .find(|p| p["id"] == "adobeair")
        .expect("adobeair should be in list --json");
    assert_eq!(pinned["pinned"], true);
}

#[test]
fn list_limit_output_is_pipe_delimited_and_ansi_free() {
    let home = prepare_choco_home("http://127.0.0.1:1/unused");
    let text = assert_ansi_free(&run_roco(&home, &["list", "-r"]), "list -r");
    assert!(text.contains("firefox|84.0.1"), "got: {:?}", text);
    assert!(!text.contains("packages installed."));
}

#[test]
fn bad_json_emits_ansi_free_package_array() {
    let home = prepare_choco_home("http://127.0.0.1:1/unused");
    let value = parse_json(&run_roco(&home, &["bad", "--json"]), "bad --json");
    let packages = value.as_array().expect("bad --json should emit an array");
    assert_eq!(packages.len(), 1);
    assert_eq!(packages[0]["id"], "badpkg");
    assert_eq!(packages[0]["version"], "0.1.0");
}

#[test]
fn bad_limit_output_is_pipe_delimited_and_ansi_free() {
    let home = prepare_choco_home("http://127.0.0.1:1/unused");
    let text = assert_ansi_free(&run_roco(&home, &["bad", "-r"]), "bad -r");
    assert_eq!(text.trim(), "badpkg|0.1.0");
    assert!(!text.contains("packages in lib-bad."));
}

#[test]
fn source_json_emits_ansi_free_feed_array() {
    let feed_url = format!("http://127.0.0.1:{}/api/v2", fake_feed_port());
    let home = prepare_choco_home(&feed_url);
    let value = parse_json(&run_roco(&home, &["source", "--json"]), "source --json");
    let feeds = value
        .as_array()
        .expect("source --json should emit an array");

    let local_dev = feeds
        .iter()
        .find(|f| f["name"] == "local-dev")
        .expect("local-dev source should be present");
    assert_eq!(local_dev["url"], feed_url);
    assert_eq!(local_dev["disabled"], false);
}

#[test]
fn source_limit_output_is_pipe_delimited_and_ansi_free() {
    let feed_url = format!("http://127.0.0.1:{}/api/v2", fake_feed_port());
    let home = prepare_choco_home(&feed_url);
    let text = assert_ansi_free(&run_roco(&home, &["source", "-r"]), "source -r");
    let expected = format!("{}|False|", feed_url);
    assert!(text.contains(&expected), "got: {:?}", text);
    assert!(!text.contains("[Disabled]"));
}

#[test]
fn outdated_json_emits_ansi_free_outdated_array() {
    let feed_url = format!("http://127.0.0.1:{}/api/v2", fake_feed_port());
    let home = prepare_choco_home(&feed_url);
    let value = parse_json(&run_roco(&home, &["outdated", "--json"]), "outdated --json");
    let rows = value
        .as_array()
        .expect("outdated --json should emit an array");

    let firefox = rows
        .iter()
        .find(|r| r["id"] == "firefox")
        .expect("outdated firefox should be reported");
    assert_eq!(firefox["local_version"], "84.0.1");
    assert_eq!(firefox["remote_version"], "99.0.0");
    assert_eq!(firefox["outdated"], true);
}

#[test]
fn outdated_limit_output_is_pipe_delimited_and_ansi_free() {
    let feed_url = format!("http://127.0.0.1:{}/api/v2", fake_feed_port());
    let home = prepare_choco_home(&feed_url);
    let text = assert_ansi_free(&run_roco(&home, &["outdated", "-r"]), "outdated -r");
    assert!(
        text.contains("firefox|84.0.1|99.0.0|false"),
        "got: {:?}",
        text
    );
    assert!(!text.contains("Outdated Packages"));
    assert!(!text.contains("Rocolatey has determined"));
}

#[test]
fn outdated_limit_and_listoutput_flags_stay_ansi_free() {
    let feed_url = format!("http://127.0.0.1:{}/api/v2", fake_feed_port());
    let home = prepare_choco_home(&feed_url);
    let text = assert_ansi_free(
        &run_roco(&home, &["outdated", "-r", "-l"]),
        "outdated -r -l",
    );
    assert!(text.contains("firefox"), "got: {:?}", text);
    assert!(!text.contains("|84.0.1|"));
    assert!(!text.contains("Outdated Packages"));
}

#[test]
fn search_json_emits_ansi_free_package_map() {
    let feed_url = format!("http://127.0.0.1:{}/api/v2", fake_feed_port());
    let home = prepare_choco_home(&feed_url);
    let value = parse_json(
        &run_roco(&home, &["search", "firefox", "--json"]),
        "search --json",
    );
    let packages = value.as_object().expect("search --json should emit a map");
    assert_eq!(packages["firefox"]["version"], "99.0.0");
}

#[test]
fn search_limit_output_is_plain_and_ansi_free() {
    let feed_url = format!("http://127.0.0.1:{}/api/v2", fake_feed_port());
    let home = prepare_choco_home(&feed_url);
    let text = assert_ansi_free(&run_roco(&home, &["search", "firefox", "-r"]), "search -r");
    assert!(text.contains("firefox [99.0.0]"), "got: {:?}", text);
    assert!(!text.contains("packages found."));
}

#[test]
fn license_json_emits_ansi_free_document() {
    let home = prepare_choco_home("http://127.0.0.1:1/unused");
    let value = parse_json(&run_roco(&home, &["license", "--json"]), "license --json");
    assert!(
        value["third_party_libraries"]
            .as_array()
            .is_some_and(|libs| !libs.is_empty()),
        "license --json should contain third party libraries"
    );
}

#[test]
fn pin_list_json_emits_ansi_free_pin_array() {
    let home = prepare_choco_home("http://127.0.0.1:1/unused");
    let value = parse_json(
        &run_roco(&home, &["pin", "list", "--json"]),
        "pin list --json",
    );
    let pins = value
        .as_array()
        .expect("pin list --json should emit an array");
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0]["id"], "adobeair");
    assert!(pins[0]["version"].is_null());
}

#[test]
fn pin_list_limit_output_is_pipe_delimited_and_ansi_free() {
    let home = prepare_choco_home("http://127.0.0.1:1/unused");
    let text = assert_ansi_free(&run_roco(&home, &["pin", "list", "-r"]), "pin list -r");
    assert_eq!(text.trim(), "adobeair|(all versions)");
    assert!(!text.contains("pinned packages."));
}

#[test]
fn json_flag_wins_when_combined_with_limit_output() {
    let feed_url = format!("http://127.0.0.1:{}/api/v2", fake_feed_port());
    let home = prepare_choco_home(&feed_url);

    for args in [
        vec!["list", "-r", "--json"],
        vec!["bad", "-r", "--json"],
        vec!["source", "-r", "--json"],
        vec!["outdated", "-r", "--json"],
        vec!["search", "firefox", "-r", "--json"],
        vec!["pin", "list", "-r", "--json"],
    ] {
        let label = format!("{} -r --json", args[0]);
        let output = run_roco(&home, &args);
        let _ = parse_json(&output, &label);
    }
}

#[test]
fn color_always_still_colors_interactive_output() {
    let feed_url = format!("http://127.0.0.1:{}/api/v2", fake_feed_port());
    let home = prepare_choco_home(&feed_url);

    for args in [
        vec!["list"],
        vec!["bad"],
        vec!["source"],
        vec!["outdated"],
        vec!["search", "firefox"],
        vec!["pin", "list"],
    ] {
        let output = run_roco(&home, &args);
        let text = stdout(&output);
        assert!(
            output.status.success() && has_ansi_escape(&text),
            "interactive {} with --color always should contain ANSI escapes, got: {:?}",
            args[0],
            text
        );
    }
}
