// Copyright (c) 2026 Manfred Wallner
// SPDX-License-Identifier: BUSL-1.1

use clap::{Arg, Command};
mod authorized_keys_runtime;
mod jobs;
mod server_auth;
mod serverimpl;
mod startup;
mod tls;

use std::env;
use std::error::Error;
use std::fs::OpenOptions;
use std::path::PathBuf;

#[cfg(windows)]
static SERVICE_BIND_ADDR: std::sync::OnceLock<String> = std::sync::OnceLock::new();
#[cfg(windows)]
static SERVICE_BIND_PORT: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
#[cfg(windows)]
const WINDOWS_SERVICE_NAME: &str = "Rocolatey-Server";

/// Redirect stdout and stderr into a logfile under the OS temporary directory.
fn init_log_redirect() {
    let mut temp = env::var_os("TEMP").or_else(|| env::var_os("TMP"));
    if temp.is_none() {
        temp = env::var_os("TMPDIR");
    }
    let temp = temp
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let log_path = temp.join("rocolatey-server.log");

    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&log_path) {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            let fd = file.as_raw_fd();
            unsafe {
                libc::dup2(fd, libc::STDOUT_FILENO);
                libc::dup2(fd, libc::STDERR_FILENO);
            }
        }

        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::Console::{
                SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
            };

            let handle = file.as_raw_handle();
            unsafe {
                SetStdHandle(STD_OUTPUT_HANDLE, handle);
                SetStdHandle(STD_ERROR_HANDLE, handle);
            }
            std::mem::forget(file);
        }
    }
}

fn build_cli() -> Command {
    let default_port = rocolatey_lib::server::ROCO_SERVER_DEFAULT_PORT;

    Command::new("Rocolatey Server")
        .version("0.9.5")
        .author("Manfred Wallner <schusterfredl@mwallner.net>")
        .about("provides web access to rocolatey-lib")
        .arg(
            Arg::new("port")
                .long("port")
                .short('p')
                .help("Sets the port to bind to")
                .value_parser(clap::value_parser!(String))
                .default_value(default_port),
        )
        .arg(
            Arg::new("address")
                .long("address")
                .short('a')
                .help("Sets the address to bind to")
                .value_parser(clap::value_parser!(String))
                .default_value("127.0.0.1"),
        )
}

