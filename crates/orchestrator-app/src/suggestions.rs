use crate::{
    config::Service,
    error::{Error, Result},
};
use std::{fs, io::Read, os::windows::fs::MetadataExt, path::Path};

fn preset(id: &str, name: &str, program: &str, args: &[&str]) -> Service {
    Service {
        id: id.into(),
        name: name.into(),
        program: program.into(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        ..Service::default()
    }
}

pub fn templates() -> Vec<Service> {
    vec![
        preset("api", "ASP.NET Core", "dotnet", &["run"]),
        preset("web", "Next.js", "bun", &["run", "dev"]),
        preset("laravel", "Laravel", "php", &["artisan", "serve"]),
        preset("rust", "Rust", "cargo", &["run"]),
        preset("go", "Go", "go", &["run", "."]),
        preset("python", "Python", "python", &["main.py"]),
        Service {
            task: true,
            ..preset("test", "Rust tests", "cargo", &["test"])
        },
    ]
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.file_attributes() & 0x400 == 0)
}
fn json(path: &Path) -> Option<serde_json::Value> {
    if !regular(path) {
        return None;
    }
    let mut data = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(131073)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() <= 131072)
        .then(|| serde_json::from_slice(&data).ok())
        .flatten()
}

pub(crate) fn detect(root: &Path) -> Result<Vec<Service>> {
    let mut output = Vec::new();
    let mut folders = std::collections::VecDeque::from([(root.to_owned(), 0)]);
    let mut budget = 2048;
    while let Some((folder, depth)) = folders.pop_front() {
        if budget == 0 || output.len() >= 32 {
            break;
        }
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(_) if depth > 0 => continue,
            Err(_) => return Err(Error::state("Cannot read this project folder.")),
        };
        let mut files = std::collections::BTreeSet::new();
        for entry in entries.take(budget) {
            budget -= 1;
            let Ok(entry) = entry else {
                continue;
            };
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.file_attributes() & 0x400 != 0 {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if meta.is_dir()
                && depth < 3
                && !name.starts_with('.')
                && !matches!(
                    name.as_str(),
                    "target" | "vendor" | "node_modules" | "dist" | "obj" | "bin" | "build"
                )
            {
                folders.push_back((entry.path(), depth + 1));
            } else if meta.is_file() {
                files.insert(name);
            }
        }
        let mut add = |mut service: Service| {
            if output.len() >= 32 {
                return;
            }
            if depth != 0 {
                service.cwd = Some(
                    folder
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            output.push(service);
        };
        if files.contains("package.json")
            || files.contains("bun.lock")
            || files.contains("bun.lockb")
        {
            let package = json(&folder.join("package.json")).unwrap_or_default();
            let script =
                if package["scripts"]["dev"].is_null() && package["scripts"]["start"].is_string() {
                    "start"
                } else {
                    "dev"
                };
            let name = if package["dependencies"]["next"].is_string() {
                "Next.js"
            } else {
                "Bun web app"
            };
            add(preset("web", name, "bun", &["run", script]));
        }
        if files.contains("Cargo.toml") {
            add(preset("rust", "Rust", "cargo", &["run"]));
        }
        if files.contains("go.mod") {
            add(preset("go", "Go", "go", &["run", "."]));
        }
        if files.contains("pyproject.toml") {
            add(preset("python", "Python", "python", &["main.py"]));
        }
        if files.contains("artisan") {
            add(preset("laravel", "Laravel", "php", &["artisan", "serve"]));
        }
        let properties = folder.join("Properties");
        let settings = if fs::symlink_metadata(&properties)
            .is_ok_and(|meta| meta.is_dir() && meta.file_attributes() & 0x400 == 0)
        {
            json(&properties.join("launchSettings.json"))
        } else {
            None
        };
        let mut projects = files
            .iter()
            .filter(|file| file.ends_with(".csproj"))
            .map(String::as_str)
            .collect::<Vec<_>>();
        if projects.is_empty() && settings.is_some() {
            projects.push(".");
        }
        for project in projects {
            let mut service = preset(
                "api",
                "ASP.NET Core",
                "dotnet",
                &["run", "--project", project],
            );
            if let Some(settings) = &settings
                && let Some(profiles) = settings["profiles"].as_object()
                && let Some((name, profile)) = profiles
                    .iter()
                    .find(|(_, profile)| profile["commandName"] == "Project")
            {
                service
                    .args
                    .extend(["--launch-profile".into(), name.to_string()]);
                service.endpoint = profile["applicationUrl"]
                    .as_str()
                    .and_then(|urls| urls.split(';').find_map(orchestrator_core::Endpoint::parse));
            }
            add(service);
        }
    }
    Ok(output)
}

#[test]
fn suggestions_are_bounded_no_script_is_run() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path();
    fs::create_dir(path.join("Properties")).unwrap();
    fs::write(path.join("Properties/launchSettings.json"),r#"{"profiles":{"http":{"commandName":"Project","applicationUrl":"http://localhost:5200"}}}"#).unwrap();
    for file in [
        "go.mod",
        "sample.csproj",
        "pyproject.toml",
        "Cargo.toml",
        "bun.lock",
    ] {
        fs::write(path.join(file), []).unwrap();
    }
    fs::write(
        path.join("package.json"),
        r#"{"scripts":{"start":"not-executed"}}"#,
    )
    .unwrap();
    let items = detect(path).unwrap();
    assert_eq!(items.len(), 5);
    assert_eq!(items[0].args, ["run", "start"]);
    let api = &items[4];
    assert_eq!(
        api.args,
        [
            "run",
            "--project",
            "sample.csproj",
            "--launch-profile",
            "http"
        ]
    );
    assert_eq!(api.endpoint.as_ref().unwrap().address(), "localhost:5200");
    assert!(templates().iter().any(|service| service.task));
}
