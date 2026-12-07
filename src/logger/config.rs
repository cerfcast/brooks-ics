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

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct UserConfiguration {
    pub name: String,
    pub config: Option<toml::Table>,
}

impl UserConfiguration {
    /// Warn if there are more than the `fields` in this configuration.
    pub fn only(&self, fields: &[&str]) -> Vec<String> {
        if let Some(config) = &self.config {
            config
                .keys()
                .filter(|x| !fields.contains(&x.as_str()))
                .cloned()
                .collect()
        } else {
            vec![]
        }
    }
}
