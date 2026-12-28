use rocolatey_lib::roco::{remote::find_packages, Package};
use rocolatey_lib::server::RocoServerPackagesResponse;
use rocolatey_lib::server::RocoServerSearchRequest;

use crate::output_style;
use crate::remote_output::{fetch_and_render, RemoteMethod, RemoteRequest};

pub async fn search(matches: &clap::ArgMatches) {
    rocolatey_lib::set_verbose_mode(matches.get_flag("verbose"));
    let r = matches.get_flag("limitoutput");
    let json = matches.get_flag("json-output");
    let pkg = matches.get_one::<String>("pkg").unwrap();

    let (use_server, _) = rocolatey_lib::server::get_server_ip();

    if use_server {
        search_remote(r, json, pkg).await;
        return;
    }

    // convert the pkg String reference into a Vec<&str> as expected by find_packages
    let pkg_vec = vec![pkg.as_str()];
    let pkgs = find_packages(&pkg_vec, r, false).await;

    let pkgs = match pkgs {
        Ok(map) => map,
        Err(e) => {
            anstream::eprintln!("Error fetching packages: {}", e);
            return;
        }
    };

    if json {
        output_style::print_json(&pkgs);
        return;
    }

    if pkgs.is_empty() {
        anstream::println!("No packages found matching '{}'.", pkg);
        return;
    }

    let mut sorted: Vec<_> = pkgs.values().collect();
    sorted.sort_by_key(|a| a.id.to_lowercase());

    anstream::print!(
        "{}",
        render_search_output(&sorted, r, output_style::mode_for_limitoutput(r))
    );
}

async fn search_remote(r: bool, json: bool, pkg: &str) {
    let request_body = serde_json::to_string(&RocoServerSearchRequest {
        terms: vec![pkg.to_string()],
        prerelease: false,
    })
    .expect("serialize search request");

    fetch_and_render::<RocoServerPackagesResponse, _>(
        RemoteRequest {
            endpoint: "/search/json",
            body: request_body,
            method: RemoteMethod::Post,
            json,
            fetch_error: "Error fetching search results from server",
            parse_error: "Error parsing search response from server",
        },
        |response| {
            if response.data.is_empty() {
                anstream::println!("No packages found matching '{}'.", pkg);
                return String::new();
            }
            let sorted: Vec<_> = response.data.iter().collect();
            render_search_output(&sorted, r, output_style::mode_for_limitoutput(r))
        },
    )
    .await;
}

fn render_search_output(sorted: &[&Package], r: bool, mode: output_style::ColorMode) -> String {
    let mut res = String::new();
    for p in sorted {
        let version_token = output_style::version_token(&p.version, mode);
        let row = format!("{} [{}]", p.id, version_token);
        res.push_str(&output_style::package(&row, mode));
        res.push('\n');
    }
    if !r {
        res.push_str(&output_style::info(
            &format!("{} packages found.", sorted.len()),
            mode,
        ));
        res.push('\n');
    }
    res
}
