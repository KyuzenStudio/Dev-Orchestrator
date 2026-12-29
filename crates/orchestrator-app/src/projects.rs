use crate::{
    config::{FILE, Project},
    error::{Error, Result},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fmt::Write as _,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub root: PathBuf,
    pub name: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trusted_sha256: Option<String>,
}

#[derive(Clone)]
pub enum ProjectChange {
    Pin(bool),
    MoveTo(PathBuf),
}

impl Entry {
    pub fn trusted(&self) -> bool {
        self.trusted_sha256.is_some()
    }
}

fn fingerprint(project: &Project, text: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(project.root.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(text.as_bytes());
    for service in &project.services {
        hash.update([0]);
        hash.update(service.cwd.as_deref().unwrap_or_default().as_bytes());
    }
    let mut digest = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(digest, "{byte:02x}").unwrap();
    }
    digest
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupPage {
    #[default]
    Welcome,
    LastProject,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseMode {
    #[default]
    Ask,
    Tray,
    Exit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub close: CloseMode,
    pub notifications: bool,
    pub resources: bool,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Registry {
    #[serde(default)]
    pub preferences: Preferences,
    #[serde(default)]
    pub startup_page: StartupPage,
    #[serde(default)]
    last_project: Option<PathBuf>,
    pub projects: Vec<Entry>,
    #[serde(skip)]
    file: PathBuf,
    #[serde(skip)]
    previous: Option<String>,
}

fn storage<Source>(_: Source) -> Error {
    Error::new(
        "Storage",
        "Could not access the project files. Check folder permissions and available disk space, then try again.",
    )
}

fn replace(path: &Path, previous: Option<&str>, text: &str) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::invalid("Missing parent directory"))?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(storage)?;
    temporary.write_all(text.as_bytes()).map_err(storage)?;
    temporary.as_file().sync_all().map_err(storage)?;
    if let Some(original) = previous {
        let metadata = fs::symlink_metadata(path).map_err(storage)?;
        if !metadata.is_file()
            || metadata.len() != original.len() as u64
            || fs::read(path).map_err(storage)? != original.as_bytes()
        {
            return Err(Error::state(
                "File changed externally or is a link. Reload before saving.",
            ));
        }
        temporary.persist(path).map_err(storage)?;
    } else {
        temporary.persist_noclobber(path).map_err(storage)?;
    }
    Ok(())
}

impl Registry {
    pub fn load(directory: PathBuf) -> Result<Self> {
        fs::create_dir_all(&directory).map_err(storage)?;
        let file = directory.join("projects.toml");
        let mut registry = if file.try_exists().map_err(storage)? {
            let text = fs::read_to_string(&file).map_err(storage)?;
            let mut parsed: Self = toml::from_str(&text).map_err(|_| {
                Error::invalid(format!(
                    "The saved project list is unreadable. Check the TOML in {} before opening the app again.",
                    file.display()
                ))
            })?;
            parsed.previous = Some(text);
            parsed
        } else {
            Self::default()
        };
        registry.file = file;
        registry.projects.sort_by_key(|entry| !entry.pinned);
        Ok(registry)
    }

    pub fn startup_project(&self) -> Option<PathBuf> {
        if self.startup_page == StartupPage::Welcome {
            return None;
        }
        let root = self.last_project.as_ref()?;
        self.projects
            .iter()
            .find(|entry| entry.root == *root)
            .map(|entry| entry.root.clone())
    }

    pub fn set_startup_page(&mut self, page: StartupPage) -> Result<()> {
        self.persist(self.projects.clone(), page, self.last_project.clone())
    }

    pub fn register(&mut self, project: &Project, text: &str, approve: bool) -> Result<Entry> {
        let digest = fingerprint(project, text);
        let existing = self
            .projects
            .iter()
            .find(|entry| entry.root == project.root);
        let trusted =
            approve || existing.and_then(|entry| entry.trusted_sha256.as_ref()) == Some(&digest);
        let entry = Entry {
            root: project.root.clone(),
            name: project.name.clone(),
            pinned: existing.is_some_and(|entry| entry.pinned),
            trusted_sha256: trusted.then_some(digest),
        };
        let mut projects = self.projects.clone();
        if let Some(current) = projects.iter_mut().find(|item| item.root == project.root) {
            *current = entry.clone();
        } else {
            let first_unpinned = projects.partition_point(|item| item.pinned);
            projects.insert(first_unpinned, entry.clone());
        }
        self.persist(projects, self.startup_page, Some(project.root.clone()))?;
        Ok(entry)
    }

    pub fn remove(&mut self, root: &Path) -> Result<()> {
        let mut projects = self.projects.clone();
        projects.retain(|entry| entry.root != root);
        let last = self.last_project.clone().filter(|path| path != root);
        self.persist(projects, self.startup_page, last)
    }

    pub fn arrange(&mut self, root: &Path, change: ProjectChange) -> Result<()> {
        let position = |path: &Path| {
            self.projects
                .iter()
                .position(|entry| entry.root == path)
                .ok_or_else(|| Error::state("This project is no longer on the list."))
        };
        let source = position(root)?;
        let mut projects = self.projects.clone();
        let mut entry = projects.remove(source);
        let destination = match change {
            ProjectChange::Pin(pinned) => {
                if entry.pinned == pinned {
                    return Ok(());
                }
                entry.pinned = pinned;
                projects.partition_point(|item| item.pinned)
            }
            ProjectChange::MoveTo(target) => {
                let index = position(&target)?;
                if self.projects[index].pinned != entry.pinned {
                    return Err(Error::state(
                        "Use Pin or Unpin to move between project groups.",
                    ));
                }
                index
            }
        };
        projects.insert(destination, entry);
        self.persist(projects, self.startup_page, self.last_project.clone())
    }

    pub fn set_preferences(&mut self, preferences: Preferences) -> Result<()> {
        let previous = self.preferences;
        self.preferences = preferences;
        let result = toml::to_string(self).map_err(storage).and_then(|text| {
            replace(&self.file, self.previous.as_deref(), &text)?;
            self.previous = Some(text);
            Ok(())
        });
        if result.is_err() {
            self.preferences = previous;
        }
        result
    }

    fn persist(
        &mut self,
        projects: Vec<Entry>,
        startup_page: StartupPage,
        last_project: Option<PathBuf>,
    ) -> Result<()> {
        if projects == self.projects
            && startup_page == self.startup_page
            && last_project == self.last_project
        {
            return Ok(());
        }
        let next = Self {
            preferences: self.preferences,
            projects,
            startup_page,
            last_project,
            ..Self::default()
        };
        let text =
            toml::to_string(&next).map_err(|_| Error::invalid("Project path must be Unicode."))?;
        replace(&self.file, self.previous.as_deref(), &text)?;
        self.projects = next.projects;
        self.startup_page = next.startup_page;
        self.last_project = next.last_project;
        self.previous = Some(text);
        Ok(())
    }
}

#[derive(Clone)]
pub struct Draft {
    pub root: PathBuf,
    original: Option<String>,
}

impl Draft {
    pub fn read(path: &Path, create: bool) -> Result<Self> {
        if !create {
            let (root, original) = Project::read(path)?;
            return Ok(Self {
                root,
                original: Some(original),
            });
        }
        let root = dunce::canonicalize(path).map_err(storage)?;
        if !root.is_dir() || root.join(FILE).try_exists().map_err(storage)? {
            return Err(Error::state(
                "Select a directory without dev-orchestrator.toml, or open the existing project.",
            ));
        }
        Ok(Self {
            root,
            original: None,
        })
    }

    pub fn text(&self) -> String {
        self.original.clone().unwrap_or_else(|| {
            let name = self.root.file_name().unwrap_or_default().to_string_lossy();
            crate::config::FormDocument::empty(&name)
        })
    }

    pub fn parse(&self, text: &str) -> Result<Project> {
        Project::parse(self.root.clone(), text)
    }

    pub(crate) fn save(&mut self, text: String) -> Result<Project> {
        let project = self.parse(&text)?;
        replace(&self.root.join(FILE), self.original.as_deref(), &text)?;
        self.original = Some(text);
        Ok(project)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn create_validate_save_and_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let mut draft = Draft::read(dir.path(), true).unwrap();
        let text = draft.text().replace(
            "services = []",
            "[[services]]\nid='app'\nname='Application'\nprogram='app'",
        );
        let path = dir.path().join(FILE);
        assert!(draft.save(draft.text()).is_err());
        assert!(!path.exists());
        draft.save(text.clone()).unwrap();
        assert!(Draft::read(dir.path(), true).is_err());
        draft.save(format!("{text}# user comment\n")).unwrap();
        fs::write(&path, "externally edited").unwrap();
        assert!(draft.save(text).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "externally edited");
    }
}