async fn run_server(bind_addr: &str, bind_port: u16) {
    println!(" server binds on ip: {}", bind_addr);
    println!(" server binds on port: {}", bind_port);

    let tls_config = match startup::prepare_server_trust() {
        Ok(config) => config,
        Err(e) => {
            eprintln!("{}", e);
            std::process::exit(1);
        }
    };

    startup::spawn_renewal_server_if_overlap(&tls_config, bind_addr, bind_port);

    let warp_filter = serverimpl::create_warp_filter();
    let socket_addr = startup::socket_addr(bind_addr, bind_port);

    if let Err(e) = startup::ensure_tls_materials_loadable(&tls_config) {
        eprintln!("{}", e);
        std::process::exit(1);
    }

    let auth_runtime = server_auth::get_authorization_runtime();
    println!(" server using TLS (secure transport, mTLS required)");
    if let Err(e) = tls::serve_mtls(
        warp_filter,
        socket_addr,
        &tls_config.cert_path,
        &tls_config.key_path,
        auth_runtime,
    )
    .await
    {
        eprintln!("server TLS listener failed: {}", e);
        std::process::exit(1);
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let matches = build_cli().get_matches();
    // Redirect logs after arg parsing so --help/--version still print to console.
    init_log_redirect();

    let default_port = rocolatey_lib::server::ROCO_SERVER_DEFAULT_PORT;
    let bind_addr: &str = matches
        .get_one::<String>("address")
        .map(String::as_str)
        .unwrap_or("127.0.0.1");
    let bind_port: u16 = matches
        .get_one::<String>("port")
        .map(String::as_str)
        .unwrap_or(default_port)
        .parse()
        .expect("invalid port number");

    #[cfg(windows)]
    {
        use std::ffi::OsString;
        use windows_service::service_dispatcher;

        fn service_main(_arguments: Vec<OsString>) {
            use std::sync::{
                atomic::{AtomicBool, Ordering},
                Arc,
            };
            use std::time::Duration;
            use windows_service::service::{ServiceControl, ServiceState, ServiceStatus};
            use windows_service::service_control_handler::{self, ServiceControlHandlerResult};

            let running = Arc::new(AtomicBool::new(true));
            let running_clone = running.clone();

            let status_handle = match service_control_handler::register(
                WINDOWS_SERVICE_NAME,
                move |control_event| match control_event {
                    ServiceControl::Stop => {
                        running_clone.store(false, Ordering::SeqCst);
                        ServiceControlHandlerResult::NoError
                    }
                    _ => ServiceControlHandlerResult::NotImplemented,
                },
            ) {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("service handler registration failed: {:?}", e);
                    return;
                }
            };

            let _ = status_handle.set_service_status(ServiceStatus {
                service_type: windows_service::service::ServiceType::OWN_PROCESS,
                current_state: ServiceState::Running,
                controls_accepted: windows_service::service::ServiceControlAccept::STOP,
                exit_code: windows_service::service::ServiceExitCode::Win32(0),
                checkpoint: 0,
                wait_hint: Duration::from_secs(1),
                process_id: Some(std::process::id()),
            });

            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("failed to build tokio runtime: {:?}", e);
                    return;
                }
            };

            let default_bind_addr = SERVICE_BIND_ADDR
                .get()
                .cloned()
                .unwrap_or_else(|| "127.0.0.1".to_string());
            let default_bind_port = *SERVICE_BIND_PORT.get().unwrap_or(
                &rocolatey_lib::server::ROCO_SERVER_DEFAULT_PORT
                    .parse::<u16>()
                    .expect("invalid default port number"),
            );
            let (use_env_bind_addr, env_bind_addr) = rocolatey_lib::server::get_server_ip();
            let bind_addr = if use_env_bind_addr {
                env_bind_addr
            } else {
                default_bind_addr
            };
            let (use_env_bind_port, env_bind_port) = rocolatey_lib::server::get_server_port();
            let bind_port = if use_env_bind_port {
                env_bind_port.parse::<u16>().expect("invalid port number")
            } else {
                default_bind_port
            };

            rt.block_on(async move {
                let tls_config = match startup::prepare_server_trust() {
                    Ok(config) => config,
                    Err(e) => {
                        eprintln!("[HIGH] service startup failed: {}", e);
                        return;
                    }
                };

                startup::spawn_renewal_server_if_overlap(&tls_config, &bind_addr, bind_port);

                if let Err(e) = startup::ensure_tls_materials_loadable(&tls_config) {
                    eprintln!("{}", e);
                    return;
                }
                eprintln!(" service using TLS (secure transport, mTLS required)");

                let warp_filter = serverimpl::create_warp_filter();
                let socket_addr = startup::socket_addr(&bind_addr, bind_port);
                let auth_runtime = server_auth::get_authorization_runtime();
                let running_shutdown = running.clone();
                if let Err(e) = tls::serve_mtls_with_shutdown(
                    warp_filter,
                    socket_addr,
                    &tls_config.cert_path,
                    &tls_config.key_path,
                    auth_runtime,
                    async move {
                        while running_shutdown.load(Ordering::SeqCst) {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                        }
                    },
                )
                .await
                {
                    eprintln!("service TLS listener failed: {}", e);
                }
            });
        }

        extern "system" fn service_main_dispatcher(argc: u32, argv: *mut *mut u16) {
            use std::ffi::OsString;
            use std::os::windows::ffi::OsStringExt;

            let mut args: Vec<OsString> = Vec::new();
            if !argv.is_null() {
                unsafe {
                    for i in 0..(argc as isize) {
                        let ptr = *argv.offset(i);
                        if ptr.is_null() {
                            args.push(OsString::new());
                            continue;
                        }
                        let mut len: usize = 0;
                        while *ptr.add(len) != 0 {
                            len += 1;
                        }
                        let slice = std::slice::from_raw_parts(ptr, len);
                        args.push(OsString::from_wide(slice));
                    }
                }
            }
            service_main(args);
        }

        let _ = SERVICE_BIND_ADDR.set(bind_addr.to_string());
        let _ = SERVICE_BIND_PORT.set(bind_port);

        match service_dispatcher::start(WINDOWS_SERVICE_NAME, service_main_dispatcher) {
            Ok(()) => return Ok(()),
            Err(e) => {
                eprintln!(
                    "service_dispatcher failed: {:?}. Falling back to foreground run.",
                    e
                );
            }
        }
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(run_server(bind_addr, bind_port));

    Ok(())
}
