use rocolatey_lib::roco::roco_server::{
    print_deny_if_present, run_on_server_simple_get, run_on_server_simple_post,
};
use rocolatey_lib::server::{
    RocoServerDependencyTreeResponse, RocoServerFeedsResponse, RocoServerOutdatedResponse,
    RocoServerPackagesResponse,
};
use serde::de::DeserializeOwned;

use crate::server_contract::validate_schema_version;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteMethod {
    Get,
    Post,
}

pub trait SchemaVersioned {
    fn schema_version(&self) -> u32;
}

macro_rules! impl_schema_versioned {
    ($($ty:ty),+ $(,)?) => {
        $(impl SchemaVersioned for $ty {
            fn schema_version(&self) -> u32 {
                self.schema_version
            }
        })+
    };
}

impl_schema_versioned!(
    RocoServerPackagesResponse,
    RocoServerFeedsResponse,
    RocoServerOutdatedResponse,
    RocoServerDependencyTreeResponse,
);

pub struct RemoteRequest {
    pub endpoint: &'static str,
    pub body: String,
    pub method: RemoteMethod,
    pub json: bool,
    pub fetch_error: &'static str,
    pub parse_error: &'static str,
}

async fn fetch_response(req: &RemoteRequest) -> Option<String> {
    let response = match req.method {
        RemoteMethod::Get => run_on_server_simple_get(req.endpoint, &req.body).await,
        RemoteMethod::Post => run_on_server_simple_post(req.endpoint, &req.body).await,
    };

    let Some(body) = response else {
        anstream::eprintln!("{}", req.fetch_error);
        return None;
    };

    if print_deny_if_present(req.endpoint, &body) {
        return None;
    }
    if req.json {
        anstream::println!("{}", body);
        return None;
    }
    Some(body)
}

fn parse_response<T: DeserializeOwned + SchemaVersioned>(
    req: &RemoteRequest,
    body: &str,
) -> Option<T> {
    match serde_json::from_str::<T>(body) {
        Ok(response) => {
            if let Err(err) = validate_schema_version(response.schema_version(), req.endpoint) {
                anstream::eprintln!("{}", err);
                return None;
            }
            Some(response)
        }
        Err(e) => {
            anstream::eprintln!("{}: {}", req.parse_error, e);
            None
        }
    }
}

/// Fetch a typed server response, handling deny responses, `--json` and schema checks.
pub async fn fetch_remote<T: DeserializeOwned + SchemaVersioned>(req: RemoteRequest) -> Option<T> {
    let body = fetch_response(&req).await?;
    parse_response(&req, &body)
}

/// Fetch a server JSON response and render the typed payload with the caller's renderer.
pub async fn fetch_and_render<T, R>(req: RemoteRequest, render: R)
where
    T: DeserializeOwned + SchemaVersioned,
    R: FnOnce(T) -> String,
{
    if let Some(response) = fetch_remote::<T>(req).await {
        anstream::print!("{}", render(response));
    }
}
