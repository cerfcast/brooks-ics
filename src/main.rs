// brooks-ics, Copyright 2026, Will Hawkins
//
// This file is part of brooks-ics.

// This file is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program. If not, see <https://www.gnu.org/licenses/>.

use std::fmt::Display;
use std::path::PathBuf;

#[allow(
    redundant_imports,
    unused_imports,
    clippy::single_component_path_imports
)]
use brooks_lib;
use clap::parser::ValueSource::CommandLine;

#[cfg(test)]
mod test;

use crate::common::Timeout;
use crate::hmds::HmdsUserConfiguration;
use brooks_lib::hmds::HmdsServerConfiguration;
use brooks_lib::hmds::logging::session::Span;
use brooks_lib::hmds::logging::supported;
use clap::{ArgAction, ArgMatches, CommandFactory, Parser, Subcommand};
use clio::ClioPath;
use flexi_logger::{FileSpec, LogSpecification, Logger};
use log::warn;
use log::{LevelFilter, info};
use std::net::IpAddr;

mod common;
mod echo;
mod hmds;
mod logger;
mod proxy;

#[derive(Debug, Clone)]
enum AppDebugLevel {
    Error,
    Warn,
    Info,
    Debug,
}

impl From<u8> for AppDebugLevel {
    fn from(value: u8) -> Self {
        if value >= 3 {
            Self::Debug
        } else if value >= 2 {
            Self::Info
        } else if value >= 1 {
            Self::Warn
        } else {
            Self::Error
        }
    }
}

impl From<AppDebugLevel> for LevelFilter {
    fn from(value: AppDebugLevel) -> Self {
        match value {
            AppDebugLevel::Error => LevelFilter::Error,
            AppDebugLevel::Warn => LevelFilter::Warn,
            AppDebugLevel::Info => LevelFilter::Info,
            AppDebugLevel::Debug => LevelFilter::Debug,
        }
    }
}

#[derive(Parser)]
struct App {
    #[arg(long, action=ArgAction::Count)]
    debug: u8,

    #[arg(long)]
    log_file: Option<ClioPath>,

    #[command(subcommand)]
    command: Commands,

    #[arg(long)]
    dry_run: bool,
}

#[derive(Subcommand, Debug)]
enum Commands {
    Proxy {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value = "8080")]
        port: u16,
        #[arg(long)]
        path: String,
    },
    Echo {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value = "8080")]
        port: u16,
    },
    Hmds {
        #[arg(long, default_value = "127.0.0.1")]
        ip: String,
        #[arg(long, default_value = "8080")]
        port: u16,
        #[arg(long)]
        origin: Option<String>,

        #[arg(long)]
        logger: Option<String>,

        #[arg(long)]
        config: Option<PathBuf>,

        #[cfg(feature = "domain")]
        #[arg(long, default_value = "/tmp/brooks/server")]
        path: PathBuf,

        #[arg(long, default_value = "300")]
        timeout: Timeout,

        #[cfg(feature = "domain")]
        #[arg(long)]
        user: Option<String>,
        #[cfg(feature = "domain")]
        #[arg(long)]
        group: Option<String>,
    },
}

#[derive(Debug)]
pub enum AppError {
    CliError(Box<dyn std::error::Error>),
    IcsError(Box<dyn std::error::Error>),
    EchoError(std::io::Error),
    ProxyError(std::io::Error),
}
pub type CliResult<T> = Result<T, AppError>;

impl Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AppError::CliError(e) => write!(f, "{e}"),
            AppError::IcsError(e) => write!(f, "Interconnection server error: {e}"),
            AppError::ProxyError(e) => write!(f, "CDNI proxy server error: {e}"),
            AppError::EchoError(e) => write!(f, "HTTP echo server error: {e}"),
        }
    }
}

