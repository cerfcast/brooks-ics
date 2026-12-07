// brooks-ics, Copyright 2026, Will Hawkins
//
// This file is part of brooks-ics.
//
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

use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{self, Read},
    net::IpAddr,
    path::Path,
    sync::{Arc, Mutex},
};

use actix_web::{
    App, HttpResponse, HttpServer, delete, get, http::header::ContentType, middleware::Logger,
    post, put, web,
};
use awc::http::StatusCode;
#[cfg(feature = "domain")]
use brooks_lib::hmds;
use brooks_lib::{
    cdni::{self, imd::spec::TypedHostMetadata, logging::record::LogRecord},
    hmds::{
        ExpirableJsonValue,
        logging::feed::{LoggingFeedFormat::Atom, LoggingFeedGenerate, LoggingFeedable},
    },
};
use chrono::{DateTime, Utc};

#[cfg(feature = "domain")]
use log::error;
use log::{debug, info};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg(feature = "domain")]
use std::{fs, path::PathBuf};
#[cfg(feature = "domain")]
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
};

#[cfg(not(feature = "domain"))]
use crate::common::never_ready;

use crate::{
    common::Timeout,
    logger::{
        self,
        interface::{self, LoggingInterfaceLogger},
    },
};

#[derive(Debug, Clone, Deserialize, Default)]
pub struct HmdsUserConfigurationGeneral {
    pub timeout: Option<Timeout>,
    pub origin: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct HmdsUserConfigurationIcsHttp {
    pub ip: Option<String>,
    pub port: Option<u16>,
}

#[cfg(feature = "domain")]
#[derive(Debug, Clone, Deserialize, Default)]
pub struct HmdsUserConfigurationIcsDomain {
    pub path: Option<PathBuf>,
    pub user: Option<String>,
    pub group: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct HmdsUserConfiguration {
    pub general: Option<HmdsUserConfigurationGeneral>,
    pub ics_http: Option<HmdsUserConfigurationIcsHttp>,
    #[cfg(feature = "domain")]
    pub ics_domain: Option<HmdsUserConfigurationIcsDomain>,

    pub logger: Option<logger::config::UserConfiguration>,
}

impl HmdsUserConfiguration {
    /// Attempt to read a [`HmdsUserConfiguration`] from the contents of `p`.
    pub fn new(p: &Path) -> Result<Self, std::io::Error> {
        let mut file = OpenOptions::new().read(true).open(p)?;

        let mut config_file_contents: Vec<u8> = vec![];
        file.read_to_end(&mut config_file_contents)?;

        let config_file_contents =
            String::from_utf8(config_file_contents).map_err(std::io::Error::other)?;
        let config_file_contents = config_file_contents
            .parse::<toml::Table>()
            .map_err(std::io::Error::other)?;

        let mut config = HmdsUserConfiguration::default();

        if let Some(general_table) = config_file_contents.get("general") {
            config.general =
                Some(toml::Value::try_into(general_table.clone()).map_err(std::io::Error::other)?);
        }

        if let Some(ics_http) = config_file_contents.get("http") {
            config.ics_http =
                Some(toml::Value::try_into(ics_http.clone()).map_err(std::io::Error::other)?);
        }

        #[cfg(feature = "domain")]
        if let Some(ics_domain) = config_file_contents.get("domain") {
            config.ics_domain =
                Some(toml::Value::try_into(ics_domain.clone()).map_err(std::io::Error::other)?);
        }

        if let Some(logger_table) = config_file_contents.get("logger") {
            config.logger =
                Some(toml::Value::try_into(logger_table.clone()).map_err(std::io::Error::other)?);
        };

        Ok(config)
    }
}

pub type Hmds = (DateTime<Utc>, TypedHostMetadata<()>);

#[derive(Clone)]
pub struct HmdsWebConfiguration {
    ip: IpAddr,
    port: u16,
    hmds: Arc<Mutex<HashMap<String, Hmds>>>,
    log_session: Arc<dyn LoggingInterfaceLogger>,
    timeout: Timeout,
}

#[cfg(feature = "domain")]
#[derive(Clone)]
pub struct HmdsDomainConfiguration {
    hmds: Arc<Mutex<HashMap<String, Hmds>>>,
    log_session: Arc<dyn LoggingInterfaceLogger>,
    server_path: PathBuf,
    user: Option<String>,
    group: Option<String>,
}

#[cfg(feature = "domain")]
impl Drop for HmdsDomainConfiguration {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_file(self.server_path.as_path()) {
            error!("There was an error removing the domain socket: {e}")
        } else {
            debug!("Domain socket was removed safely.")
        }
    }
}

#[cfg(not(feature = "domain"))]
#[derive(Clone)]
pub struct HmdsDomainConfiguration {}

#[derive(Serialize, Deserialize)]
struct Query {
    host: String,
}

#[delete("/update/")]
async fn delete_hmd(
    query: web::Query<Query>,
    data: web::Data<HmdsWebConfiguration>,
) -> actix_web::Result<String> {
    let address = &query.host;

    let mut hmds = data
        .hmds
        .lock()
        .map_err(|e| actix_web::error::ErrorInternalServerError(e.to_string()))?;

    hmds.remove(address);

    Ok("".to_string())
}

#[put("/update/")]
async fn add_hmd(
    query: web::Query<Query>,
    info: web::Json<TypedHostMetadata<()>>,
    data: web::Data<HmdsWebConfiguration>,
) -> actix_web::Result<String> {
    let address = &query.host;

    let mut hmds = data
        .hmds
        .lock()
        .map_err(|e| actix_web::error::ErrorInternalServerError(e.to_string()))?;

    let expiry = Utc::now() + Into::<chrono::Duration>::into(&data.timeout);

    let response = serde_json::to_string(&ExpirableJsonValue {
        expiry,
        host: address.to_string(),
        value: serde_json::to_value(&info.0).expect("Could not serialize an HMD entry"),
    })?;

    hmds.insert(address.clone(), (expiry, info.0));

    Ok(response)
}

#[get("/status/")]
async fn status(data: web::Data<HmdsWebConfiguration>) -> actix_web::Result<String> {
    let res: Vec<_> = data
        .hmds
        .lock()
        .map_err(|e| actix_web::error::ErrorInternalServerError(e.to_string()))?
        .iter()
        .map(|(host, (timeout, value))| ExpirableJsonValue {
            expiry: *timeout,
            host: host.to_string(),
            value: serde_json::to_value(value).expect("Could not serialize a HMD entry"),
        })
        .collect();
    Ok(serde_json::to_string(&res)?)
}

#[get("/qry/")]
async fn qry(
    query: web::Query<Query>,
    data: web::Data<HmdsWebConfiguration>,
) -> actix_web::Result<String> {
    let query = &query.host;

    let found = {
        let hmds = data.hmds.lock().unwrap();
        hmds.get_key_value(query)
            .map(|(key, (ts, f))| (key.clone(), (*ts, f.clone())))
    };

    match found {
        Some((key, (timestamp, found))) => Ok(serde_json::to_string(&ExpirableJsonValue {
            expiry: timestamp,
            host: key,
            value: serde_json::to_value(found)?,
        })?),
        None => Ok(serde_json::to_string(&Value::Null)?),
    }
}

#[post("/plog/")]
async fn plog_handler(
    body: web::Json<cdni::logging::record::LogRecordRaw>,
    data: web::Data<HmdsWebConfiguration>,
) -> actix_web::Result<String> {
    info!("HMDS log on HTTP.");
    let llog: LogRecord = TryInto::<LogRecord>::try_into(body.0).map_err(std::io::Error::other)?;
    info!("HMDS log: {llog:?}");

    data.log_session
        .add_record(llog)
        .await
        .map_err(|e| actix_web::error::InternalError::new(e, StatusCode::INTERNAL_SERVER_ERROR))?;

    debug!("Successfully logged a record over HTTP.");

    Ok("".into())
}

#[get("/atom/")]
async fn atom_handler(data: web::Data<HmdsWebConfiguration>) -> HttpResponse {
    match (&*data.log_session as &dyn LoggingFeedable<interface::Error>).feed(Atom) {
        Err(e) => HttpResponse::InternalServerError().body(e.to_string()),
        Ok(atom) => HttpResponse::Ok()
            .content_type(ContentType::xml())
            .body(atom),
    }
}

#[get("/log/{log_id}")]
async fn log_handler(
    path: web::Path<String>,
    data: web::Data<HmdsWebConfiguration>,
) -> HttpResponse {
    let log_id = path.into_inner();
    match data.log_session.log(log_id).await {
        Err(e) => HttpResponse::InternalServerError().body(e.to_string()),
        Ok(latom) => HttpResponse::Ok()
            .content_type(ContentType::plaintext())
            .body(latom),
    }
}

#[allow(unused)]
pub async fn server(
    ip: IpAddr,
    port: u16,
    #[cfg(feature = "domain")] path: &Path,
    timeout: Timeout,
    #[cfg(feature = "domain")] user: Option<String>,
    #[cfg(feature = "domain")] group: Option<String>,
    logging: Arc<dyn LoggingInterfaceLogger>,
) -> io::Result<()> {
    let metadata: HashMap<String, (DateTime<Utc>, TypedHostMetadata<()>)> = HashMap::new();
    let metadata = Arc::new(Mutex::new(metadata));

    let web_configuration = HmdsWebConfiguration {
        ip,
        port,
        log_session: logging.clone(),
        hmds: metadata.clone(),
        timeout,
    };

    #[cfg(feature = "domain")]
    let domain_configuration = HmdsDomainConfiguration {
        hmds: metadata.clone(),
        server_path: path.to_owned(),
        log_session: logging.clone(),
        user: user.clone(),
        group: group.clone(),
    };
    #[cfg(not(feature = "domain"))]
    let domain_configuration = HmdsDomainConfiguration {};

    let result = tokio::select! {
            result = domain_hmds(domain_configuration) => result,
            result = {
                info!("About to start HTTP HMDS server on http://{ip}:{port}/");
                let inner_web_configuration = web_configuration.clone();
                HttpServer::new(move || {
                    App::new()
                    .app_data(web::Data::new(inner_web_configuration.clone()))
                    .wrap(Logger::default())
                    .wrap(actix_cors::Cors::permissive())
                    .service(delete_hmd)
                    .service(add_hmd)
                    .service(status)
                    .service(qry)
                    .service(atom_handler)
                    .service(log_handler)
                    .service(plog_handler)
                })
                .disable_signals()
                .bind((web_configuration.ip, web_configuration.port))?
                .run()
            } => result,
    };

    result
}

#[cfg(feature = "domain")]
async fn write_entire(s: &mut UnixStream, d: &[u8]) -> io::Result<usize> {
    s.write_u64_le(d.len() as u64).await?;

    let mut already_sent = 0usize;
    loop {
        s.writable().await?;
        match s.try_write(&d[already_sent..]) {
            Ok(n) => {
                if n == 0 {
                    return Ok(already_sent);
                }
                already_sent += n;
                if already_sent == d.len() {
                    return Ok(already_sent);
                }
                continue;
            }
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(feature = "domain")]
async fn read_entire(s: &mut UnixStream, d: &mut [u8]) -> io::Result<usize> {
    let mut already_read = 0usize;
    loop {
        s.readable().await?;
        match s.try_read(&mut d[already_read..]) {
            Ok(n) => {
                if n == 0 {
                    return Ok(already_read);
                }
                already_read += n;
                if already_read == d.len() {
                    return Ok(already_read);
                }
                continue;
            }
            Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(feature = "domain")]
pub async fn domain_hmds(config: HmdsDomainConfiguration) -> io::Result<()> {
    let server_path = &config.server_path;
    let socket = UnixListener::bind(server_path.as_path())?;

    #[cfg(feature = "domain")]
    {
        // Now that we have bound, let's try to change the permissions on that file.
        let user = if let Some(user) = &config.user {
            let user = pwd_grp::getpwnam(user)?.ok_or(io::Error::other(format!(
                "Cannot find information about user {}",
                user
            )))?;
            Some(user.uid)
        } else {
            None
        };

        let group = if let Some(group) = &config.group {
            let group = pwd_grp::getgrnam(group)?.ok_or(io::Error::other(format!(
                "Cannot find information about group {}",
                group
            )))?;
            Some(group.gid)
        } else {
            None
        };
        std::os::unix::fs::chown(server_path.as_path(), user, group)?;
    }

    #[cfg(not(feature = "domain"))]
    {
        if config.user.is_some() || config.group.is_some() {
            eprintln!(
                "Configuring a user/group for the domain socket on a non-UNIX platform is a no-op."
            )
        }
    }

    info!("Listening for HMDS queries on UNIX domain socket at {server_path:?}");
    loop {
        // Wait for the socket to be readable
        let (client, _) = socket.accept().await?;

        if let Err(e) = do_domain_hmds(client, config.clone()).await {
            error!("Error processing HMDS message: {e}");
            error!("Will continue ...");
        }
    }
}

#[cfg(feature = "domain")]
pub async fn do_domain_hmds(
    mut client: UnixStream,
    config: HmdsDomainConfiguration,
) -> io::Result<()> {
    client.readable().await?;

    let incoming_buffer_size = match client.read_u64_le().await {
        Ok(ibs) => ibs,
        Err(_) => todo!(),
    };

    let mut buf: Vec<u8> = vec![0; incoming_buffer_size as usize];

    if read_entire(&mut client, &mut buf).await.is_err() {
        todo!();
    };

    let message_body = String::from_utf8(buf).expect("Could not convert message body into string");
    let message = serde_json::from_str::<hmds::HmdsDomainMessage>(&message_body)
        .map_err(std::io::Error::other)?;

    info!("HMDS message on UNIX domain socket: {message:?}");

    match message.ty {
        hmds::HmdsDomainMessageType::Query => {
            info!("HMDS query on UNIX domain socket.");
            let query = serde_json::from_value::<hmds::HmdsDomainMessageQuery>(message.value)
                .map_err(std::io::Error::other)?;
            let found = {
                let hmds = config.hmds.lock().unwrap();
                hmds.get_key_value(&query.query)
                    .map(|(key, (ts, f))| (key.clone(), (*ts, f.clone())))
            };

            match found {
                Some((key, (timestamp, found))) => {
                    write_entire(
                        &mut client,
                        serde_json::to_string(&ExpirableJsonValue {
                            expiry: timestamp,
                            host: key,
                            value: serde_json::to_value(found)?,
                        })
                        .map_err(std::io::Error::other)?
                        .as_bytes(),
                    )
                    .await?;
                }
                None => {
                    write_entire(&mut client, &[]).await?;
                }
            }
        }
        hmds::HmdsDomainMessageType::Log => {
            info!("HMDS log on UNIX domain socket.");
            let log_raw = serde_json::from_value::<hmds::HmdsDomainMessageLog>(message.value)
                .map_err(std::io::Error::other)?;
            let log: LogRecord =
                TryInto::<LogRecord>::try_into(log_raw.log).map_err(std::io::Error::other)?;
            info!("HMDS log: {log:?}");

            {
                if let Err(e) = config.log_session.add_record(log).await {
                    error!(
                        "There was an error adding a log record to the current logging session: {e}"
                    );
                } else {
                    debug!("Successfully logged a record.");
                };
            }
        }
    }
    Ok(())
}

#[cfg(not(feature = "domain"))]
pub async fn domain_hmds(_: HmdsDomainConfiguration) -> io::Result<()> {
    info!("UNIX domain socket access to the proxy server is not supported.");
    never_ready::NeverReady {}.await
}

#[cfg(feature = "domain")]
#[allow(unused)]
pub async fn query_proxy_config(query: &str, server_path: &Path) -> io::Result<String> {
    let mut socket = UnixStream::connect(server_path).await?;

    // Wait for the socket to be readable
    socket.writable().await?;

    write_entire(&mut socket, query.as_bytes()).await?;

    socket.readable().await?;

    let incoming_buffer_size = match socket.read_u64_le().await {
        Ok(ibs) => ibs,
        Err(_) => todo!(),
    };

    let mut buf: Vec<u8> = vec![0; incoming_buffer_size as usize];

    if read_entire(&mut socket, &mut buf).await.is_err() {
        todo!();
    };

    let s = String::from_utf8(buf).map_err(|_| io::ErrorKind::InvalidData)?;
    Ok(s)
}
