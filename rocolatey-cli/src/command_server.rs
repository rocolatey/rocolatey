use crate::server_bootstrap::{bootstrap_local_trust, print_bootstrap_outcome};
use crate::server_tls::{gen_cert, setup_tls_help};
use crate::windows_service_setup::bootstrap_server_setup;

pub async fn server(matches: &clap::ArgMatches) {
    rocolatey_lib::set_verbose_mode(matches.get_flag("verbose"));

    if matches.get_flag("setup-tls-help") {
        setup_tls_help();
        return;
    }

    if matches.get_flag("gen-cert") {
        let force = matches.get_flag("force");
        gen_cert(force);
        return;
    }

    if matches.get_flag("bootstrap-local-trust") {
        match bootstrap_local_trust() {
            Ok(outcome) => print_bootstrap_outcome(&outcome),
            Err(e) => {
                anstream::eprintln!("[ERROR] Failed to bootstrap local trust: {}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    if matches.get_flag("bootstrap-server-setup") {
        if let Err(e) = bootstrap_server_setup() {
            anstream::eprintln!("[ERROR] Failed to bootstrap server setup: {}", e);
            std::process::exit(1);
        }
        return;
    }

    anstream::eprintln!(
        "roco server: use --setup-tls-help, --gen-cert, --bootstrap-local-trust, or --bootstrap-server-setup"
    );
    std::process::exit(1);
}
