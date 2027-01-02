use crate::choco_command::run_choco_and_exit;

pub async fn install(matches: &clap::ArgMatches) {
    rocolatey_lib::set_verbose_mode(matches.get_flag("verbose"));
    rocolatey_lib::set_ssl_enabled(matches.get_flag("ssl-validation-enabled"));
    let r = matches.get_flag("limitoutput");
    let pre = matches.get_flag("prerelease");
    let pkg = matches.get_one::<String>("pkg").unwrap();

    run_choco_and_exit(
        "install",
        &[pkg.as_str()],
        pre,
        r,
        |names| format!("Successfully installed: {}", names),
        |names, code| format!("Failed to install package: {} (exit code={})", names, code),
    )
    .await;
}
