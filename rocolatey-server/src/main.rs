// Copyright (c) 2026 Manfred Wallner
// SPDX-License-Identifier: BUSL-1.1

use clap::{Arg, ArgMatches, Command};
mod authorized_keys_runtime;
mod jobs;
mod server_auth;
mod serverimpl;
mod startup;
mod tls;

use std::error::Error;
use std::net::SocketAddr;

#[cfg(windows)]
const WINDOWS_SERVICE_NAME: &str = "Rocolatey-Server";
#[cfg(windows)]
static SERVICE_BIND_CONFIG: std::sync::OnceLock<BindConfig> = std::sync::OnceLock::new();

/// Redirect std handles into a logfile under the OS temporary directory.
/// Only used for the Windows service, where no console is attached.
#[cfg(windows)]
fn init_log_redirect() {
    use std::env;
    use std::fs::OpenOptions;
    use std::os::windows::io::AsRawHandle;
    use std::path::PathBuf;
    use windows_sys::Win32::System::Console::{SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};

    let mut temp = env::var_os("TEMP").or_else(|| env::var_os("TMP"));
    if temp.is_none() {
        temp = env::var_os("TMPDIR");
    }
    let log_path = temp
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Temp"))
        .join("rocolatey-server.log");

    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&log_path) {
        let handle = file.as_raw_handle();
        unsafe {
            SetStdHandle(STD_OUTPUT_HANDLE, handle);
            SetStdHandle(STD_ERROR_HANDLE, handle);
        }
        std::mem::forget(file);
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
                .value_parser(clap::value_parser!(u16))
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

#[derive(Clone)]
struct BindConfig {
    addr: String,
    port: u16,
}

impl BindConfig {
    fn from_matches(matches: &ArgMatches) -> Result<Self, String> {
        let addr = matches
            .get_one::<String>("address")
            .cloned()
            .unwrap_or_else(|| "127.0.0.1".to_string());
        let port = *matches.get_one::<u16>("port").unwrap_or(
            &rocolatey_lib::server::ROCO_SERVER_DEFAULT_PORT
                .parse::<u16>()
                .unwrap(),
        );
        Ok(Self { addr, port })
    }

    fn socket_addr(&self) -> Result<SocketAddr, String> {
        startup::parse_socket_addr(&self.addr, self.port)
    }
}

/// Shared startup for foreground and Windows service execution.
async fn run_server(
    bind: &BindConfig,
    shutdown: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<(), String> {
    let socket_addr = bind.socket_addr()?;
    println!(" server binds on ip: {}", bind.addr);
    println!(" server binds on port: {}", bind.port);

    let tls_config = startup::prepare_server_trust()?;
    startup::ensure_tls_materials_loadable(&tls_config)?;
    startup::spawn_renewal_server_if_overlap(&tls_config, &bind.addr, bind.port);

    let warp_filter = serverimpl::create_warp_filter();
    let auth_runtime = server_auth::get_authorization_runtime();
    println!(" server using TLS (secure transport, mTLS required)");

    tls::serve_mtls_with_shutdown(
        warp_filter,
        socket_addr,
        &tls_config.cert_path,
        &tls_config.key_path,
        auth_runtime,
        shutdown,
    )
    .await
    .map_err(|e| format!("server TLS listener failed: {}", e))
}

fn run_foreground(bind: &BindConfig) -> Result<(), Box<dyn Error>> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    if let Err(e) = rt.block_on(run_server(bind, std::future::pending())) {
        eprintln!("{}", e);
        std::process::exit(1);
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let matches = build_cli().get_matches();
    let bind = BindConfig::from_matches(&matches)?;

    #[cfg(windows)]
    {
        use std::ffi::OsString;
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };
        use std::time::Duration;
        use windows_service::service::{
            ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
            ServiceType,
        };
        use windows_service::service_control_handler::{
            self, ServiceControlHandlerResult, ServiceStatusHandle,
        };
        use windows_service::service_dispatcher;

        fn service_main(_arguments: Vec<OsString>, bind: BindConfig) {
            init_log_redirect();

            let running = Arc::new(AtomicBool::new(true));
            let status_handle = match register_service_handler(running.clone()) {
                Ok(handle) => handle,
                Err(e) => {
                    eprintln!("service handler registration failed: {:?}", e);
                    return;
                }
            };

            let _ = status_handle.set_service_status(ServiceStatus {
                service_type: ServiceType::OWN_PROCESS,
                current_state: ServiceState::Running,
                controls_accepted: ServiceControlAccept::STOP,
                exit_code: ServiceExitCode::Win32(0),
                checkpoint: 0,
                wait_hint: Duration::from_secs(1),
                process_id: Some(std::process::id()),
            });

            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    eprintln!("failed to build tokio runtime: {:?}", e);
                    return;
                }
            };

            let shutdown_running = running.clone();
            if let Err(e) = rt.block_on(run_server(&bind, async move {
                while shutdown_running.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            })) {
                eprintln!(" service startup failed: {}", e);
            }

            let _ = status_handle.set_service_status(ServiceStatus {
                service_type: ServiceType::OWN_PROCESS,
                current_state: ServiceState::Stopped,
                controls_accepted: ServiceControlAccept::empty(),
                exit_code: ServiceExitCode::Win32(0),
                checkpoint: 0,
                wait_hint: Duration::default(),
                process_id: None,
            });
        }

        fn register_service_handler(
            running: Arc<AtomicBool>,
        ) -> windows_service::Result<ServiceStatusHandle> {
            service_control_handler::register(WINDOWS_SERVICE_NAME, move |control_event| {
                match control_event {
                    ServiceControl::Stop | ServiceControl::Shutdown => {
                        running.store(false, Ordering::SeqCst);
                        ServiceControlHandlerResult::NoError
                    }
                    _ => ServiceControlHandlerResult::NotImplemented,
                }
            })
        }

        extern "system" fn service_main_dispatcher(_argc: u32, _argv: *mut *mut u16) {
            if let Some(bind) = SERVICE_BIND_CONFIG.get().cloned() {
                service_main(Vec::new(), bind);
            }
        }

        // The Windows service dispatcher expects a plain extern "system" fn,
        // so pass the parsed bind configuration through a static once-lock.
        SERVICE_BIND_CONFIG.set(bind).ok();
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

    #[cfg(windows)]
    let bind = SERVICE_BIND_CONFIG
        .get()
        .cloned()
        .ok_or("service bind configuration missing")?;
    run_foreground(&bind)
}
