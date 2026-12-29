mod diagnostics;
mod form;
use crate::error::{Error, Result};
use diagnostics::Issue;
pub use diagnostics::{Diagnostic, analyze};
pub use form::FormDocument;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

pub const FILE: &str = "dev-orchestrator.toml";
const MAX_BYTES: usize = 256 * 1024;
const SIZE_LIMIT: &str = "Reduce the configuration file to 256 KiB or less.";
const PROGRAM_REQUIRED: &str = r#"Choose a program to run. Enter a command name or .exe path, for example program = "dotnet"."#;

fn parse_error(text: &str, error: toml::de::Error) -> Error {
    let offset = error.span().map_or(0, |span| span.start.min(text.len()));
    let line = 1 + text.as_bytes()[..offset]
        .iter()
        .filter(|byte| **byte == b'\n')
        .count();
    let message = error.message();
    let hint = if message.starts_with(crate::Endpoint::INVALID) {
        r#"Set endpoint to a host and port, for example endpoint = "http://localhost:3000". Use a port from 1 to 65535."#
    } else if message.starts_with("missing field") {
        match message.split('`').nth(1) {
            Some("version") => "Add version = 1 at the top of the file.",
            Some("name") => r#"Add a name to this section, for example name = "My app"."#,
            Some("services") => "Add a [[services]] section with id, name and program.",
            Some("id") => r#"Add a unique service id, for example id = "backend"."#,
            Some("program") => PROGRAM_REQUIRED,
            _ => "Check this section for missing settings.",
        }
    } else if message.starts_with("unknown field") {
        "This setting is not recognized here. Check its spelling and section."
    } else if message.starts_with("duplicate") {
        "This setting or section appears twice. Keep only one copy."
    } else if message.starts_with("invalid escape") {
        r#"Check the backslashes in this value. For Windows paths, use single quotes, for example cwd = 'C:\Projects'."#
    } else if message.starts_with("invalid type") || message.starts_with("invalid value") {
        let key = text
            .lines()
            .nth(line - 1)
            .and_then(|line| line.split_once('='))
            .map(|(key, _)| key.trim());
        match key {
            Some("args") => r#"List each argument separately, for example args = ["run", "dev"]."#,
            Some("depends_on") => {
                r#"Use a list of service IDs, for example depends_on = ["backend"]."#
            }
            Some("startup_timeout_ms" | "shutdown_timeout_ms") => {
                "Use a whole number of milliseconds without quotes, for example 5000."
            }
            Some("version") => "Use version = 1 without quotes.",
            Some("program") => PROGRAM_REQUIRED,
            _ => "Check the value type. Put quotes around text, including environment values.",
        }
    } else {
        "Check the TOML syntax near this line. Look for a missing quote, equals sign or closing bracket."
    };
    Error::new("ConfigParse", format!("Line {line}: {hint}"))
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Metadata {}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Config {
    version: u32,
    name: String,
    project: Option<Metadata>,
    services: Vec<Service>,
}

#[derive(Clone, Default, Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub id: String,
    pub name: String,
    pub endpoint: Option<crate::Endpoint>,
    pub readiness: Option<String>,
    #[serde(default)]
    pub profiles: Vec<String>,
    #[serde(default)]
    pub task: bool,
    #[serde(default)]
    pub restart_limit: u8,
    pub description: Option<String>,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    pub startup_timeout_ms: Option<u64>,
    pub shutdown_timeout_ms: Option<u64>,
}

#[derive(Clone)]
pub struct Project {
    pub root: PathBuf,
    pub name: String,
    pub services: Vec<Service>,
    pub levels: Vec<Vec<usize>>,
}

