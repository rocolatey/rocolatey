use super::super::{RocoServerDenyCode, ROCO_SERVER_SCHEMA_VERSION};
use super::*;
use chrono::{Duration, Utc};

static OVERRIDE_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn test_parse_authorized_keys() {
    let content = r#"
# This is a comment
abc123def456ghi789jkl012mno345pqr

# Another comment

xyz789uvw456rst123opq012mno345pqr
"#;
    let keys = parse_authorized_keys_with_warnings(content).fingerprints;
    assert_eq!(keys.len(), 2);
    assert!(keys.contains(&"abc123def456ghi789jkl012mno345pqr".to_string()));
    assert!(keys.contains(&"xyz789uvw456rst123opq012mno345pqr".to_string()));
}

#[test]
fn test_short_fingerprint() {
    let full = "abc123def456ghi789jkl012mno345pqr";
    let short = short_fingerprint(full);
    assert_eq!(short, "abc123def456");
}

#[test]
fn tolerant_parser_keeps_valid_and_reports_warnings() {
    let content = "\n# comment\nvalid_token\nbad token pair\ninvalid!token\nnext_valid\n";
    let parsed = parse_authorized_keys_with_warnings(content);

    assert_eq!(parsed.fingerprints, vec!["valid_token", "next_valid"]);
    assert_eq!(parsed.warnings.len(), 2);
    assert_eq!(parsed.warnings[0].line_number, 4);
    assert_eq!(parsed.warnings[1].line_number, 5);
}

#[test]
fn tolerant_loader_does_not_fail_on_malformed_lines() {
    let path = std::env::temp_dir().join(format!(
        "roco-authorized-keys-tolerant-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&path, "good_token\nbad token\nalso_good\ninvalid!\n").unwrap();

    let parsed = load_authorized_keys_with_warnings(&path).unwrap();
    assert_eq!(parsed.fingerprints, vec!["good_token", "also_good"]);
    assert_eq!(parsed.warnings.len(), 2);

    let _ = std::fs::remove_file(path);
}

#[test]
fn strict_parser_rejects_whitespace_tokens() {
    let content = "good_token second_token\n";
    let err = parse_authorized_keys_strict(content).expect_err("must reject multi token line");
    assert!(err.contains("line 1"));
}

#[test]
fn jitter_is_deterministic() {
    let a = deterministic_rotation_jitter_seconds("seed-a");
    let b = deterministic_rotation_jitter_seconds("seed-a");
    assert_eq!(a, b);
    assert!(a >= -ROTATION_JITTER_MAX_SECONDS);
    assert!(a <= ROTATION_JITTER_MAX_SECONDS);
}

#[test]
fn continuity_proof_roundtrip() {
    let old_fp = "oldfingerprint";
    let new_fp = "newfingerprint";
    let proof = build_continuity_proof(old_fp, new_fp);
    assert!(verify_continuity_proof(old_fp, new_fp, &proof));
    assert!(!verify_continuity_proof(old_fp, "other", &proof));
}

#[test]
fn emergency_override_requires_exact_fingerprint_match() {
    let _guard = OVERRIDE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var(EMERGENCY_TRUST_OVERRIDE_ENV, "override-fingerprint");
    assert!(configured_emergency_override_matches(
        "override-fingerprint"
    ));
    assert!(!configured_emergency_override_matches(
        "different-fingerprint"
    ));
    std::env::remove_var(EMERGENCY_TRUST_OVERRIDE_ENV);
}

#[test]
fn emergency_override_is_one_shot_within_ttl() {
    let _guard = OVERRIDE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!(
        "roco-emergency-override-{}.json",
        uuid::Uuid::new_v4()
    ));
    let now = Utc::now();

    std::env::set_var(EMERGENCY_TRUST_OVERRIDE_ENV, "override-fingerprint");

    let first = consume_emergency_override(&path, "override-fingerprint", "req-1", now).unwrap();
    let second = consume_emergency_override(
        &path,
        "override-fingerprint",
        "req-2",
        now + Duration::seconds(5),
    )
    .unwrap();

    assert!(first);
    assert!(!second);

    let record = load_emergency_override_record(&path).unwrap().unwrap();
    assert_eq!(record.remaining_uses, 0);
    assert_eq!(record.last_used_request_id.as_deref(), Some("req-1"));

    std::env::remove_var(EMERGENCY_TRUST_OVERRIDE_ENV);
    let _ = std::fs::remove_file(path);
}

#[test]
fn emergency_override_reopens_after_ttl_expiry() {
    let _guard = OVERRIDE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!(
        "roco-emergency-override-{}.json",
        uuid::Uuid::new_v4()
    ));
    let now = Utc::now();

    std::env::set_var(EMERGENCY_TRUST_OVERRIDE_ENV, "override-fingerprint");

    assert!(consume_emergency_override(&path, "override-fingerprint", "req-1", now).unwrap());
    assert!(consume_emergency_override(
        &path,
        "override-fingerprint",
        "req-2",
        now + Duration::seconds(EMERGENCY_TRUST_OVERRIDE_TTL_SECONDS + 1),
    )
    .unwrap());

    std::env::remove_var(EMERGENCY_TRUST_OVERRIDE_ENV);
    let _ = std::fs::remove_file(path);
}

