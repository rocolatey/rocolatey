extern crate clap;
mod choco_command;
mod cli;
pub mod output_style;
mod remote_output;

mod command_bad;
mod command_install;
mod command_license;
mod command_list;
mod command_outdated;
mod command_pin;
mod command_search;
mod command_server;
mod command_source;
mod command_uninstall;
mod command_upgrade;
mod server_bootstrap;
mod server_contract;
mod server_tls;
mod windows_service_setup;

#[tokio::main]
async fn main() {
    let mut cli = cli::build_cli();
    let matches = cli.clone().get_matches();

    // Resolve and activate color mode before any output.
    output_style::init_from_matches(&matches);

    match matches.subcommand() {
        Some(("bad", matches)) => command_bad::bad(matches).await,
        Some(("install", matches)) => command_install::install(matches).await,
        Some(("license", matches)) => command_license::license(matches),
        Some(("list", matches)) => command_list::list(matches).await,
        Some(("outdated", matches)) => command_outdated::outdated(matches).await,
        Some(("pin", matches)) => command_pin::pin(matches),
        Some(("source", matches)) => command_source::source(matches).await,
        Some(("search", matches)) => command_search::search(matches).await,
        Some(("server", matches)) => command_server::server(matches).await,
        Some(("uninstall", matches)) => command_uninstall::uninstall(matches).await,
        Some(("upgrade", matches)) => command_upgrade::upgrade(matches).await,
        _ => {
            if let Err(e) = cli.print_help() {
                anstream::eprintln!("Error printing help: {}", e);
            }
            anstream::println!(); // Add a newline after the help text
        }
    }
    // todo newline after everything?
}