fn path_from(root: &Path, field: &str, value: &str) -> Result<PathBuf> {
    let path = Path::new(value);
    if value.trim().is_empty()
        || value.contains('\0')
        || (!path.is_absolute() && (path.has_root() || value.contains(':')))
    {
        return Err(Error::invalid(format!(
            "Set {field} to a full Windows path or a path relative to the project folder."
        )));
    }
    Ok(root.join(path))
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

pub fn local_addresses(address: &str) -> Vec<std::net::SocketAddr> {
    if let Some(port) = address
        .strip_prefix("localhost:")
        .and_then(|value| value.parse::<u16>().ok())
    {
        return vec![
            (std::net::Ipv4Addr::LOCALHOST, port).into(),
            (std::net::Ipv6Addr::LOCALHOST, port).into(),
        ];
    }
    address
        .parse::<std::net::SocketAddr>()
        .ok()
        .filter(|addr| addr.ip().is_loopback())
        .into_iter()
        .collect()
}

pub fn probe_address(check: &str) -> Option<&str> {
    let (kind, rest) = check.split_once("://")?;
    let address = rest.split('/').next()?;
    let endpoint = crate::Endpoint::parse(address)?;
    (matches!(kind, "tcp" | "http" | "https")
        && (kind != "tcp" || rest == address)
        && !rest.contains(['@', '\\', '?', '#'])
        && !rest.chars().any(char::is_whitespace)
        && address == endpoint.address()
        && !local_addresses(address).is_empty())
    .then_some(address)
}

impl Service {
    fn validate(&mut self, root: &Path, mut report: impl FnMut(&'static str, Error)) {
        let mut names = HashSet::new();
        if self.profiles.len() > 32
            || self.profiles.iter().any(|name| {
                name.is_empty()
                    || name.len() > 64
                    || name.trim() != name
                    || name.contains(',')
                    || name.chars().any(char::is_control)
                    || !names.insert(name)
            })
        {
            report(
                "profiles",
                Error::invalid(
                    "Enter up to 32 distinct profile names, each 1–64 bytes, without commas or surrounding spaces.",
                ),
            );
        }
        if self.restart_limit > 10 {
            report(
                "restart_limit",
                Error::invalid("Choose 0–10 restart attempts. Use 0 to disable recovery."),
            );
        }
        if self.task
            && (self.restart_limit != 0 || self.readiness.is_some() || !self.profiles.is_empty())
        {
            report(
                "task",
                Error::invalid(
                    "Quick tasks run manually. Remove profiles, readiness checks and automatic retries.",
                ),
            );
        }
        if let Some(check) = &self.readiness
            && (check.len() > 512
                || check.chars().any(char::is_control)
                || (probe_address(check).is_none()
                    && !check
                        .strip_prefix("log:")
                        .is_some_and(|text| !text.trim().is_empty())))
        {
            report(
                "readiness",
                Error::invalid(
                    "Use a local check such as http://localhost:3000/health, tcp://127.0.0.1:6379 or log:Listening.",
                ),
            );
        }
        if self.name.trim().is_empty() || self.name.chars().any(char::is_control) {
            report(
                "name",
                Error::invalid("Enter a service name on a single line."),
            );
        }
        for (field, value) in [
            ("startup_timeout_ms", self.startup_timeout_ms),
            ("shutdown_timeout_ms", self.shutdown_timeout_ms),
        ] {
            if matches!(value, Some(0 | 300_001..)) {
                report(
                    field,
                    Error::invalid(format!(
                        "Set {field} to a value between 1 and 300000 milliseconds, for example 5000."
                    )),
                );
            }
        }
        if let Err(error) = self.validate_env() {
            report("env", error);
        }
        if self.args.iter().any(|arg| arg.contains('\0')) {
            report(
                "args",
                Error::invalid("Remove the null character from args."),
            );
        }
        if let Err(error) = self.resolve_cwd(root) {
            report("cwd", error);
        }
        if let Err(error) = self.resolve_program(root) {
            report("program", error);
        }
    }

    fn validate_env(&self) -> Result<()> {
        let mut keys = HashSet::new();
        for (key, value) in &self.env {
            if key.trim().is_empty() || key.contains(['=', '\0']) {
                return Err(Error::invalid(
                    "In [services.env], give each variable a name without '=' or null characters.",
                ));
            }
            if !keys.insert(key.to_uppercase()) {
                return Err(Error::invalid(
                    "Remove the repeated variable in [services.env]. Windows treats uppercase and lowercase names as the same.",
                ));
            }
            if value.contains('\0') {
                return Err(Error::invalid(
                    "Remove the null character from the value in [services.env].",
                ));
            }
        }
        Ok(())
    }

    fn resolve_cwd(&mut self, root: &Path) -> Result<()> {
        let cwd = path_from(root, "cwd", self.cwd.as_deref().unwrap_or("."))?;
        let cwd = dunce::canonicalize(&cwd)
            .ok()
            .filter(|path| path.is_dir())
            .ok_or_else(|| {
                Error::new(
                    "WorkingDirectoryNotFound",
                    r#"The folder in cwd is missing or inaccessible. Check the path or use cwd = "." for the project folder."#,
                )
            })?;
        self.cwd = Some(cwd.to_string_lossy().into_owned());
        Ok(())
    }

    fn resolve_program(&mut self, root: &Path) -> Result<()> {
        if self.program.trim().is_empty() {
            return Err(Error::invalid(
                r#"The program field is empty. Enter a command name or .exe path, for example program = "dotnet"."#,
            ));
        }
        if self.program.ends_with(['.', ' ', '/', '\\'])
            || self.program.contains(['\0', '"', '*', '?', '<', '>', '|'])
        {
            return Err(Error::invalid(
                r#"Set program to an executable name or path, for example program = "bun". Put command options in args."#,
            ));
        }
        let path = Path::new(&self.program);
        if path
            .extension()
            .is_some_and(|ext| !ext.eq_ignore_ascii_case("exe"))
        {
            return Err(Error::invalid(
                "Set program to a Windows .exe file, not a script. Put any script name and options in args.",
            ));
        }
        if self.program.contains(['/', '\\', ':']) {
            let mut path = path_from(root, "program", &self.program)?;
            if path.extension().is_none() {
                path.set_extension("exe");
            }
            if !path.is_file() {
                return Err(Error::new(
                    "ExecutableNotFound",
                    "The file in program could not be found. Check the path to the .exe file.",
                ));
            }
            self.program = std::path::absolute(path)
                .map_err(|_| Error::invalid("Use a full Windows path for program."))?
                .to_string_lossy()
                .into_owned();
        }
        Ok(())
    }
}

impl Project {
    pub fn selection(&self, action: crate::Action, target: Option<&str>) -> Result<HashSet<usize>> {
        let mut selected = self
            .services
            .iter()
            .enumerate()
            .filter(|(_, service)| match (action, target) {
                (crate::Action::Profile, Some(name)) => {
                    service.profiles.iter().any(|profile| profile == name)
                }
                (crate::Action::Profile, None) => false,
                (_, Some(id)) => service.id == id,
                (_, None) => !service.task,
            })
            .map(|(index, _)| index)
            .collect::<HashSet<_>>();
        if selected.is_empty() {
            return Err(Error::state("Choose an existing service or run profile."));
        }
        for &index in self.levels.iter().rev().flatten() {
            if selected.contains(&index) {
                for dep in &self.services[index].depends_on {
                    selected.insert(
                        self.services
                            .iter()
                            .position(|item| item.id == *dep)
                            .unwrap(),
                    );
                }
            }
        }
        Ok(selected)
    }
    pub fn load(path: &Path) -> Result<Self> {
        let (root, text) = Self::read(path)?;
        Self::parse(root, &text)
    }

    pub fn read(path: &Path) -> Result<(PathBuf, String)> {
        let root = if path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(FILE))
        {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        let root = dunce::canonicalize(root).map_err(|_| {
            Error::new(
                "ConfigNotFound",
                "This project folder is unavailable. Choose a folder you can open.",
            )
        })?;
        let mut text = String::new();
        File::open(root.join(FILE))
            .map_err(|_| {
                Error::new(
                    "ConfigNotFound",
                    format!("Could not open {FILE}. Check that the file exists in the selected folder and you have permission to read it."),
                )
            })?
            .take((MAX_BYTES + 1) as u64)
            .read_to_string(&mut text)
            .map_err(|_| Error::new("ConfigParse", "Could not read the configuration. Check that the file is readable and saved as UTF-8."))?;
        if text.len() > MAX_BYTES {
            return Err(Error::invalid(SIZE_LIMIT));
        }
        Ok((root, text))
    }

    pub fn parse(root: PathBuf, text: &str) -> Result<Self> {
        if text.len() > MAX_BYTES {
            return Err(Error::invalid(SIZE_LIMIT));
        }
        let config = toml::from_str(text).map_err(|error| parse_error(text, error))?;
        Self::validate(root, config).map_err(|mut issues| issues.swap_remove(0).error)
    }

    fn validate(root: PathBuf, mut config: Config) -> std::result::Result<Self, Vec<Issue>> {
        let mut issues = Vec::new();
        let mut report = |service, field, error| {
            issues.push(Issue {
                service,
                field,
                error,
            })
        };
        if config.version != 1 {
            report(
                None,
                "version",
                Error::invalid(
                    "This app only supports version = 1. Check the version at the top of the file.",
                ),
            );
        }
        if config.name.trim().is_empty() || config.name.chars().any(char::is_control) {
            report(
                None,
                "name",
                Error::invalid("Enter a project name on a single line above [[services]]."),
            );
        }
        if !(1..=64).contains(&config.services.len()) {
            report(
                None,
                "services",
                Error::invalid("Use between 1 and 64 [[services]] sections."),
            );
        }
        if !issues.is_empty() {
            return Err(issues);
        }
        let mut ids = HashSet::new();
        for (index, service) in config.services.iter_mut().enumerate() {
            if !valid_id(&service.id) {
                issues.push(Issue { service: Some(index), field: "id", error: Error::invalid(format!(
                    "Service #{}: Set id to 1–64 characters using A–Z, a–z, numbers, dots, underscores or hyphens.", index + 1
                )) });
                continue;
            }
            let id = service.id.clone();
            service.validate(&root, |field, mut error| {
                error.message = format!("Service '{id}': {}", error.message);
                issues.push(Issue {
                    service: Some(index),
                    field,
                    error,
                });
            });
            if !ids.insert(id.clone()) {
                issues.push(Issue {
                    service: Some(index),
                    field: "id",
                    error: Error::invalid(format!(
                        "More than one service uses id '{id}'. Give each service a unique id."
                    )),
                });
            }
        }
        for (index, service) in config.services.iter().enumerate() {
            if !valid_id(&service.id) {
                continue;
            }
            let mut seen = HashSet::new();
            for dep in &service.depends_on {
                let message = if !ids.contains(dep) {
                    let missing = if valid_id(dep) {
                        format!("'{dep}'")
                    } else {
                        "an invalid service id".into()
                    };
                    format!(
                        "Service '{}': depends_on lists {missing}. Check the spelling or add the missing service.",
                        service.id
                    )
                } else if config
                    .services
                    .iter()
                    .any(|candidate| candidate.task && candidate.id == *dep)
                {
                    format!(
                        "Service '{}': '{dep}' is a quick task, not a long-running dependency.",
                        service.id
                    )
                } else if !seen.insert(dep) {
                    format!(
                        "Service '{}': remove the repeated entry '{dep}' from depends_on.",
                        service.id
                    )
                } else {
                    continue;
                };
                issues.push(Issue {
                    service: Some(index),
                    field: "depends_on",
                    error: Error::invalid(message),
                });
                break;
            }
        }
        if !issues.is_empty() {
            return Err(issues);
        }
        let mut levels = Vec::new();
        while !ids.is_empty() {
            let ready: Vec<_> = config
                .services
                .iter()
                .enumerate()
                .filter(|(_, service)| {
                    ids.contains(&service.id)
                        && service.depends_on.iter().all(|dep| !ids.contains(dep))
                })
                .map(|(index, _)| index)
                .collect();
            if ready.is_empty() {
                for (index, service) in config.services.iter().enumerate() {
                    if ids.contains(&service.id) {
                        issues.push(Issue {
                            service: Some(index), field: "depends_on",
                            error: Error::new("DependencyCycle", format!("A dependency loop blocks '{}'. Check depends_on and remove the circular reference.", service.id)),
                        });
                    }
                }
                return Err(issues);
            }
            for &index in &ready {
                ids.remove(&config.services[index].id);
            }
            levels.push(ready);
        }
        Ok(Self {
            root,
            name: config.name,
            services: config.services,
            levels,
        })
    }
}

#[cfg(test)]
mod tests;
