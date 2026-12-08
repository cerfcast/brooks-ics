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

#[allow(unused)]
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

    /// Error if there are missing required `fields` in this configuration.
    pub fn missing(&self, fields: &[&str]) -> Vec<String> {
        if let Some(config) = &self.config {
            fields
                .iter()
                .filter(|p| !config.contains_key(&p.to_string()))
                .map(|f| f.to_string())
                .collect()
        } else {
            fields.iter().map(|f| f.to_string()).collect()
        }
    }
}

#[cfg(test)]
mod test_user_configuration {
    use crate::logger::config::UserConfiguration;

    #[test]
    fn test_only_simple() {
        let minimum_required = ["a"];

        let mut table = toml::Table::new();
        table.insert("a".to_string(), toml::Value::Integer(1));
        table.insert("d".to_string(), toml::Value::Integer(1));

        let user_config = UserConfiguration {
            name: "Testing".to_string(),
            config: Some(table),
        };

        assert_eq!(user_config.only(&minimum_required), ["d".to_string()])
    }

    #[test]
    fn test_only_none() {
        let minimum_required = ["a", "b"];

        let mut table = toml::Table::new();
        table.insert("a".to_string(), toml::Value::Integer(1));
        table.insert("b".to_string(), toml::Value::Integer(1));

        let user_config = UserConfiguration {
            name: "Testing".to_string(),
            config: Some(table),
        };

        assert_eq!(user_config.only(&minimum_required).len(), 0)
    }

    #[test]
    fn test_only_all() {
        let minimum_required = ["a", "b"];

        let mut table = toml::Table::new();
        table.insert("c".to_string(), toml::Value::Integer(1));
        table.insert("d".to_string(), toml::Value::Integer(1));

        let user_config = UserConfiguration {
            name: "Testing".to_string(),
            config: Some(table),
        };

        assert_eq!(
            user_config.only(&minimum_required),
            ["c".to_string(), "d".to_string()]
        )
    }

    #[test]
    fn test_missing_simple() {
        let required = ["a", "b"];

        let mut table = toml::Table::new();
        table.insert("a".to_string(), toml::Value::Integer(1));
        table.insert("d".to_string(), toml::Value::Integer(1));

        let user_config = UserConfiguration {
            name: "Testing".to_string(),
            config: Some(table),
        };

        assert_eq!(user_config.missing(&required), ["b".to_string()])
    }

    #[test]
    fn test_missing_none() {
        let required = ["a", "b"];

        let mut table = toml::Table::new();
        table.insert("a".to_string(), toml::Value::Integer(1));
        table.insert("b".to_string(), toml::Value::Integer(1));

        let user_config = UserConfiguration {
            name: "Testing".to_string(),
            config: Some(table),
        };

        assert_eq!(user_config.missing(&required).len(), 0)
    }

    #[test]
    fn test_missing_all() {
        let required = ["a", "b"];

        let mut table = toml::Table::new();
        table.insert("c".to_string(), toml::Value::Integer(1));
        table.insert("d".to_string(), toml::Value::Integer(1));

        let user_config = UserConfiguration {
            name: "Testing".to_string(),
            config: Some(table),
        };

        assert_eq!(
            user_config.missing(&required),
            ["a".to_string(), "b".to_string()]
        )
    }
}