mod phase7_tests {
    use super::*;
    use std::time::{Duration as StdDuration, SystemTime};

    // --- Helpers ---

    /// Generate a self-signed cert PEM valid within [now - 1d, now + days_valid].
    fn make_cert_valid_for_days(days_valid: i64) -> Vec<u8> {
        use rcgen::{Certificate, CertificateParams, DistinguishedName, DnType};
        let mut params = CertificateParams::new(vec!["localhost".to_string()]);
        params.distinguished_name = DistinguishedName::new();
        params
            .distinguished_name
            .push(DnType::CommonName, "roco-test");
        let not_before = time::OffsetDateTime::now_utc() - time::Duration::days(1);
        let not_after = not_before + time::Duration::days(days_valid + 1);
        params.not_before = not_before;
        params.not_after = not_after;
        Certificate::from_params(params)
            .unwrap()
            .serialize_pem()
            .unwrap()
            .into_bytes()
    }

    /// Generate a cert PEM that expired `days_ago` days ago.
    fn make_expired_cert(days_ago: i64) -> Vec<u8> {
        use rcgen::{Certificate, CertificateParams, DistinguishedName, DnType};
        let mut params = CertificateParams::new(vec!["localhost".to_string()]);
        params.distinguished_name = DistinguishedName::new();
        params
            .distinguished_name
            .push(DnType::CommonName, "roco-expired");
        let not_before = time::OffsetDateTime::now_utc() - time::Duration::days(days_ago + 5);
        let not_after = not_before + time::Duration::days(4); // expired days_ago days ago
        params.not_before = not_before;
        params.not_after = not_after;
        Certificate::from_params(params)
            .unwrap()
            .serialize_pem()
            .unwrap()
            .into_bytes()
    }

    /// Generate a cert PEM whose validity starts far in the future (beyond clock skew).
    fn make_future_cert(hours_in_future: i64) -> Vec<u8> {
        use rcgen::{Certificate, CertificateParams, DistinguishedName, DnType};
        let mut params = CertificateParams::new(vec!["localhost".to_string()]);
        params.distinguished_name = DistinguishedName::new();
        params
            .distinguished_name
            .push(DnType::CommonName, "roco-future");
        let not_before = time::OffsetDateTime::now_utc() + time::Duration::hours(hours_in_future);
        let not_after = not_before + time::Duration::days(90);
        params.not_before = not_before;
        params.not_after = not_after;
        Certificate::from_params(params)
            .unwrap()
            .serialize_pem()
            .unwrap()
            .into_bytes()
    }

    fn make_temp_keys_file(content: &str) -> std::path::PathBuf {
        let id = uuid::Uuid::new_v4().to_string();
        let path = std::env::temp_dir().join(format!("roco-test-keys-{}", id));
        std::fs::write(&path, content).unwrap();
        path
    }

    // --- Certificate time evaluation ---

    #[test]
    fn cert_time_valid_returns_valid() {
        let cert_pem = make_cert_valid_for_days(90);
        let status = evaluate_certificate_time_now(&cert_pem).unwrap();
        assert_eq!(status, CertificateTimeStatus::Valid);
    }

    #[test]
    fn cert_time_expired_returns_expired() {
        let cert_pem = make_expired_cert(2);
        let status = evaluate_certificate_time_now(&cert_pem).unwrap();
        assert_eq!(status, CertificateTimeStatus::Expired);
    }

    #[test]
    fn cert_time_future_beyond_skew_returns_time_skew_exceeded() {
        // Cert starts 2 hours in the future, MAX_CLOCK_SKEW_SECONDS = 8 min → time skew exceeded
        let cert_pem = make_future_cert(2);
        let status = evaluate_certificate_time_now(&cert_pem).unwrap();
        assert_eq!(status, CertificateTimeStatus::TimeSkewExceeded);
    }

