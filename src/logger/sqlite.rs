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
    io,
    path::Path,
    pin::Pin,
    sync::{Arc, Mutex},
};

use brooks_lib::{
    cdni::logging::record::LogRecord,
    hmds::{
        self,
        logging::{
            self,
            feed::{LoggingFeed, LoggingFeedEntry, LoggingFeedable},
            format::{LogRecordDescribableRaw, LogRecordRawFieldType},
            session::AddSessionRecord,
            supported::{LiRecord, LiSession},
        },
    },
};

use log::{info, warn};
use turso::{Builder, Connection};

use crate::{
    common::never_ready::NeverReady,
    logger::{
        builder::{self, Error, LoggerBuilder},
        config::UserConfiguration,
        interface::{self, LoggingInterfaceLogger},
    },
};

pub struct SqliteLoggerBuilder {}

async fn establish_connection(path: &Path) -> Result<Connection, std::io::Error> {
    let db = Builder::new_local(
        path.to_str()
            .expect("Could not get the string-ified version of the path."),
    )
    .build()
    .await
    .map_err(std::io::Error::other)?;
    let conn = db.connect().map_err(std::io::Error::other)?;

    // Generate table column spec from the LiRecord.
    let table_column_spec = LiRecord::introspect()
        .iter()
        .map(|(name, ty)| {
            let ty = match ty {
                LogRecordRawFieldType::Bool => "bit",
                LogRecordRawFieldType::Float => "float",
                LogRecordRawFieldType::Date => "date",
                LogRecordRawFieldType::Time => "time",
                LogRecordRawFieldType::String => "text",
                LogRecordRawFieldType::Unsigned => "int",
            };

            format!("{name} {ty}")
        })
        .collect::<Vec<_>>()
        .join(",");

    // Create a table from that spec, if necessary.
    conn.execute(
        format!(
            "CREATE TABLE IF NOT EXISTS logs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            {table_column_spec}
        )"
        ),
        (),
    )
    .await
    .map_err(std::io::Error::other)?;

    Ok(conn)
}

impl LoggerBuilder for SqliteLoggerBuilder {
    fn build(
        &self,
        session: LiSession,
        config: &UserConfiguration,
    ) -> Pin<Box<dyn Future<Output = Result<Arc<dyn LoggingInterfaceLogger>, Error>> + Send>> {
        let config = config.clone();
        Box::pin(async move {
            let params = ["path"];

            config.only(&params).iter().for_each(|extra_param| {
                warn!("{extra_param} is not a parameter for the In-Memory logger; skipping")
            });

            // Defaults
            let mut path = Path::new("/temp/logger.sqlite");

            if let Some(config) = &config.config {
                if let Some(a) = config.get("path") {
                    path = Path::new(a.as_str().ok_or(builder::Error::BadConfiguration(
                        format!("{a} could not be parsed as an integer.").into(),
                    ))?);
                } else {
                    warn!(
                        "No configuration options given for path for sqlite logger; using default of {path:?}"
                    )
                }
            } else {
                warn!("No configuration options given for sqlite logger; using defaults")
            }

            let connection = establish_connection(path)
                .await
                .map_err(|e| builder::Error::BadConfiguration(Box::new(e)))?;

            Ok(Arc::new(LoggingInterfaceSqlite {
                connection: Arc::new(Mutex::new(connection)),
                log_session: Arc::new(Mutex::new(session)),
            }) as Arc<dyn LoggingInterfaceLogger>)
        })
    }

    fn name(&self) -> String {
        "Sqlite".to_string()
    }
}

impl<E> LoggingFeedable<E> for LoggingInterfaceSqlite {
    fn metadata(&self) -> Result<(LoggingFeed, Vec<LoggingFeedEntry>), E> {
        let (uuid, generator, author) = {
            let log_session = self.log_session.lock().unwrap();
            (
                log_session.metadata.uuid,
                log_session.metadata.generator.clone(),
                log_session.metadata.author.clone(),
            )
        };

        let header = LoggingFeed {
            title: "Title".to_string(),
            updated: chrono::Utc::now(),
            uuid: uuid.unwrap_or_default(),
            generator: logging::feed::GeneratorId {
                version: "1".to_string(),
                name: generator.unwrap_or("Sqlite Logger".to_string()),
            },
            author: author.unwrap_or("Unknown Author".to_string()),
        };

        let entries: Vec<LoggingFeedEntry> = vec![LoggingFeedEntry {
            title: "Entry title.".to_string(),
            id: uuid.unwrap_or_default(),
            updated: chrono::Utc::now(),
            path: "0".to_string(),
            summary: None,
        }];

        Ok((header, entries))
    }
}

#[derive(Debug, Clone)]
pub struct LoggingInterfaceSqlite {
    pub connection: Arc<Mutex<Connection>>,
    pub log_session: Arc<Mutex<hmds::logging::supported::LiSession>>,
}

#[allow(clippy::await_holding_lock)]
impl LoggingInterfaceLogger for LoggingInterfaceSqlite {
    fn add_record(
        &self,
        log: LogRecord,
    ) -> Pin<Box<dyn Future<Output = Result<(), interface::Error>>>> {
        let s = self.clone();
        Box::pin(async move {
            {
                let mut log_session = s.log_session.lock().unwrap();
                log_session
                    .add_record(log.clone())
                    .map_err(|e| interface::Error::Log(e.into()))?;
            }

            let conn = s.connection.lock().unwrap();

            let li_record =
                TryInto::<LiRecord>::try_into(&log).map_err(|e| interface::Error::Log(e.into()))?;

            let log_rows_added = conn
                .execute(
                    r#"INSERT INTO logs (date,
                        time,
                        time_taken,
                        c_groupid,
                        s_ip,
                        s_port,
                        s_hostname,
                        s_ccid,
                        s_sid,
                        u_uri,
                        cs_uri,
                        cs_method,
                        sc_status,
                        sc_total_bytes,
                        sc_entity_bytes,
                        sc_cached) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"#,
                [
                    Some(li_record.datetime.date_naive().to_string()),
                    Some(li_record.datetime.time().to_string()),
                    Some(li_record.time_taken.as_secs_f64().to_string()),
                    Some(li_record.c_groupid.to_string()),
                    li_record.s_ip.map(|ip| ip.to_string()),
                    li_record.s_port.map(|f| f.to_string()),
                    li_record.s_hostname.map(|f| f.to_string()),
                    li_record.s_ccid.map(|f| f.to_string()),
                    li_record.s_sid.map(|f| f.to_string()),
                    Some(li_record.u_uri.to_string()),
                    li_record.cs_uri.map(|f| f.to_string()),
                    Some(li_record.cs_method.to_string()),
                    Some(li_record.sc_status.to_string()),
                    Some(li_record.sc_total_bytes.to_string()),
                    li_record.sc_entity_bytes.map(|f| f.to_string()),
                    li_record.sc_cached.map(|f| f.to_string()),
                ])
                .await
                .map_err(|e| interface::Error::Log(Box::new(e)))?;

            info!("Logged {log_rows_added} rows.");
            Ok(())
        })
    }

    fn log(&self, _id: String) -> Pin<Box<dyn Future<Output = Result<String, interface::Error>>>> {
        Box::pin(async move { todo!() })
    }

    fn run(&self) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send>> {
        Box::pin(NeverReady {})
    }
}
