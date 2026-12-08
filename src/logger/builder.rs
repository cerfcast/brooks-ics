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

use std::{collections::HashMap, fmt::Display, pin::Pin, sync::Arc};

use brooks_lib::hmds::logging::supported::LiSession;

use crate::logger::{
    config::UserConfiguration, interface::LoggingInterfaceLogger, memory::InMemoryLoggerBuilder,
};

#[cfg(feature = "sqlite")]
use crate::logger::sqlite::SqliteLoggerBuilder;

#[derive(Debug)]
pub enum Error {
    NotFound(String),
    BadConfiguration(Box<dyn std::error::Error>),
}

impl Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotFound(logger_name) => write!(f, "Logger named {logger_name} not found"),
            Error::BadConfiguration(bad_configuration) => {
                write!(f, "Invalid configuration: {bad_configuration}")
            }
        }
    }
}

impl std::error::Error for Error {}

pub type FutureResult =
    Pin<Box<dyn Future<Output = Result<Arc<dyn LoggingInterfaceLogger>, Error>> + Send>>;

/// Those types that can build something that implements [`LoggingInterfaceLogger`] implement this trait.
pub trait LoggerBuilder {
    fn name(&self) -> String;
    fn build(&self, session: LiSession, config: &UserConfiguration) -> FutureResult;
}

/// Mediator of creation of the logger requested by the user through CLI/config configuration.
pub struct Builder {
    builders: HashMap<String, Box<dyn LoggerBuilder>>,
}

impl Builder {
    pub fn new() -> Self {
        let mut builders: HashMap<String, Box<dyn LoggerBuilder>> = HashMap::new();

        // As new logging interface implementations are added, instantiate them here.
        let in_memory = Box::new(InMemoryLoggerBuilder {});
        builders.insert(in_memory.name(), in_memory);

        #[cfg(feature = "sqlite")]
        {
            let sqlite = Box::new(SqliteLoggerBuilder {});
            builders.insert(sqlite.name(), sqlite);
        }

        Builder { builders }
    }

    pub async fn build(
        &self,
        config: &UserConfiguration,
        session: LiSession,
    ) -> Result<Arc<dyn LoggingInterfaceLogger>, Error> {
        let builder = self
            .builders
            .get(&config.name)
            .ok_or(Error::NotFound(config.name.to_string()))?;
        builder.build(session, config).await
    }
}