    #[test]
    fn cert_time_evaluate_with_explicit_time_expired() {
        let cert_pem = make_cert_valid_for_days(1);
        // Simulate checking "in the future" when cert is no longer valid
        let far_future = SystemTime::now() + StdDuration::from_secs(365 * 24 * 60 * 60 * 2);
        let status = evaluate_certificate_time(&cert_pem, far_future).unwrap();
        assert_eq!(status, CertificateTimeStatus::Expired);
    }

    // --- Deny response code mapping ---

    #[test]
    fn deny_response_maps_code_and_preserves_request_id() {
        let response = build_deny_response(
            "req-abc-123".to_string(),
            RocoServerDenyCode::NotEnrolledClient,
            "not enrolled".to_string(),
            None,
            Some("enroll hint".to_string()),
        );
        assert_eq!(response.code, RocoServerDenyCode::NotEnrolledClient);
        assert_eq!(response.request_id, "req-abc-123");
        assert!(response.enrollment_hint.is_some());
        assert!(response.short_fingerprint.is_none());
        assert_eq!(response.schema_version, ROCO_SERVER_SCHEMA_VERSION);
    }

    #[test]
    fn deny_response_with_fingerprint_shows_short_12_chars() {
        let full_fp = "abcdefghijklmnopqrstuvwxyz012345";
        let response = build_deny_response(
            "req-xyz".to_string(),
            RocoServerDenyCode::NotEnrolledClient,
            "not enrolled".to_string(),
            Some(full_fp),
            None,
        );
        assert_eq!(response.short_fingerprint.as_deref(), Some("abcdefghijkl"));
    }

    #[test]
    fn deny_response_all_codes_are_constructable() {
        let codes = [
            RocoServerDenyCode::NotEnrolledClient,
            RocoServerDenyCode::ClientCertificateMissing,
            RocoServerDenyCode::ClientCertificateInvalid,
            RocoServerDenyCode::ClientCertificateExpired,
            RocoServerDenyCode::TimeSkewExceeded,
            RocoServerDenyCode::ServerTrustMismatch,
            RocoServerDenyCode::InvalidRequest,
            RocoServerDenyCode::ForbiddenOperation,
            RocoServerDenyCode::ResourceNotFound,
            RocoServerDenyCode::InternalAuthorizationError,
        ];
        for code in codes {
            let r =
                build_deny_response("r".to_string(), code.clone(), "msg".to_string(), None, None);
            assert_eq!(r.code, code);
        }
    }

    // --- Rotation window ---

    #[test]
    fn rotation_window_rotate_after_is_approximately_90_days() {
        let now = chrono::Utc::now();
        let window = compute_rotation_window(now, "test-seed-rotation");
        let delta = window.rotate_after - now;
        // Should be 90 days ± 7 days jitter
        assert!(delta.num_days() >= 83);
        assert!(delta.num_days() <= 97);
    }

    #[test]
    fn rotation_window_overlap_is_exactly_30_days_after_rotate() {
        let now = chrono::Utc::now();
        let window = compute_rotation_window(now, "test-seed-overlap");
        let overlap_delta = window.overlap_until - window.rotate_after;
        assert_eq!(overlap_delta.num_days(), OVERLAP_WINDOW_DAYS);
    }

    #[test]
    fn rotation_window_different_seeds_produce_different_jitter() {
        let now = chrono::Utc::now();
        let a = compute_rotation_window(now, "seed-alpha");
        let b = compute_rotation_window(now, "seed-beta");
        // Different seeds should (almost always) produce different jitter values
        assert_ne!(a.jitter_seconds, b.jitter_seconds);
    }

    #[test]
    fn rotation_jitter_is_within_bounds() {
        for seed in &["s1", "s2", "s3", "long-seed-value", "12345"] {
            let j = deterministic_rotation_jitter_seconds(seed);
            assert!(
                (-ROTATION_JITTER_MAX_SECONDS..=ROTATION_JITTER_MAX_SECONDS).contains(&j),
                "jitter {} out of bounds for seed {}",
                j,
                seed
            );
        }
    }

    // --- Request correlation: UUID format ---

    #[test]
    fn build_deny_response_request_id_is_uuid_shaped() {
        let request_id = uuid::Uuid::new_v4().to_string();
        // UUIDs are 36 chars with hyphens
        assert_eq!(request_id.len(), 36);
        assert_eq!(request_id.chars().filter(|c| *c == '-').count(), 4);

        let response = build_deny_response(
            request_id.clone(),
            RocoServerDenyCode::InternalAuthorizationError,
            "err".to_string(),
            None,
            None,
        );
        assert_eq!(response.request_id, request_id);
    }

