use super::{Config, MAX_BYTES, SIZE_LIMIT, Service, parse_error, valid_id};
use crate::error::{Error, Result};
use toml_edit::{
    Array, ArrayOfTables, DocumentMut, InlineTable, Item, Table, TableLike, Value, value,
};

pub struct FormDocument {
    source: String,
    pub name: String,
    pub services: Vec<Service>,
}

fn unsupported() -> Error {
    Error::invalid(
        "This configuration needs the TOML editor. Check the service sections before switching to the form.",
    )
}

fn set(table: &mut dyn TableLike, key: &str, next: impl Into<Value>) {
    let mut next = next.into();
    if let Some(previous) = table.get_mut(key).and_then(Item::as_value_mut) {
        *next.decor_mut() = previous.decor().clone();
        *previous = next;
    } else {
        table.insert(key, value(next));
    }
}

fn array(items: &[String]) -> Array {
    items.iter().map(String::as_str).collect()
}

fn patch(table: &mut dyn TableLike, old: &Service, new: &Service) -> Result<()> {
    if old.task != new.task {
        set(table, "task", new.task);
    }
    if old.restart_limit != new.restart_limit {
        set(table, "restart_limit", i64::from(new.restart_limit));
    }
    for (key, before, after) in [
        ("id", &old.id, &new.id),
        ("name", &old.name, &new.name),
        ("program", &old.program, &new.program),
    ] {
        if before != after {
            set(table, key, after.as_str());
        }
    }
    for (key, before, after) in [
        (
            "description",
            old.description.clone(),
            new.description.clone(),
        ),
        ("cwd", old.cwd.clone(), new.cwd.clone()),
        ("readiness", old.readiness.clone(), new.readiness.clone()),
        (
            "endpoint",
            old.endpoint.clone().map(String::from),
            new.endpoint.clone().map(String::from),
        ),
    ] {
        if before != after {
            if let Some(text) = after {
                set(table, key, text);
            } else {
                table.remove(key);
            }
        }
    }
    for (key, before, after) in [
        ("args", &old.args, &new.args),
        ("profiles", &old.profiles, &new.profiles),
        ("depends_on", &old.depends_on, &new.depends_on),
    ] {
        if before != after {
            set(table, key, array(after));
        }
    }
    for (key, before, after) in [
        (
            "startup_timeout_ms",
            old.startup_timeout_ms,
            new.startup_timeout_ms,
        ),
        (
            "shutdown_timeout_ms",
            old.shutdown_timeout_ms,
            new.shutdown_timeout_ms,
        ),
    ] {
        if before != after {
            match after {
                Some(ms @ 1..=300_000) => set(table, key, ms as i64),
                Some(_) => {
                    return Err(Error::invalid(
                        "Timeouts must be between 1 and 300000 milliseconds.",
                    ));
                }
                None => {
                    table.remove(key);
                }
            }
        }
    }
    if old.env != new.env {
        if !table.contains_key("env") {
            set(table, "env", InlineTable::new());
        }
        let env = table
            .get_mut("env")
            .and_then(Item::as_table_like_mut)
            .ok_or_else(unsupported)?;
        for key in old.env.keys().filter(|key| !new.env.contains_key(*key)) {
            env.remove(key);
        }
        for (key, text) in &new.env {
            if old.env.get(key) != Some(text) {
                set(env, key, text.as_str());
            }
        }
    }
    Ok(())
}

impl FormDocument {
    pub fn empty(name: &str) -> String {
        let mut source = DocumentMut::new();
        source["version"] = value(1);
        source["name"] = value(name);
        source["services"] = value(Array::new());
        source.to_string()
    }

    pub fn read(text: &str) -> Result<Self> {
        if text.len() > MAX_BYTES {
            return Err(Error::invalid(SIZE_LIMIT));
        }
        let config: Config = toml::from_str(text).map_err(|error| parse_error(text, error))?;
        if config.version != 1 || config.services.len() > 64 || config.name.contains(['\n', '\r']) {
            return Err(unsupported());
        }
        Ok(Self {
            source: text.to_owned(),
            name: config.name,
            services: config.services,
        })
    }

    pub fn duplicate_service(&self, index: usize) -> Result<Service> {
        if self.services.len() >= 64 {
            return Err(Error::invalid("A project can have up to 64 services."));
        }
        let original = self
            .services
            .get(index)
            .ok_or_else(|| Error::state("Service not found."))?;
        if !valid_id(&original.id) {
            return Err(Error::invalid(
                "Fix the service ID before duplicating this service.",
            ));
        }
        let mut number = 1;
        loop {
            let (suffix, label) = if number == 1 {
                ("-copy".to_owned(), "(copy)".to_owned())
            } else {
                (format!("-copy-{number}"), format!("(copy {number})"))
            };
            let prefix = &original.id[..original.id.len().min(64 - suffix.len())];
            let id = format!("{prefix}{suffix}");
            let name = format!("{} {label}", original.name);
            if !self
                .services
                .iter()
                .any(|item| item.id == id || item.name == name)
            {
                return Ok(Service {
                    id,
                    name,
                    ..original.clone()
                });
            }
            number += 1;
        }
    }

    pub fn render(&self, name: &str, edit: Option<(Option<usize>, &Service)>) -> Result<String> {
        if name == self.name && edit.is_none() {
            return Ok(self.source.clone());
        }
        let mut source: DocumentMut = self.source.parse().map_err(|_| unsupported())?;
        if name != self.name {
            set(source.as_table_mut(), "name", name);
        }
        let Some((index, service)) = edit else {
            return Ok(source.to_string());
        };
        if !valid_id(&service.id) {
            return Err(Error::invalid(
                "Enter a service ID using 1–64 letters (A–Z), digits, dots, underscores or hyphens.",
            ));
        }
        if self
            .services
            .iter()
            .enumerate()
            .any(|(position, other)| Some(position) != index && other.id == service.id)
        {
            return Err(Error::invalid(
                "This service ID is already in use. Choose a different ID.",
            ));
        }
        service.validate_env()?;
        if index.is_none() && source["services"].as_array().is_some_and(Array::is_empty) {
            source.remove("services");
            source["services"] = Item::ArrayOfTables(ArrayOfTables::new());
        }
        let items = &mut source["services"];
        if let Some(index) = index {
            let old = self.services.get(index).ok_or_else(unsupported)?;
            let table = items
                .get_mut(index)
                .and_then(Item::as_table_like_mut)
                .ok_or_else(unsupported)?;
            patch(table, old, service)?;
            if old.id != service.id {
                for (position, other) in self.services.iter().enumerate() {
                    if position == index || !other.depends_on.contains(&old.id) {
                        continue;
                    }
                    let deps = items[position]["depends_on"]
                        .as_array_mut()
                        .ok_or_else(unsupported)?;
                    for (slot, id) in other.depends_on.iter().enumerate() {
                        if id == &old.id {
                            deps.replace(slot, service.id.as_str());
                        }
                    }
                }
            }
        } else {
            let mut table = Table::new();
            patch(&mut table, &Service::default(), service)?;
            if let Some(tables) = items.as_array_of_tables_mut() {
                tables.push(table);
            } else {
                items
                    .as_array_mut()
                    .ok_or_else(unsupported)?
                    .push(table.into_inline_table());
            }
        }
        Ok(source.to_string())
    }
}
