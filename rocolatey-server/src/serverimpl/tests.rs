use super::*;
use warp::test::request;
#[tokio::test]
async fn test_legacy_text_outdated_endpoint_is_removed() {
    let warp_filter = create_warp_filter();
    let response = request()
        .method("GET")
        .path("/rocolatey/outdated")
        .reply(&warp_filter)
        .await;
    assert_eq!(response.status(), 404);
}
#[tokio::test]
async fn test_unmatched_endpoint() {
    let warp_filter = create_warp_filter();
    let response = request()
        .method("GET")
        .path("/rocolatey/unknown")
        .reply(&warp_filter)
        .await;
    assert_eq!(response.status(), 404);
}
#[tokio::test]
async fn test_trust_state_endpoint_json_shape() {
    let warp_filter = create_warp_filter();
    let response = request()
        .method("GET")
        .path("/rocolatey/trust/state/json")
        .reply(&warp_filter)
        .await;
    assert_eq!(response.status(), 200);
    let value: serde_json::Value =
        serde_json::from_slice(response.body()).expect("trust state should be valid json");
    assert_eq!(value["schema_version"], ROCO_SERVER_SCHEMA_VERSION);
    assert!(value.get("request_id").is_some());
    assert!(value.get("trust_mode").is_some());
    assert!(value.get("server_key_present").is_some());
    assert!(value.get("server_cert_present").is_some());
    assert!(value.get("authorized_key_count").is_some());
}
#[tokio::test]
async fn test_choco_forbidden_uses_deny_contract() {
    let warp_filter = create_warp_filter();
    let payload = serde_json::json!({
        "command": "invalid-command",
        "args": ["git"]
    });
    let response = request()
        .method("POST")
        .path("/rocolatey/choco")
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&payload).expect("serialize payload"))
        .reply(&warp_filter)
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let deny: RocoServerDenyResponse =
        serde_json::from_slice(response.body()).expect("deny contract payload");
    assert_eq!(deny.schema_version, ROCO_SERVER_SCHEMA_VERSION);
    assert_eq!(deny.code, RocoServerDenyCode::ForbiddenOperation);
    assert!(!deny.request_id.is_empty());
}
#[tokio::test]
async fn test_choco_status_bad_id_uses_deny_contract() {
    let warp_filter = create_warp_filter();
    let response = request()
        .method("GET")
        .path("/rocolatey/choco/status/not-a-uuid")
        .reply(&warp_filter)
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let deny: RocoServerDenyResponse =
        serde_json::from_slice(response.body()).expect("deny contract payload");
    assert_eq!(deny.schema_version, ROCO_SERVER_SCHEMA_VERSION);
    assert_eq!(deny.code, RocoServerDenyCode::InvalidRequest);
    assert!(!deny.request_id.is_empty());
}
#[tokio::test]
async fn test_choco_status_not_found_uses_not_found_deny_code() {
    let warp_filter = create_warp_filter();
    let response = request()
        .method("GET")
        .path("/rocolatey/choco/status/00000000-0000-0000-0000-000000000000")
        .reply(&warp_filter)
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let deny: RocoServerDenyResponse =
        serde_json::from_slice(response.body()).expect("deny contract payload");
    assert_eq!(deny.schema_version, ROCO_SERVER_SCHEMA_VERSION);
    assert_eq!(deny.code, RocoServerDenyCode::ResourceNotFound);
    assert!(!deny.request_id.is_empty());
}
