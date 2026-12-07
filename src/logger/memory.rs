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
            format::{Format::CdniLf1, LoggingSerializable},
            session::AddSessionRecord,
            supported::{LiRecord, LiSession},
        },
    },
};

use chrono::Utc;
use log::{debug, info, warn};
use tokio::time::sleep;

use crate::logger::{
    builder::{self, Error, LoggerBuilder},
    config::UserConfiguration,
    interface::{self, LoggingInterfaceLogger},
};

#[derive(Debug, Clone)]
pub struct LoggingInterfaceInMemory {
    pub interval: std::time::Duration,
    pub last_gen: Arc<Mutex<chrono::DateTime<Utc>>>,
    pub max_archived_spans: usize,
    pub log_session: Arc<Mutex<hmds::logging::supported::LiSession>>,
    pub spans: Arc<Mutex<Vec<hmds::logging::session::Span<LiRecord>>>>,
}

impl LoggingInterfaceLogger for LoggingInterfaceInMemory {
    fn add_record(
        &self,
        log: LogRecord,
    ) -> Pin<Box<dyn Future<Output = Result<(), interface::Error>>>> {
        let s = self.clone();
        Box::pin(async move {
            let mut log_session = s.log_session.lock().unwrap();
            log_session
                .add_record(log)
                .map_err(|e| interface::Error::Log(e.into()))
        })
    }

    fn log(&self, id: String) -> Pin<Box<dyn Future<Output = Result<String, interface::Error>>>> {
        let s = self.clone();
        Box::pin(async move {
            let id = id.parse::<usize>().map_err(|e| {
                interface::Error::Configuration(format!("Invalid log id {id}: {e}").into())
            })?;

            let session = s.log_session.lock().unwrap();
            let spans = s.spans.lock().unwrap();
            let span = spans.get(id).ok_or(interface::Error::Configuration(
                format!("Invalid log id {id}").into(),
            ))?;

            session.serialize(span, CdniLf1).map_err(|e| {
                interface::Error::Configuration(
                    format!("Could not serialize span {span:?}: {e}").into(),
                )
            })
        })
    }

    fn run(&self) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send>> {
        let s = self.clone();
        Box::pin(async move {
            loop {
                info!(
                    "Logging Interface Implementation: Preparing to sleep for {}",
                    s.interval.as_secs()
                );
                sleep(s.interval).await;
                debug!("Logging Interface Implementation: Archiving active span ...");
                let archived_span_ct = {
                    let mut spans = s.spans.lock().unwrap();
                    let mut current_session = s.log_session.lock().unwrap();
                    let mut last_gen = s.last_gen.lock().unwrap();
        
                    let mut finished_span = current_session.current_span.clone();
                    finished_span.stop = Some(chrono::Utc::now());
                    spans.push(finished_span);
        
                    let result = spans.len();
        
                    current_session.current_span = logging::session::Span {
                        start: chrono::Utc::now(),
                        stop: None,
                        records: vec![],
                    };
        
                    if result > s.max_archived_spans {
                        // If there are more than the max spans, drop the oldest.
                        spans.remove(0);
                    }
        
                    *last_gen = chrono::Utc::now();
                    result
                };
                debug!(
                    "Logging Interface Implementation: Done Archiving active span (archived span count: {archived_span_ct}"
                );
            }
        }.into_future())
    }
}

impl<E> LoggingFeedable<E> for LoggingInterfaceInMemory {
    fn metadata(&self) -> Result<(LoggingFeed, Vec<LoggingFeedEntry>), E> {
        let (last_gen, uuid, generator, author) = {
            let log_session = self.log_session.lock().unwrap();
            let last_gen = self.last_gen.lock().unwrap();
            (
                *last_gen,
                log_session.metadata.uuid,
                log_session.metadata.generator.clone(),
                log_session.metadata.author.clone(),
            )
        };

        let header = LoggingFeed {
            title: "Title".to_string(),
            updated: last_gen,
            uuid: uuid.unwrap_or_default(),
            generator: logging::feed::GeneratorId {
                version: "1".to_string(),
                name: generator.unwrap_or("Unknown Generator".to_string()),
            },
            author: author.unwrap_or("Unknown Author".to_string()),
        };

        let mut entries: Vec<LoggingFeedEntry> = vec![];
        let spans = {
            let spans = self.spans.lock().unwrap();
            spans.clone()
        };
        for (i, entry) in spans.iter().enumerate() {
            let atom_entry = LoggingFeedEntry {
                title: "Entry title.".to_string(),
                id: uuid.unwrap_or_default(),
                updated: entry.stop.unwrap_or(last_gen),
                path: format!("{i}"),
                summary: None,
            };

            entries.push(atom_entry);
        }

        Ok((header, entries))
    }
}

pub struct InMemoryLoggerBuilder {}

impl LoggerBuilder for InMemoryLoggerBuilder {
    fn build(
        &self,
        session: LiSession,
        config: &UserConfiguration,
    ) -> Pin<Box<dyn Future<Output = Result<Arc<dyn LoggingInterfaceLogger>, Error>> + Send>> {
        let config = config.clone();
        Box::pin(async move {
            let params = ["archive_count", "interval"];

            config.only(&params).iter().for_each(|extra_param| {
                warn!("{extra_param} is not a parameter for the In-Memory logger; skipping")
            });

            // Defaults
            let mut archive_count = 5usize;
            let mut interval = std::time::Duration::from_secs(10);

            if let Some(config) = &config.config {
                if let Some(a) = config.get("archive_count") {
                    archive_count = a.as_integer().ok_or(builder::Error::BadConfiguration(
                        format!("{a} could not be parsed as an integer.").into(),
                    ))? as usize;
                } else {
                    warn!(
                        "No configuration options given for archive_count for In-Memory logger; using default of {archive_count}"
                    )
                }

                if let Some(a) = config.get("interval") {
                    interval = std::time::Duration::from_secs(
                        a.as_integer().ok_or(builder::Error::BadConfiguration(
                            format!("{a} could not be parsed as an integer number of seconds.")
                                .into(),
                        ))? as u64,
                    );
                } else {
                    warn!(
                        "No configuration options given for interval for In-Memory logger; using default of {interval:?}"
                    )
                }
            } else {
                warn!("No configuration options given for In-Memory logger; using defaults")
            }

            Ok(Arc::new(LoggingInterfaceInMemory {
                last_gen: Arc::new(Mutex::new(chrono::Utc::now())),
                max_archived_spans: archive_count,
                interval,
                log_session: Arc::new(Mutex::new(session)),
                spans: Arc::new(Mutex::new(vec![])),
            }) as Arc<dyn LoggingInterfaceLogger>)
        })
    }

    fn name(&self) -> String {
        "InMemory".to_string()
    }
}
