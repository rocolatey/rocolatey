extern crate clap;
use clap::{Arg, ArgAction, Command};

pub fn build_cli() -> Command {
    let common_arg_limitoutput = Arg::new("limitoutput")
        .short('r')
        .long("limitoutput")
        .action(ArgAction::SetTrue)
        .help("limit output to essential information (automation-safe, no ANSI colors)");
    let common_arg_json_output: Arg = Arg::new("json-output")
        .long("json")
        .action(ArgAction::SetTrue)
        .help("output results in JSON format");
    let common_arg_verbose = Arg::new("verbose")
        .short('v')
        .long("verbose")
        .action(ArgAction::SetTrue)
        .help("be verbose");
    let common_arg_prerelease = Arg::new("prerelease")
        .short('p')
        .long("pre")
        .action(ArgAction::SetTrue)
        .help("include prerelease versions");
    let common_arg_enable_cert_validation: Arg = Arg::new("ssl-validation-enabled")
        .long("sslcheck")
        .action(ArgAction::SetTrue)
        .help("require https/ssl-validation");

    let color_arg = Arg::new("color")
        .long("color")
        .value_name("WHEN")
        .global(true)
        .default_value("auto")
        .value_parser(["auto", "always", "never"])
        .help("Control color output: auto (default), always, or never. -r always stays uncolored");

    Command::new("Rocolatey")
    .version("0.9.5")
    .author("Manfred Wallner <schusterfredl@mwallner.net>")
    .about(r"

  _____   ____   _____ ____  _            _______ ________     __
 |  __ \ / __ \ / ____/ __ \| |        /\|__   __|  ____\ \   / /
 | |__) | |  | | |   | |  | | |       /  \  | |  | |__   \ \_/ / 
 |  _  /| |  | | |   | |  | | |      / /\ \ | |  |  __|   \   /  
 | | \ \| |__| | |___| |__| | |____ / ____ \| |  | |____   | |   
 |_|  \_\\____/ \_____\____/|______/_/    \_\_|  |______|  |_|   
                                                                 
                                                                 
a Chocolatey package manager interface.")
    .arg(color_arg)
    .subcommand(
      Command::new("list")
        .about("list local installed packages")
        .arg(Arg::new("filter").default_value("all"))
        .arg(&common_arg_limitoutput)
        .arg(&common_arg_json_output)
        .arg(&common_arg_verbose)
        .arg(Arg::new("deptree").long("dependency-tree").action(ArgAction::SetTrue).help("list dependencies")),
    )
    .subcommand(
      Command::new("bad")
        .about("list packages in lib-bad/")
        .arg(&common_arg_limitoutput)
        .arg(&common_arg_json_output)
        .arg(&common_arg_verbose),
    )
    .subcommand(
      Command::new("outdated")
        .about("Returns a list of outdated packages.")
        .arg(
          Arg::new("pkg")
          .default_value("all")
        )
        .arg(
          Arg::new("choco-compat")
          .long("choco-mode")
          .action(ArgAction::SetTrue)
          .help("enables 'ignore-pinned' and 'ignore-unfound' \n(otherwise they are true by default, even if not set)")
        )
        .arg(
          Arg::new("ignore-pinned")
            .long("ignore-pinned")
            .action(ArgAction::SetTrue)
            .help("ignore any pinned packages \n(default, unless 'choco-mode' is set)"),
        )
        .arg(
          Arg::new("ignore-unfound")
            .long("ignore-unfound")
            .action(ArgAction::SetTrue)
            .help("ignore any unfound packages \n(default, unless 'choco-mode' is set)"),
        )
        .arg(
          Arg::new("listoutput")
            .short('l')
            .action(ArgAction::SetTrue)
            .help("output a whitespace-separated list of results"),
        )
        .arg(&common_arg_prerelease)
        .arg(&common_arg_limitoutput)
        .arg(&common_arg_json_output)
        .arg(&common_arg_verbose)
        .arg(&common_arg_enable_cert_validation),
    )
    .subcommand(
      Command::new("source")
        .about("list choco sources")
        .arg(&common_arg_limitoutput)
        .arg(&common_arg_json_output)
        .arg(&common_arg_verbose),
    )
    .subcommand(
      Command::new("search")
        .about("search for packages")
        .arg(
          Arg::new("pkg")
          .required(true)
        )
        .arg(&common_arg_limitoutput)
        .arg(&common_arg_json_output)
        .arg(&common_arg_verbose),
    )
    .subcommand(
      Command::new("license").about("display license information").arg(
        Arg::new("full")
          .short('f')
          .long("full")
          .action(ArgAction::SetTrue)
          .help("display full license information"),
      )
        .arg(&common_arg_json_output)
    )
    .subcommand(
      Command::new("upgrade").about("upgrade outdated choco packages (using choco.exe)")
        .arg(
          Arg::new("pkg")
          .default_value("all")
        )
        .arg(&common_arg_prerelease)
        .arg(&common_arg_limitoutput)
        .arg(&common_arg_verbose)
        .arg(&common_arg_enable_cert_validation),
    )
    .subcommand(
        Command::new("install").about("install choco packages (using choco.exe)")
        .arg(
            Arg::new("pkg")
            .required(true)
        )
        .arg(&common_arg_prerelease)
        .arg(&common_arg_limitoutput)
        .arg(&common_arg_verbose)
        .arg(&common_arg_enable_cert_validation),
    )
    .subcommand(
        Command::new("uninstall").about("uninstall choco packages (using choco.exe)")
        .arg(
            Arg::new("pkg")
            .required(true)
        )
        .arg(&common_arg_limitoutput)
        .arg(&common_arg_verbose)
    )
    .subcommand(
        Command::new("pin")
        .about("manage package pins")
        .subcommand(
            Command::new("list")
                .about("list pinned packages")
                .arg(&common_arg_limitoutput)
                .arg(&common_arg_json_output)
        )
        .subcommand(
            Command::new("add")
                .about("pin a package to prevent upgrades")
                .arg(Arg::new("pkg").required(true))
                .arg(Arg::new("version").long("version").help("specific version to pin"))
        )
        .subcommand(
            Command::new("remove")
                .about("remove a package pin")
                .arg(Arg::new("pkg").required(true))
                .arg(Arg::new("version").long("version").help("specific version to unpin"))
        )
    )
    .subcommand(
        Command::new("server").about("manage roco server configuration and TLS setup")
        .arg(
            Arg::new("setup-tls-help")
            .long("setup-tls-help")
            .action(ArgAction::SetTrue)
            .help("display TLS setup status and enrollment guidance")
        )
        .arg(
            Arg::new("gen-cert")
            .long("gen-cert")
            .action(ArgAction::SetTrue)
            .help("generate TLS certificates for client and server")
        )
        .arg(
            Arg::new("force")
            .long("force")
            .action(ArgAction::SetTrue)
            .help("regenerate certificates even if they exist (creates timestamped backups)")
        )
        .arg(
          Arg::new("bootstrap-local-trust")
          .long("bootstrap-local-trust")
          .action(ArgAction::SetTrue)
          .help("bootstrap local key exchange and enroll current account client fingerprint on this host")
        )
        .arg(
          Arg::new("bootstrap-server-setup")
          .long("bootstrap-server-setup")
          .action(ArgAction::SetTrue)
          .help("install/register rocolatey-server as a Windows service (run from admin shell)")
        )
        .arg(&common_arg_verbose)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_cli() {
        build_cli().debug_assert();
    }

    #[test]
    fn test_list_command() {
        let matches = build_cli()
            .try_get_matches_from(vec![
                "rocolatey",
                "list",
                "--dependency-tree",
                "--limitoutput",
                "--verbose",
            ])
            .unwrap();

        assert!(matches.subcommand_matches("list").is_some());
        let sub_matches = matches.subcommand_matches("list").unwrap();
        assert!(sub_matches.contains_id("deptree"));
        assert!(sub_matches.contains_id("limitoutput"));
        assert!(sub_matches.contains_id("verbose"));
    }

    #[test]
    fn test_source_command() {
        let matches = build_cli()
            .try_get_matches_from(vec!["rocolatey", "source", "--limitoutput", "--verbose"])
            .unwrap();

        assert!(matches.subcommand_matches("source").is_some());
        let sub_matches = matches.subcommand_matches("source").unwrap();
        assert!(sub_matches.contains_id("limitoutput"));
        assert!(sub_matches.contains_id("verbose"));
    }

    #[test]
    fn test_license_command() {
        let matches = build_cli()
            .try_get_matches_from(vec!["rocolatey", "license", "--full"])
            .unwrap();

        assert!(matches.subcommand_matches("license").is_some());
        let sub_matches = matches.subcommand_matches("license").unwrap();
        assert!(sub_matches.contains_id("full"));
    }

    #[test]
    fn test_upgrade_command() {
        let matches = build_cli()
            .try_get_matches_from(vec![
                "rocolatey",
                "upgrade",
                "--pre",
                "--limitoutput",
                "--verbose",
                "--sslcheck",
            ])
            .unwrap();

        assert!(matches.subcommand_matches("upgrade").is_some());
        let sub_matches = matches.subcommand_matches("upgrade").unwrap();
        assert_eq!(
            sub_matches
                .get_one::<String>("pkg")
                .map(|s| s.as_str())
                .unwrap(),
            "all"
        );
        assert!(sub_matches.contains_id("prerelease"));
        assert!(sub_matches.contains_id("limitoutput"));
        assert!(sub_matches.contains_id("verbose"));
        assert!(sub_matches.contains_id("ssl-validation-enabled"));
    }

    #[test]
    fn test_json_and_limitoutput_flags_on_formatted_commands() {
        for args in [
            vec!["rocolatey", "list", "--json", "-r"],
            vec!["rocolatey", "bad", "--json", "-r"],
            vec!["rocolatey", "source", "--json", "-r"],
            vec!["rocolatey", "outdated", "--json", "-r"],
            vec!["rocolatey", "search", "firefox", "--json", "-r"],
            vec!["rocolatey", "pin", "list", "--json", "-r"],
        ] {
            let matches = build_cli()
                .try_get_matches_from(args.clone())
                .unwrap_or_else(|e| panic!("failed to parse {:?}: {}", args, e));
            let subcommand = matches.subcommand_name().unwrap();
            let sub_matches = matches.subcommand_matches(subcommand).unwrap();
            if subcommand == "pin" {
                let pin_matches = sub_matches.subcommand_matches("list").unwrap();
                assert!(pin_matches.get_flag("json-output"));
                assert!(pin_matches.get_flag("limitoutput"));
            } else {
                assert!(sub_matches.get_flag("json-output"), "{:?}", args);
                assert!(sub_matches.get_flag("limitoutput"), "{:?}", args);
            }
        }
    }

    #[test]
    fn test_license_json_flag() {
        let matches = build_cli()
            .try_get_matches_from(vec!["rocolatey", "license", "--json"])
            .unwrap();
        assert!(matches
            .subcommand_matches("license")
            .unwrap()
            .get_flag("json-output"));
        assert!(build_cli()
            .try_get_matches_from(vec!["rocolatey", "license", "-r"])
            .is_err());
    }

    #[test]
    fn test_limitoutput_flag_on_choco_commands() {
        for args in [
            vec!["rocolatey", "install", "firefox", "-r"],
            vec!["rocolatey", "uninstall", "firefox", "-r"],
            vec!["rocolatey", "upgrade", "-r"],
        ] {
            let matches = build_cli()
                .try_get_matches_from(args.clone())
                .unwrap_or_else(|e| panic!("failed to parse {:?}: {}", args, e));
            let subcommand = matches.subcommand_name().unwrap();
            assert!(matches
                .subcommand_matches(subcommand)
                .unwrap()
                .get_flag("limitoutput"));
            assert!(build_cli()
                .try_get_matches_from(vec![args[0], args[1], args[2], "--json"])
                .is_err());
        }
    }

    #[test]
    fn test_json_flag_rejected_on_pin_mutations() {
        assert!(build_cli()
            .try_get_matches_from(vec!["rocolatey", "pin", "add", "firefox", "--json"])
            .is_err());
        assert!(build_cli()
            .try_get_matches_from(vec!["rocolatey", "pin", "remove", "firefox", "-r"])
            .is_err());
    }
}
