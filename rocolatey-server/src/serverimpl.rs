// Copyright (c) 2026 Manfred Wallner
// SPDX-License-Identifier: BUSL-1.1

use chrono::Local;
use uuid::Uuid;
use warp::http::StatusCode;
use warp::Filter;

use crate::jobs::{enqueue_choco_command, job_store_filter, new_job_store, JobStore};
use crate::server_auth::{
    build_trust_state_response, check_protected_route_auth, deny_as_rejection_with_status,
    handle_phase_auth_rejection, json_ok, json_result, protected_auth,
};
use rocolatey_lib::roco::{
    get_choco_sources,
    local::{get_dependency_tree_nodes, get_local_bad_packages, get_local_packages},
    remote::{find_packages, get_outdated_packages, get_outdated_packages_text},
};
use rocolatey_lib::server::RocoServerChocoCommandRequest;
use rocolatey_lib::server::RocoServerDenyCode;
#[cfg(test)]
use rocolatey_lib::server::RocoServerDenyResponse;
use rocolatey_lib::server::RocoServerDependencyTreeResponse;
use rocolatey_lib::server::RocoServerFeedsResponse;
use rocolatey_lib::server::RocoServerListRequest;
use rocolatey_lib::server::RocoServerOutdatedRequest;
use rocolatey_lib::server::RocoServerOutdatedResponse;
use rocolatey_lib::server::RocoServerPackagesResponse;
use rocolatey_lib::server::RocoServerSearchRequest;
use rocolatey_lib::server::ROCO_SERVER_SCHEMA_VERSION;

mod renewal;
pub(crate) use renewal::create_renewal_filter;

#[cfg(test)]
mod phase7_tests;
#[cfg(test)]
mod tests;

