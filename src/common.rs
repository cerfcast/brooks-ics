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
    fmt::{self, Display},
    str::FromStr,
};

use serde::{
    Deserialize, Deserializer,
    de::{self, Visitor},
};

#[derive(Debug, Clone)]
pub struct Timeout(pub chrono::Duration);

impl Display for Timeout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}s", self.0.num_seconds())
    }
}

impl<'de> Deserialize<'de> for Timeout {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct RawTimeoutVisitor;

        impl<'de> Visitor<'de> for RawTimeoutVisitor {
            type Value = Timeout;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("Timeout value (in seconds)")
            }
            fn visit_str<E>(self, s: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                let duration: i64 = s.parse().map_err(|e| de::Error::custom(e))?;
                Ok(Timeout(chrono::Duration::seconds(duration)))
            }
        }
        deserializer.deserialize_str(RawTimeoutVisitor)
    }
}

impl FromStr for Timeout {
    type Err = <i64 as FromStr>::Err;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let duration: i64 = s.parse()?;
        Ok(Timeout(chrono::Duration::seconds(duration)))
    }
}

impl From<&Timeout> for chrono::Duration {
    fn from(value: &Timeout) -> Self {
        value.0
    }
}

pub mod never_ready {
    use std::{
        io,
        pin::Pin,
        task::{Context, Poll},
    };
    pub(crate) struct NeverReady {}

    impl Future for NeverReady {
        type Output = io::Result<()>;

        fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
            Poll::Pending
        }
    }
}