// Multi threaded runtime needed for the Brooks library.
#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let app_matches = App::command().get_matches();
    let App {
        debug: raw_debug,
        log_file: maybe_log_file,
        dry_run,
        command,
    } = App::parse();

    let (debug, command) = (Into::<AppDebugLevel>::into(raw_debug), command);

    // First, setup logging.
    let mut log_builder = LogSpecification::builder();
    log_builder.default(From::<AppDebugLevel>::from(debug));
    let mut logger = Logger::with(log_builder.build());
    logger = if let Some(log_file) = maybe_log_file {
        logger.log_to_file(FileSpec::default().directory(log_file.path()))
    } else {
        logger
    };

    let logger = logger
        .start()
        .unwrap_or_else(|e| panic!("Logger initialization failed with {}", e));

    info!(
        "Logging at {:?} level",
        logger
            .current_max_level()
            .unwrap_or_else(|e| panic!("Logger interrogation failed with {}", e))
    );

    info!("Executing requested command: {:?}", command);

    let result = execute_command(command, app_matches, dry_run).await;

    if let Err(e) = result {
        println!("Error: {e}");
        let mut cli = App::command();
        println!("{}", cli.render_help());
    }
}

async fn execute_command(
    command: Commands,
    app_matches: ArgMatches,
    dry_run: bool,
) -> Result<(), AppError> {
    match command {
        Commands::Proxy { host, port, path } => {
            match HmdsServerConfiguration::new_by_sense(&path) {
                Ok(config) => proxy::proxy(host, port, config)
                    .await
                    .map_err(AppError::ProxyError),
                Err(e) => Err(AppError::CliError(e.into())),
            }
        }
        Commands::Echo { host, port } => echo::echo(host, port).await.map_err(AppError::ProxyError),
        Commands::Hmds {
            timeout,
            origin,
            config,
            logger,
            ip,
            port,
            #[cfg(feature = "domain")]
                path: domain_socket_path,
            #[cfg(feature = "domain")]
                user: domain_socket_owner_user,
            #[cfg(feature = "domain")]
                group: domain_socket_owner_group,
        } => {
            let subcommand_matches = app_matches
                .subcommand_matches("hmds")
                .expect("Could not get subcommand argument matches.");
            let ip_from_commandline = subcommand_matches
                .value_source("ip")
                .expect("Could not get source of ip parameter to hmds subcommand.")
                == CommandLine;
            let port_on_commandline = subcommand_matches
                .value_source("port")
                .expect("Could not get source of port parameter to hmds subcommand.")
                == CommandLine;
            let timeout_on_commandline = subcommand_matches
                .value_source("timeout")
                .expect("Could not get source of timeout parameter to hmds subcommand.")
                == CommandLine;
            #[cfg(feature = "domain")]
            let path_on_commandline = subcommand_matches
                .value_source("path")
                .expect("Could not get source of ip parameter to hmds subcommand.")
                == CommandLine;

            let config = if let Some(config_file_path) = config {
                HmdsUserConfiguration::new(&config_file_path)
                    .map_err(|e| AppError::CliError(e.into()))?
            } else {
                HmdsUserConfiguration::default()
            };

            let timeout = if let Some(config_general) = &config.general
                && let Some(config_general_timeout) = &config_general.timeout
            {
                // Tell the user about an overlap ...
                if timeout_on_commandline {
                    warn!(
                        "--timeout given on command line and timeout specified in config file; using {config_general_timeout} from config file"
                    )
                }
                config_general_timeout.clone()
            } else {
                timeout
            };

            let ip = if let Some(ics_http) = &config.ics_http
                && let Some(ics_http_ip) = &ics_http.ip
            {
                // Tell the user about an overlap ...
                if ip_from_commandline {
                    warn!(
                        "--ip given on command line and ip specified in config file; using {ics_http_ip} from config file"
                    )
                }
                ics_http_ip.parse::<IpAddr>().map_err(|e| {
                    AppError::CliError(
                        format!("Could not parse {ics_http_ip} into an IP address: {e}").into(),
                    )
                })?
            } else {
                ip.parse::<IpAddr>().map_err(|e| {
                    AppError::CliError(
                        format!("Could not parse {ip} into an IP address: {e}").into(),
                    )
                })?
            };

            // Handling origin out of order because its default is the configured ip.
            let origin = if let Some(config_general) = &config.general
                && let Some(config_general_origin) = &config_general.origin
            {
                // Tell the user about an overlap ...
                if origin.is_some() {
                    warn!(
                        "--origin given on command line and origin specified in config file; using {config_general_origin} from config file"
                    )
                }
                (Some(config_general_origin.clone()), None)
            } else {
                origin
                    .map(|maybe_host| (Some(maybe_host), None))
                    .unwrap_or((None, Some(ip)))
            };

            // The user _may_ have given an ip in the form of a string. Turn it into an IP if possible.
            let origin = match origin {
                (Some(maybe_hostname), None) => maybe_hostname
                    .parse::<IpAddr>()
                    .map(|ip| (None, Some(ip)))
                    .unwrap_or((Some(maybe_hostname), None)),
                (None, Some(ip)) => (None, Some(ip)),
                _ => unreachable!(),
            };

            let port = if let Some(ics_http) = &config.ics_http
                && let Some(ics_http_port) = &ics_http.port
            {
                // Tell the user about an overlap ...
                if port_on_commandline {
                    warn!(
                        "--port given on command line and port specified in config file; using {ics_http_port} from config file"
                    )
                }
                *ics_http_port
            } else {
                port
            };

            #[cfg(feature = "domain")]
            let path = if let Some(ics_domain) = &config.ics_domain
                && let Some(ics_domain_path) = &ics_domain.path
            {
                // Tell the user about an overlap ...
                if path_on_commandline {
                    warn!(
                        "--path given on command line and path specified in config file; using {ics_domain_path:?} from config file"
                    )
                }
                ics_domain_path.clone()
            } else {
                domain_socket_path
            };

            #[cfg(feature = "domain")]
            let domain_socket_owner_user = if let Some(ics_domain) = &config.ics_domain
                && let Some(ics_domain_user) = &ics_domain.user
            {
                // Tell the user about an overlap ...
                if domain_socket_owner_user.is_some() {
                    warn!(
                        "--user given on command line and user specified in config file; using {ics_domain_user:?} from config file"
                    )
                }
                Some(ics_domain_user.clone())
            } else {
                domain_socket_owner_user
            };

            #[cfg(feature = "domain")]
            let domain_socket_owner_group = if let Some(ics_domain) = &config.ics_domain
                && let Some(ics_domain_group) = &ics_domain.group
            {
                // Tell the group about an overlap ...
                if domain_socket_owner_group.is_some() {
                    warn!(
                        "--group given on command line and group specified in config file; using {ics_domain_group:?} from config file"
                    )
                }
                Some(ics_domain_group.clone())
            } else {
                domain_socket_owner_group
            };

            let logger_config = if let Some(logger_config) = &config.logger {
                // Tell the group about an overlap ...
                if logger.is_some() {
                    warn!(
                        "--logger given on command line and logger specified in config file; using logger configuration from config file"
                    )
                }

                logger_config.clone()
            } else if let Some(logger) = logger {
                logger::config::UserConfiguration {
                    name: logger,
                    config: None,
                }
            } else {
                return Err(AppError::CliError("Missing logger configuration".into()));
            };

            // If the user is just testing.
            if dry_run {
                return Ok(());
            }

            let mut ls = supported::LiSession {
                metadata: supported::LiMetadata {
                    uuid: Some(uuid::Uuid::from_bytes(rand::random())),
                    origin: Some(origin),
                    start: Some(chrono::Utc::now()),
                    stop: None,
                    author: Some("Brooks ICS".to_string()),
                    generator: Some("Brooks ICS".to_string()),
                },
                current_span: Span {
                    start: chrono::Utc::now(),
                    stop: None,
                    records: vec![],
                },
            };
            ls.metadata.uuid = Some(uuid::Uuid::from_bytes(rand::random()));

            // Get the Logger Builder.
            let logger_builder = logger::builder::Builder::new();

            let logger = logger_builder
                .build(&logger_config, ls)
                .await
                .map_err(|e| AppError::CliError(e.into()))?;

            let server_lii = logger.clone();
            let logger_lii = logger.clone();

            match tokio::select! {
                    _ = tokio::signal::ctrl_c() => {
                        Ok(())
                    },
                    result = {
                        #[cfg(feature = "domain")]
                        {
                            hmds::server(ip, port, path.as_path(), timeout, domain_socket_owner_user, domain_socket_owner_group, server_lii)
                        }
                        #[cfg(not(feature = "domain"))]
                        {
                            hmds::server(ip, port, timeout, server_lii)
                        }
                     } => result,
                    result = logger_lii.run() => result,
            } {
                Ok(ics_result) => Ok(ics_result),
                Err(spawn_error) => Err(AppError::IcsError(spawn_error.into())),
            }
        }
    }
}