pub(crate) fn create_warp_filter(
) -> impl Filter<Extract = impl warp::Reply, Error = warp::Rejection> + Clone {
    let api_base = warp::path("rocolatey");
    // job store for background choco commands
    let store = new_job_store();
    let store_filter = job_store_filter(store.clone());

    let local_json = api_base
        .and(warp::path!("local" / "json"))
        .and(warp::path::end())
        .and(warp::get())
        .and(protected_auth())
        .and_then(
            |client_fingerprint_hint: Option<String>, request_id: String| async move {
                check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                json_result(
                    &request_id,
                    get_local_packages("all").map(|(data, total_count)| {
                        RocoServerPackagesResponse {
                            schema_version: ROCO_SERVER_SCHEMA_VERSION,
                            total_count: Some(total_count),
                            data,
                        }
                    }),
                )
            },
        );

    let local_json_post = api_base
        .and(warp::path!("local" / "json"))
        .and(warp::path::end())
        .and(warp::post())
        .and(warp::body::json())
        .and(protected_auth())
        .and_then(
            |req: RocoServerListRequest,
             client_fingerprint_hint: Option<String>,
             request_id: String| async move {
                check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                json_result(
                    &request_id,
                    get_local_packages(&req.filter).map(|(data, total_count)| {
                        RocoServerPackagesResponse {
                            schema_version: ROCO_SERVER_SCHEMA_VERSION,
                            total_count: Some(total_count),
                            data,
                        }
                    }),
                )
            },
        );

    let bad_json = api_base
        .and(warp::path!("bad" / "json"))
        .and(warp::path::end())
        .and(warp::get())
        .and(protected_auth())
        .and_then(
            |client_fingerprint_hint: Option<String>, request_id: String| async move {
                check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                json_result(
                    &request_id,
                    get_local_bad_packages().map(|data| RocoServerPackagesResponse {
                        schema_version: ROCO_SERVER_SCHEMA_VERSION,
                        total_count: Some(data.len()),
                        data,
                    }),
                )
            },
        );

    let source_json = api_base
        .and(warp::path!("source" / "json"))
        .and(warp::path::end())
        .and(warp::get())
        .and(protected_auth())
        .and_then(
            |client_fingerprint_hint: Option<String>, request_id: String| async move {
                check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                json_result(
                    &request_id,
                    get_choco_sources().map(|data| RocoServerFeedsResponse {
                        schema_version: ROCO_SERVER_SCHEMA_VERSION,
                        data,
                    }),
                )
            },
        );

    let trust_state_json = api_base
        .and(warp::path!("trust" / "state" / "json"))
        .and(warp::path::end())
        .and(warp::get())
        .and(protected_auth())
        .and_then(
            |client_fingerprint_hint: Option<String>, request_id: String| async move {
                check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                Ok::<_, warp::Rejection>(warp::reply::json(&build_trust_state_response(request_id)))
            },
        );

    let outdated = api_base
        .and(warp::path("outdated"))
        .and(warp::path::end())
        .and(protected_auth())
        .and_then(
            |client_fingerprint_hint: Option<String>, request_id: String| {
                req_outdated(false, false, client_fingerprint_hint, request_id)
            },
        );

    let outdated_r = api_base
        .and(warp::path!("outdated" / "r"))
        .and(warp::path::end())
        .and(protected_auth())
        .and_then(
            |client_fingerprint_hint: Option<String>, request_id: String| {
                req_outdated(true, false, client_fingerprint_hint, request_id)
            },
        );

    let outdated_l = api_base
        .and(warp::path!("outdated" / "l"))
        .and(warp::path::end())
        .and(protected_auth())
        .and_then(
            |client_fingerprint_hint: Option<String>, request_id: String| {
                req_outdated(false, true, client_fingerprint_hint, request_id)
            },
        );

    let outdated_json = api_base
        .and(warp::path!("outdated" / "json"))
        .and(warp::path::end())
        .and(warp::get())
        .and(protected_auth())
        .and_then(
            |client_fingerprint_hint: Option<String>, request_id: String| async move {
                check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                let (_, data) = get_outdated_packages("all", false, false, true, true).await;
                Ok::<_, warp::Rejection>(warp::reply::json(&RocoServerOutdatedResponse {
                    schema_version: ROCO_SERVER_SCHEMA_VERSION,
                    data,
                }))
            },
        )
        .or(api_base
            .and(warp::path!("outdated" / "json"))
            .and(warp::path::end())
            .and(warp::post())
            .and(warp::body::json())
            .and(protected_auth())
            .and_then(
                |req: RocoServerOutdatedRequest,
                 client_fingerprint_hint: Option<String>,
                 request_id: String| async move {
                    check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                    let (_, data) = get_outdated_packages(
                        &req.pkg,
                        false,
                        req.pre,
                        req.ignore_pinned,
                        req.ignore_unfound,
                    )
                    .await;
                    Ok::<_, warp::Rejection>(warp::reply::json(&RocoServerOutdatedResponse {
                        schema_version: ROCO_SERVER_SCHEMA_VERSION,
                        data,
                    }))
                },
            ));

    let local_deptree_json = api_base
        .and(warp::path!("local" / "deptree" / "json"))
        .and(warp::post())
        .and(warp::body::json())
        .and(protected_auth())
        .and_then(
            |req: RocoServerListRequest,
             client_fingerprint_hint: Option<String>,
             request_id: String| async move {
                check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                Ok::<_, warp::Rejection>(warp::reply::json(&RocoServerDependencyTreeResponse {
                    schema_version: ROCO_SERVER_SCHEMA_VERSION,
                    data: get_dependency_tree_nodes(&req.filter),
                }))
            },
        );

    let search_json = api_base
        .and(warp::path!("search" / "json"))
        .and(warp::post())
        .and(warp::body::json())
        .and(protected_auth())
        .and_then(
            |req: RocoServerSearchRequest,
             client_fingerprint_hint: Option<String>,
             request_id: String| async move {
                check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                let terms: Vec<&str> = req.terms.iter().map(|s| s.as_str()).collect();
                let result = find_packages(&terms, false, req.prerelease)
                    .await
                    .map(|map| {
                        let mut pkgs: Vec<_> = map.into_values().collect();
                        pkgs.sort_by_key(|a| a.id.to_lowercase());
                        RocoServerPackagesResponse {
                            schema_version: ROCO_SERVER_SCHEMA_VERSION,
                            total_count: Some(pkgs.len()),
                            data: pkgs,
                        }
                    });
                json_result(&request_id, result)
            },
        );

    let runchoco = api_base
        .and(warp::path!("choco"))
        .and(warp::post())
        .and(warp::body::json())
        .and(protected_auth())
        .and(store_filter.clone())
        .and_then(
            |cmd: RocoServerChocoCommandRequest,
             client_fingerprint_hint: Option<String>,
             request_id: String,
             store: JobStore| async move {
                check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                let id = enqueue_choco_command(cmd, &store, &request_id).await?;
                let body = serde_json::json!({ "id": id.to_string(), "status": "accepted" });
                json_ok(body, StatusCode::ACCEPTED)
            },
        );

    let status_get = api_base
        .and(warp::path!("choco" / "status" / String))
        .and(warp::get())
        .and(protected_auth())
        .and(store_filter)
        .and_then(
            |id_str: String,
             client_fingerprint_hint: Option<String>,
             request_id: String,
             store: JobStore| async move {
                check_protected_route_auth(&request_id, client_fingerprint_hint)?;
                match Uuid::parse_str(&id_str) {
                    Ok(id) => {
                        let map = store.read().await;
                        match map.get(&id) {
                            Some(job) => Ok::<_, warp::Rejection>(warp::reply::with_status(
                                warp::reply::json(&job),
                                warp::http::StatusCode::OK,
                            )),
                            None => Err(deny_as_rejection_with_status(
                                &request_id,
                                RocoServerDenyCode::ResourceNotFound,
                                "Not found".to_string(),
                                None,
                                StatusCode::NOT_FOUND,
                            )),
                        }
                    }
                    Err(_) => Err(deny_as_rejection_with_status(
                        &request_id,
                        RocoServerDenyCode::InvalidRequest,
                        "Bad id".to_string(),
                        None,
                        StatusCode::BAD_REQUEST,
                    )),
                }
            },
        );

    let routes = local_json
        .or(local_json_post)
        .or(local_deptree_json)
        .or(bad_json)
        .or(source_json)
        .or(trust_state_json)
        .or(outdated)
        .or(outdated_r)
        .or(outdated_l)
        .or(outdated_json)
        .or(search_json)
        .or(runchoco)
        .or(status_get)
        .recover(handle_phase_auth_rejection);

    routes
        .with(warp::log::custom(|info| {
            println!(
                "{} - Received request: {} {} from {}",
                Local::now().format("%Y-%m-%d %H:%M:%S"),
                info.method(),
                info.path(),
                info.remote_addr()
                    .map(|addr| addr.to_string())
                    .unwrap_or_else(|| "unknown".to_string())
            );
        }))
        .with(warp::log("rocolatey_server"))
}

async fn req_outdated(
    limit_output: bool,
    list_output: bool,
    client_fingerprint_hint: Option<String>,
    request_id: String,
) -> Result<impl warp::Reply, warp::Rejection> {
    check_protected_route_auth(&request_id, client_fingerprint_hint)?;
    let result =
        get_outdated_packages_text("all", limit_output, list_output, false, true, true).await;
    Ok(result)
}