    // --- check_authorization_with_keys ---

    #[test]
    fn check_authorization_no_cert_returns_missing() {
        let keys_path = make_temp_keys_file("");
        let request_id = uuid::Uuid::new_v4().to_string();
        let keys = load_authorized_keys_with_warnings(&keys_path)
            .unwrap()
            .fingerprints;
        let result = check_authorization_with_keys(request_id, None, &keys).unwrap();
        assert!(result.is_some());
        let deny = result.unwrap();
        assert_eq!(deny.code, RocoServerDenyCode::ClientCertificateMissing);
        let _ = std::fs::remove_file(keys_path);
    }

    #[test]
    fn check_authorization_empty_enrollment_denies_client() {
        let keys_path = make_temp_keys_file("");
        let cert_pem = make_cert_valid_for_days(90);
        let request_id = uuid::Uuid::new_v4().to_string();
        let keys = load_authorized_keys_with_warnings(&keys_path)
            .unwrap()
            .fingerprints;
        let result = check_authorization_with_keys(request_id, Some(&cert_pem), &keys).unwrap();
        assert!(result.is_some());
        let deny = result.unwrap();
        assert_eq!(deny.code, RocoServerDenyCode::NotEnrolledClient);
        assert!(deny.enrollment_hint.is_some());
        let _ = std::fs::remove_file(keys_path);
    }

    #[test]
    fn check_authorization_not_enrolled_client_denied() {
        // Keys file has one entry that doesn't match
        let keys_path = make_temp_keys_file("differentfingerprint0000000000000000000000000\n");
        let cert_pem = make_cert_valid_for_days(90);
        let request_id = uuid::Uuid::new_v4().to_string();
        let keys = load_authorized_keys_with_warnings(&keys_path)
            .unwrap()
            .fingerprints;
        let result = check_authorization_with_keys(request_id, Some(&cert_pem), &keys).unwrap();
        assert!(result.is_some());
        let deny = result.unwrap();
        assert_eq!(deny.code, RocoServerDenyCode::NotEnrolledClient);
        let _ = std::fs::remove_file(keys_path);
    }

    #[test]
    fn check_authorization_enrolled_client_allowed() {
        let cert_pem = make_cert_valid_for_days(90);
        // Compute the actual fingerprint and add it to the keys file
        let fingerprint = fingerprint_from_cert(&cert_pem).unwrap();
        let keys_path = make_temp_keys_file(&format!("{}\n", fingerprint));

        let request_id = uuid::Uuid::new_v4().to_string();
        let keys = load_authorized_keys_with_warnings(&keys_path)
            .unwrap()
            .fingerprints;
        let result = check_authorization_with_keys(request_id, Some(&cert_pem), &keys).unwrap();
        assert!(result.is_none(), "enrolled client should be authorized");
        let _ = std::fs::remove_file(keys_path);
    }

    // --- Trust-file parsing edge cases ---

    #[test]
    fn parse_authorized_keys_ignores_empty_lines_and_comments() {
        let content = "\n# comment\nfp1\n\n# another comment\nfp2\n";
        let keys = parse_authorized_keys_with_warnings(content).fingerprints;
        assert_eq!(keys, vec!["fp1", "fp2"]);
    }

    #[test]
    fn parse_authorized_keys_strict_accepts_valid_content() {
        let content = "validtoken123\nanother_valid-token\n# comment\n";
        let result = parse_authorized_keys_strict(content).unwrap();
        assert_eq!(result.len(), 2);
    }

    #[test]
    fn parse_authorized_keys_strict_rejects_invalid_chars() {
        let content = "bad!token\n";
        let err = parse_authorized_keys_strict(content).expect_err("should reject non-base64url");
        assert!(err.contains("line 1"));
    }

    #[test]
    fn parse_authorized_keys_strict_rejects_multiple_tokens_on_one_line() {
        let content = "token1 token2\n";
        let err = parse_authorized_keys_strict(content).expect_err("should reject multi-token");
        assert!(err.contains("line 1"));
    }

    // --- Continuity proof ---

    #[test]
    fn continuity_proof_verify_rejects_tampered_proof() {
        let old_fp = "fingerprint-old";
        let new_fp = "fingerprint-new";
        let proof = build_continuity_proof(old_fp, new_fp);
        assert!(!verify_continuity_proof(old_fp, "other-new", &proof));
        assert!(!verify_continuity_proof("other-old", new_fp, &proof));
        assert!(!verify_continuity_proof(old_fp, new_fp, "tampered"));
    }
}
