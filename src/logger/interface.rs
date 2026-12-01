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

use std::{io, pin::Pin};

use brooks_lib::{cdni::logging::record::LogRecord, hmds::logging::feed::LoggingFeedable};

pub trait LoggingInterfaceLogger<E>: LoggingFeedable<E> + Send + Sync {
    fn add_record(&self, log: LogRecord) -> Result<(), E>;
    fn log(&self, id: String) -> Result<String, E>;
    fn run(&self) -> Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;
}
