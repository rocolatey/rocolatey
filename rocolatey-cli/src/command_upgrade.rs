use rocolatey_lib::roco::remote::get_outdated_packages;
use rocolatey_lib::server::{RocoServerOutdatedRequest, RocoServerOutdatedResponse};

use crate::choco_command::run_choco_and_exit;
use crate::remote_output::{fetch_remote, RemoteMethod, RemoteRequest};

pub async fn upgrade(matches: &clap::ArgMatches) {
    rocolatey_lib::set_verbose_mode(matches.get_flag("verbose"));
    rocolatey_lib::set_ssl_enabled(matches.get_flag("ssl-validation-enabled"));
    let r = matches.get_flag("limitoutput");
    let pre = matches.get_flag("prerelease");
    let pkg = matches.get_one::<String>("pkg").unwrap();

    let (use_server, _) = rocolatey_lib::server::get_server_ip();
    let outdated_packages = if use_server {
        let request_body = serde_json::to_string(&RocoServerOutdatedRequest {
            pkg: pkg.to_owned(),
            pre,
            ignore_pinned: true,
            ignore_unfound: true,
        })
        .expect("serialize outdated request");

        let Some(response) = fetch_remote::<RocoServerOutdatedResponse>(RemoteRequest {
            endpoint: "/outdated/json",
            body: request_body,
            method: RemoteMethod::Post,
            json: false,
            fetch_error: "Error fetching outdated packages from server",
            parse_error: "Error parsing outdated response from server",
        })
        .await
        else {
            return;
        };
        response.data
    } else {
        get_outdated_packages(pkg, r, pre, true, true).await.1
    };

    let mut package_names: Vec<&str> = outdated_packages
        .iter()
        .map(|pkg| pkg.id.as_str())
        .collect();

    if pkg == "all" && package_names.is_empty() {
        anstream::println!("No outdated packages found.");
        return;
    }

    if pkg != "all" {
        package_names = vec![pkg.as_str()];
    }

    run_choco_and_exit(
        "upgrade",
        &package_names,
        pre,
        r,
        |names| format!("Successfully upgraded packages: {}", names),
        |names, code| format!("Failed to upgrade packages: {} (exit code={})", names, code),
    )
    .await;
}
