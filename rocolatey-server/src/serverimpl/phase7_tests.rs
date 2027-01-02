/// Phase 7: Integration tests for deny contracts, request correlation, and error codes.
use super::*;
use warp::test::request;
#[tokio::test]
async fn deny_response_always_has_uuid_request_id() {
    let warp_filter = create_warp_filter();
    let payload = serde_json::json!({ "command": "invalid-command", "args": ["git"] });
    let response = request()
        .method("POST")
        .path("/rocolatey/choco")
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&payload).unwrap())
        .reply(&warp_filter)
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let deny: RocoServerDenyResponse = serde_json::from_slice(response.body()).unwrap();
    // UUID format: 36 chars with 4 hyphens
    assert_eq!(deny.request_id.len(), 36);
    assert_eq!(deny.request_id.chars().filter(|c| *c == '-').count(), 4);
}
#[tokio::test]
async fn deny_response_has_schema_version_1() {
    let warp_filter = create_warp_filter();
    let payload = serde_json::json!({ "command": "invalid-command", "args": [] });
    let response = request()
        .method("POST")
        .path("/rocolatey/choco")
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&payload).unwrap())
        .reply(&warp_filter)
        .await;
    let deny: RocoServerDenyResponse = serde_json::from_slice(response.body()).unwrap();
    assert_eq!(deny.schema_version, ROCO_SERVER_SCHEMA_VERSION);
}
#[tokio::test]
async fn forbidden_choco_command_denial_has_no_enrollment_hint() {
    let warp_filter = create_warp_filter();
    let payload = serde_json::json!({ "command": "invalid-command", "args": ["chocolatey"] });
    let response = request()
        .method("POST")
        .path("/rocolatey/choco")
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&payload).unwrap())
        .reply(&warp_filter)
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let deny: RocoServerDenyResponse = serde_json::from_slice(response.body()).unwrap();
    assert_eq!(deny.code, RocoServerDenyCode::ForbiddenOperation);
    assert!(deny.enrollment_hint.is_none());
}
#[tokio::test]
async fn deny_codes_serialize_snake_case() {
    let code = RocoServerDenyCode::NotEnrolledClient;
    let json = serde_json::to_string(&code).unwrap();
    assert_eq!(json, "\"not_enrolled_client\"");
    let code = RocoServerDenyCode::TimeSkewExceeded;
    let json = serde_json::to_string(&code).unwrap();
    assert_eq!(json, "\"time_skew_exceeded\"");
    let code = RocoServerDenyCode::ForbiddenOperation;
    let json = serde_json::to_string(&code).unwrap();
    assert_eq!(json, "\"forbidden_operation\"");
    let code = RocoServerDenyCode::InvalidRequest;
    let json = serde_json::to_string(&code).unwrap();
    assert_eq!(json, "\"invalid_request\"");
    let code = RocoServerDenyCode::ResourceNotFound;
    let json = serde_json::to_string(&code).unwrap();
    assert_eq!(json, "\"resource_not_found\"");
}
#[tokio::test]
async fn two_denials_have_distinct_request_ids() {
    let warp_filter = create_warp_filter();
    let payload = serde_json::json!({ "command": "invalid-command", "args": ["git"] });
    let r1 = request()
        .method("POST")
        .path("/rocolatey/choco")
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&payload).unwrap())
        .reply(&warp_filter)
        .await;
    let r2 = request()
        .method("POST")
        .path("/rocolatey/choco")
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&payload).unwrap())
        .reply(&warp_filter)
        .await;
    let d1: RocoServerDenyResponse = serde_json::from_slice(r1.body()).unwrap();
    let d2: RocoServerDenyResponse = serde_json::from_slice(r2.body()).unwrap();
    assert_ne!(d1.request_id, d2.request_id);
}
#[tokio::test]
async fn inbound_request_id_header_is_ignored() {
    let warp_filter = create_warp_filter();
    let payload = serde_json::json!({ "command": "invalid-command", "args": ["git"] });
    let supplied = "client-supplied-request-id";
    let response = request()
        .method("POST")
        .path("/rocolatey/choco")
        .header("content-type", "application/json")
        .header("x-request-id", supplied)
        .body(serde_json::to_vec(&payload).unwrap())
        .reply(&warp_filter)
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let deny: RocoServerDenyResponse = serde_json::from_slice(response.body()).unwrap();
    assert_ne!(deny.request_id, supplied);
    assert_eq!(deny.request_id.len(), 36);
    assert_eq!(deny.request_id.chars().filter(|c| *c == '-').count(), 4);
}
#[tokio::test]
async fn trust_state_has_all_required_fields() {
    let warp_filter = create_warp_filter();
    let response = request()
        .method("GET")
        .path("/rocolatey/trust/state/json")
        .reply(&warp_filter)
        .await;
    assert_eq!(response.status(), 200);
    let body: serde_json::Value = serde_json::from_slice(response.body()).unwrap();
    for field in &[
        "schema_version",
        "request_id",
        "trust_mode",
        "server_key_present",
        "server_cert_present",
        "authorized_key_count",
    ] {
        assert!(body.get(field).is_some(), "missing field: {}", field);
    }
}
#[tokio::test]
async fn protected_json_routes_ok_in_test_mode() {
    let warp_filter = create_warp_filter();
    let routes = vec![
        "/rocolatey/local/json",
        "/rocolatey/bad/json",
        "/rocolatey/source/json",
    ];
    for path in routes {
        let response = request().method("GET").path(path).reply(&warp_filter).await;
        assert_eq!(
            response.status(),
            200,
            "route {} should return 200 in test mode",
            path
        );
    }
}
#[tokio::test]
async fn renewal_endpoint_returns_valid_json() {
    let filter = create_renewal_filter(
        "new-cert-pem".to_string(),
        "proof-abc->def".to_string(),
        "old-fingerprint-aaa".to_string(),
        "new-fingerprint-bbb".to_string(),
        "2025-06-15T12:00:00Z".to_string(),
    );
    let resp = request()
        .method("GET")
        .path("/rocolatey/trust/renew")
        .reply(&filter)
        .await;
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = serde_json::from_slice(resp.body()).unwrap();
    assert_eq!(body["schema_version"], 1);
    assert_eq!(body["new_server_cert_pem"], "new-cert-pem");
    assert_eq!(body["continuity_proof"], "proof-abc->def");
    assert_eq!(body["previous_fingerprint"], "old-fingerprint-aaa");
    assert_eq!(body["new_fingerprint"], "new-fingerprint-bbb");
    assert_eq!(body["issued_at_utc"], "2025-06-15T12:00:00Z");
}
#[tokio::test]
async fn renewal_endpoint_returns_404_on_wrong_path() {
    let filter = create_renewal_filter(
        "cert".to_string(),
        "proof".to_string(),
        "old".to_string(),
        "new".to_string(),
        "2025-01-01T00:00:00Z".to_string(),
    );
    let resp = request()
        .method("GET")
        .path("/rocolatey/trust/wrong")
        .reply(&filter)
        .await;
    assert_eq!(resp.status(), 404);
}
#[tokio::test]
async fn renewal_endpoint_rejects_post() {
    let filter = create_renewal_filter(
        "cert".to_string(),
        "proof".to_string(),
        "old".to_string(),
        "new".to_string(),
        "2025-01-01T00:00:00Z".to_string(),
    );
    let resp = request()
        .method("POST")
        .path("/rocolatey/trust/renew")
        .reply(&filter)
        .await;
    assert_eq!(resp.status(), 404);
}
#[tokio::test]
async fn renewal_endpoint_deserializes_to_trust_renew_response() {
    let filter = create_renewal_filter(
        "new-cert-pem-data".to_string(),
        "continuity-proof-data".to_string(),
        "prev-fp-data".to_string(),
        "new-fp-data".to_string(),
        "2025-06-15T12:00:00Z".to_string(),
    );
    let resp = request()
        .method("GET")
        .path("/rocolatey/trust/renew")
        .reply(&filter)
        .await;
    assert_eq!(resp.status(), 200);
    let parsed: rocolatey_lib::server::RocoServerTrustRenewResponse =
        serde_json::from_slice(resp.body())
            .expect("must deserialize to RocoServerTrustRenewResponse");
    assert_eq!(
        parsed.schema_version,
        rocolatey_lib::server::ROCO_SERVER_SCHEMA_VERSION
    );
    assert_eq!(parsed.new_server_cert_pem, "new-cert-pem-data");
    assert_eq!(parsed.continuity_proof, "continuity-proof-data");
    assert_eq!(parsed.previous_fingerprint, "prev-fp-data");
    assert_eq!(parsed.new_fingerprint, "new-fp-data");
}
