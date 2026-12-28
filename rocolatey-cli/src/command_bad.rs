use rocolatey_lib::roco::local::get_local_bad_packages;
use rocolatey_lib::roco::Package;
use rocolatey_lib::server::RocoServerPackagesResponse;

use crate::output_style;
use crate::remote_output::{fetch_and_render, RemoteMethod, RemoteRequest};

pub async fn bad(matches: &clap::ArgMatches) {
    rocolatey_lib::set_verbose_mode(matches.get_flag("verbose"));
    let r = matches.get_flag("limitoutput");
    let json = matches.get_flag("json-output");

    let (use_server, _) = rocolatey_lib::server::get_server_ip();

    if use_server {
        bad_remote(r, json).await;
    } else {
        bad_local(r, json);
    }
}

async fn bad_remote(limitoutput: bool, json: bool) {
    // Always fetch structured JSON from server; use the shared local renderer for output.
    fetch_and_render::<RocoServerPackagesResponse, _>(
        RemoteRequest {
            endpoint: "/bad/json",
            body: "{}".to_string(),
            method: RemoteMethod::Get,
            json,
            fetch_error: "Error fetching bad packages from server",
            parse_error: "Error parsing bad-packages response from server",
        },
        |response| {
            render_bad_output(
                &response.data,
                limitoutput,
                output_style::mode_for_limitoutput(limitoutput),
            )
        },
    )
    .await;
}

fn bad_local(r: bool, json: bool) {
    let packages = get_local_bad_packages().unwrap();

    if json {
        output_style::print_json(&packages);
        return;
    }

    anstream::print!(
        "{}",
        render_bad_output(&packages, r, output_style::mode_for_limitoutput(r))
    );
}

fn render_bad_output(
    packages: &[Package],
    limit_output: bool,
    mode: output_style::ColorMode,
) -> String {
    output_style::render_package_rows(
        packages,
        limit_output,
        mode,
        Some(&format!("{} packages in lib-bad.", packages.len())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(id: &str, version: &str) -> Package {
        Package {
            id: id.to_string(),
            version: version.to_string(),
            pinned: false,
            dependencies: None,
        }
    }

    #[test]
    fn render_bad_output_normal_no_color() {
        let packages = vec![pkg("broken-pkg", "1.0.0"), pkg("other-bad", "0.5.0")];
        let out = render_bad_output(&packages, false, output_style::ColorMode::Never);
        assert!(out.contains("broken-pkg 1.0.0"));
        assert!(out.contains("other-bad 0.5.0"));
        assert!(out.contains("2 packages in lib-bad."));
    }

    #[test]
    fn render_bad_output_limit_no_color() {
        let packages = vec![pkg("broken-pkg", "1.0.0")];
        let out = render_bad_output(&packages, true, output_style::ColorMode::Never);
        assert!(out.contains("broken-pkg|1.0.0"));
        assert!(!out.contains("packages in lib-bad."));
    }
}
