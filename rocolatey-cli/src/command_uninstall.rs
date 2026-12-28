use crate::choco_command::run_choco_and_exit;

pub async fn uninstall(matches: &clap::ArgMatches) {
    rocolatey_lib::set_verbose_mode(matches.get_flag("verbose"));
    let r = matches.get_flag("limitoutput");
    let pkg = matches.get_one::<String>("pkg").unwrap();

    run_choco_and_exit(
        "uninstall",
        &[pkg.as_str()],
        false,
        r,
        |names| format!("Successfully uninstalled package: {}", names),
        |names, code| {
            format!(
                "Failed to uninstall package: {} (exit code={})",
                names, code
            )
        },
    )
    .await;
}
