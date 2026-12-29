use crate::{
    error::{Error, Result},
    logs::Line,
    orchestration::Engine,
    projects::{Draft, Entry, Preferences, ProjectChange, Registry, StartupPage},
};
use orchestrator_core::{Action, Transition, config::Project};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering::SeqCst},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::Duration,
};

pub enum Request {
    KeepAndSwitch { session: u64, root: PathBuf },
    Preferences(Preferences),
    StartAnyway(u64, Action, Option<String>),
    Detect,
    SetStartupPage(StartupPage),
    Open(PathBuf),
    StopAndSwitch { session: u64, root: PathBuf },
    Create(PathBuf),
    Remove(PathBuf),
    Arrange(PathBuf, ProjectChange),
    Edit,
    Validate(String),
    Save(String),
    Control(u64, Action, Option<String>),
    Shutdown,
}

pub struct ServiceInfo {
    pub task: bool,
    pub readiness: Option<String>,
    pub restart_limit: u8,
    pub endpoint: Option<orchestrator_core::Endpoint>,
    pub shell: bool,
    pub name: String,
    pub id: String,
    pub description: String,
    pub program: String,
    pub args: Vec<String>,
    pub directory: String,
    pub env_keys: Vec<String>,
    pub dependencies: Vec<String>,
    pub level: usize,
}

pub struct Background {
    pub session: u64,
    pub root: PathBuf,
    pub name: String,
    pub services: Vec<String>,
    pub states: Vec<orchestrator_core::State>,
}

pub struct Dashboard {
    pub profiles: std::collections::BTreeMap<String, Vec<String>>,
    pub states: Vec<orchestrator_core::State>,
    pub background: Vec<Background>,
    pub session: u64,
    pub project: Entry,
    pub services: Vec<ServiceInfo>,
}

pub enum Response {
    Preferences(Preferences),
    Detected(Vec<crate::config::Service>),
    Conflict(Action, Option<String>, String),
    Loaded {
        preferences: Preferences,
        projects: Vec<Entry>,
        startup_page: StartupPage,
        restored: Result<Option<Dashboard>>,
    },
    StartupPageSaved(StartupPage),
    Projects(Vec<Entry>),
    Opened(Dashboard, Vec<Entry>),
    Removed(Vec<Entry>, bool),
    Editor(PathBuf, String, Option<Error>),
    Valid,
    Controlled(Action),
    Closed,
}

pub struct Output {
    pub session: u64,
    pub dropped: u64,
    pub lines: Vec<Line>,
}

pub struct Usage {
    pub pid: u32,
    pub cpu: f64,
    pub peak: usize,
    pub memory: Option<usize>,
}

pub struct Client {
    pub usage: Receiver<(u64, Vec<Option<Usage>>)>,
    cancel: std::sync::Arc<AtomicBool>,
    commands: SyncSender<Request>,
    pub replies: Receiver<Result<Response>>,
    pub changes: Receiver<Transition>,
    pub output: Receiver<Output>,
}

impl Client {
    pub fn connect(directory: PathBuf) -> Self {
        let (metrics, usage) = mpsc::sync_channel(1);
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (commands, requests) = mpsc::sync_channel(1);
        let (results, replies) = mpsc::channel();
        let (events, changes) = mpsc::channel();
        let (logs, output) = mpsc::sync_channel(2);
        thread::spawn(move || {
            let registry = match Registry::load(directory) {
                Ok(registry) => registry,
                Err(error) => {
                    let _ = results.send(Err(error));
                    return;
                }
            };
            let mut worker = Worker {
                engine: Engine::observed(events),
                registry,
                active: None,
                draft: None,
            };
            worker.engine.cancel = flag;
            worker
                .engine
                .monitor_usage
                .store(worker.registry.preferences.resources, SeqCst);
            if results.send(Ok(worker.load_workspace())).is_err() {
                return;
            }
            let done = AtomicBool::new(false);
            thread::scope(|scope| {
                let engine = &worker.engine;
                scope.spawn(|| monitor(engine, logs, metrics, &done));
                loop {
                    let request = match requests.recv_timeout(Duration::from_millis(150)) {
                        Ok(command) => command,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            for session in engine.sessions() {
                                session.recover();
                            }
                            continue;
                        }
                        Err(_) => break,
                    };
                    if matches!(request, Request::Shutdown) {
                        break;
                    }
                    let reply = dispatch(
                        engine,
                        &mut worker.registry,
                        &mut worker.active,
                        &mut worker.draft,
                        request,
                    );
                    engine.cancel.store(false, SeqCst);
                    if results.send(reply).is_err() {
                        break;
                    }
                }
                engine.shutdown();
                done.store(true, SeqCst);
            });
            let _ = results.send(Ok(Response::Closed));
        });
        Self {
            commands,
            usage,
            cancel,
            replies,
            changes,
            output,
        }
    }

    pub fn clear_cancel(&self) {
        self.cancel.store(false, SeqCst);
    }
    pub fn cancel_startup(&self) {
        self.cancel.store(true, SeqCst);
    }
    pub fn submit(&self, request: Request) -> Result<()> {
        if matches!(request, Request::Shutdown) {
            self.cancel_startup();
        }
        self.commands
            .try_send(request)
            .map_err(|_| Error::state("Application worker unavailable or busy."))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.cancel_startup();
    }
}

fn monitor(
    engine: &Engine,
    logs: SyncSender<Output>,
    metrics: SyncSender<(u64, Vec<Option<Usage>>)>,
    done: &AtomicBool,
) {
    let mut sample = std::time::Instant::now();
    while !done.load(SeqCst) {
        for session in engine.sessions() {
            session.states();
        }
        if let Some(session) = engine.current() {
            if engine.monitor_usage.load(SeqCst) && sample.elapsed() >= Duration::from_secs(1) {
                let _ = metrics.try_send((session.id, session.usage()));
                sample = std::time::Instant::now();
            }
            let mut last = session.output_cursor.lock().unwrap();
            let (cursor, dropped, lines) = session.logs.since(*last);
            if cursor != *last
                && logs
                    .try_send(Output {
                        session: session.id,
                        dropped,
                        lines,
                    })
                    .is_ok()
            {
                *last = cursor;
            }
        }
        thread::sleep(Duration::from_millis(80));
    }
}

struct Worker {
    engine: Engine,
    registry: Registry,
    active: Option<Draft>,
    draft: Option<Draft>,
}

impl Worker {
    fn load_workspace(&mut self) -> Response {
        let restored = self
            .registry
            .startup_project()
            .map(|path| {
                let source = Draft::read(&path, false)?;
                let project = source.parse(&source.text())?;
                activate(
                    &self.engine,
                    &mut self.registry,
                    &mut self.active,
                    &mut Some(source),
                    project,
                    false,
                )
            })
            .transpose();
        Response::Loaded {
            projects: self.registry.projects.clone(),
            startup_page: self.registry.startup_page,
            preferences: self.registry.preferences,
            restored,
        }
    }
}

fn dispatch(
    engine: &Engine,
    registry: &mut Registry,
    active: &mut Option<Draft>,
    draft: &mut Option<Draft>,
    request: Request,
) -> Result<Response> {
    let current = || {
        active
            .as_ref()
            .ok_or_else(|| Error::state("Choose a project first."))
    };
    let override_port = matches!(request, Request::StartAnyway(..));
    match request {
        Request::Preferences(preferences) => {
            registry.set_preferences(preferences)?;
            engine.monitor_usage.store(preferences.resources, SeqCst);
            return Ok(Response::Preferences(preferences));
        }
        Request::Detect => {
            let source = draft
                .as_ref()
                .ok_or_else(|| Error::state("Open the editor first."))?;
            return Ok(Response::Detected(crate::suggestions::detect(
                &source.root,
            )?));
        }
        Request::SetStartupPage(page) => {
            registry.set_startup_page(page)?;
            return Ok(Response::StartupPageSaved(page));
        }
        Request::Control(session, action, target)
        | Request::StartAnyway(session, action, target) => {
            if action != Action::Stop {
                let reviewed = engine
                    .current()
                    .filter(|active| active.id == session)
                    .ok_or_else(|| Error::state("Project changed. Review it again."))?;
                let text = reviewed.verified_text()?;
                if action == Action::Trust {
                    registry.register(&reviewed.project, &text, true)?;
                } else if !override_port && reviewed.trusted.load(SeqCst) {
                    let warnings = reviewed.conflicts(action, target.as_deref())?;
                    if !warnings.is_empty() {
                        return Ok(Response::Conflict(action, target, warnings));
                    }
                }
            }
            engine.control(session, action, target.as_deref())?;
            return Ok(Response::Controlled(action));
        }
        Request::Shutdown => return Err(Error::state("Closing")),
        Request::Arrange(root, change) => {
            registry.arrange(&root, change)?;
            return Ok(Response::Projects(registry.projects.clone()));
        }
        Request::KeepAndSwitch { session, root } => {
            if !engine
                .current()
                .is_some_and(|current| current.id == session)
                || current()?.root == root
                || !registry.projects.iter().any(|entry| entry.root == root)
            {
                return Err(Error::state("Choose another project from the sidebar."));
            }
            let (destination, project) = if let Some(other) = engine.background(&root) {
                (other.source.clone().unwrap(), other.project.clone())
            } else {
                let draft = Draft::read(&root, false)?;
                if draft.root != root {
                    return Err(Error::state("The destination folder moved. Open it again."));
                }
                let project = draft.parse(&draft.text())?;
                (draft, project)
            };
            let board = activate(
                engine,
                registry,
                active,
                &mut Some(destination),
                project,
                true,
            )?;
            return Ok(Response::Opened(board, registry.projects.clone()));
        }
        Request::StopAndSwitch { session, root } => {
            let target = registry
                .projects
                .iter()
                .find(|entry| entry.root == root)
                .ok_or_else(|| Error::state("The destination is no longer on the project list."))?;
            if current()?.root == root {
                return Err(Error::state("Choose another project from the sidebar."));
            }
            if let Some(other) = engine.background(&root) {
                engine.control(session, Action::Stop, None)?;
                let board = activate(
                    engine,
                    registry,
                    active,
                    &mut other.source.clone(),
                    other.project.clone(),
                    false,
                )?;
                return Ok(Response::Opened(board, registry.projects.clone()));
            }
            let explain = |error: Error| {
                Error::new(
                    error.code,
                    format!("Could not open '{}'. {}", target.name, error.message),
                )
            };
            let destination = Draft::read(&root, false).map_err(explain)?;
            if destination.root != root {
                return Err(Error::state(
                    "The project folder has moved. Open it again before switching.",
                ));
            }
            let text = destination.text();
            destination.parse(&text).map_err(explain)?;
            engine.control(session, Action::Stop, None)?;
            let (latest_root, latest_text) = Project::read(&root).map_err(explain)?;
            if latest_root != root || latest_text != text {
                return Err(Error::state(
                    "The destination changed while services stopped. Open it again to review the changes.",
                ));
            }
            let project = destination.parse(&latest_text).map_err(explain)?;
            *draft = Some(destination);
            let board = activate(engine, registry, active, draft, project, false)?;
            return Ok(Response::Opened(board, registry.projects.clone()));
        }
        _ if engine.active() => {
            return Err(Error::state(
                "Stop all services before changing projects or configuration.",
            ));
        }
        Request::Remove(root) => {
            if engine.background(&root).is_some() {
                return Err(Error::state(
                    "Switch to this project and stop its services before removing it.",
                ));
            }
            let clear = active.as_ref().is_some_and(|item| item.root == root);
            registry.remove(&root)?;
            if clear {
                engine.close_project()?;
                *active = None;
            }
            return Ok(Response::Removed(registry.projects.clone(), clear));
        }
        Request::Validate(text) => {
            draft
                .as_ref()
                .ok_or_else(|| Error::state("Open the editor first."))?
                .parse(&text)?;
            return Ok(Response::Valid);
        }
        Request::Edit => *draft = Some(current()?.clone()),
        Request::Create(path) => *draft = Some(Draft::read(&path, true)?),
        Request::Open(path) => {
            if let Some(other) = engine.background(&path) {
                let board = activate(
                    engine,
                    registry,
                    active,
                    &mut other.source.clone(),
                    other.project.clone(),
                    false,
                )?;
                return Ok(Response::Opened(board, registry.projects.clone()));
            }
            *draft = Some(Draft::read(&path, false)?);
            let source = draft.as_ref().unwrap();
            let text = source.text();
            match source.parse(&text) {
                Ok(project) => {
                    let board = activate(engine, registry, active, draft, project, false)?;
                    return Ok(Response::Opened(board, registry.projects.clone()));
                }
                Err(error) => return Ok(Response::Editor(source.root.clone(), text, Some(error))),
            }
        }
        Request::Save(text) => {
            if draft
                .as_ref()
                .is_some_and(|source| engine.background(&source.root).is_some())
            {
                return Err(Error::state(
                    "Switch to the running project before editing it.",
                ));
            }
            let project = draft
                .as_mut()
                .ok_or_else(|| Error::state("Open the editor first."))?
                .save(text)?;
            let board = activate(engine, registry, active, draft, project, false)?;
            return Ok(Response::Opened(board, registry.projects.clone()));
        }
    }
    let source = draft.as_ref().unwrap();
    Ok(Response::Editor(source.root.clone(), source.text(), None))
}

fn activate(
    engine: &Engine,
    registry: &mut Registry,
    active: &mut Option<Draft>,
    draft: &mut Option<Draft>,
    project: Project,
    keep: bool,
) -> Result<Dashboard> {
    let source = draft
        .as_ref()
        .ok_or_else(|| Error::state("Missing project configuration."))?;
    if keep && engine.background(&project.root).is_none() && engine.sessions().len() >= 8 {
        return Err(Error::state(
            "Up to eight projects can run together. Stop one before switching.",
        ));
    }
    let info = registry.register(&project, &source.text(), false)?;
    let mut profiles = std::collections::BTreeMap::new();
    for name in project
        .services
        .iter()
        .flat_map(|service| &service.profiles)
    {
        if !profiles.contains_key(name) {
            let indices = project.selection(Action::Profile, Some(name))?;
            profiles.insert(
                name.clone(),
                project
                    .levels
                    .iter()
                    .flatten()
                    .filter(|index| indices.contains(index))
                    .map(|index| project.services[*index].id.clone())
                    .collect(),
            );
        }
    }
    let services = project
        .services
        .iter()
        .enumerate()
        .map(|(index, item)| ServiceInfo {
            endpoint: item.endpoint.clone(),
            task: item.task,
            readiness: item.readiness.clone(),
            restart_limit: item.restart_limit,
            shell: std::path::Path::new(&item.program)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .is_some_and(|stem| {
                    matches!(
                        stem.to_ascii_lowercase().as_str(),
                        "cmd" | "powershell" | "pwsh" | "bash" | "sh" | "wsl"
                    )
                }),
            name: item.name.clone(),
            id: item.id.clone(),
            description: item.description.clone().unwrap_or_default(),
            program: item.program.clone(),
            args: item.args.clone(),
            directory: item.cwd.clone().unwrap_or_default(),
            env_keys: item.env.keys().cloned().collect(),
            dependencies: item.depends_on.clone(),
            level: 1 + project
                .levels
                .iter()
                .position(|level| level.contains(&index))
                .unwrap(),
        })
        .collect();
    engine.activate(project, Some(source.clone()), keep)?;
    let current = engine.current().unwrap();
    let session = current.id;
    if info.trusted() {
        engine.control(session, Action::Trust, None)?;
    }
    *active = current.source.clone();
    *draft = None;
    let background = engine
        .sessions()
        .into_iter()
        .filter(|other| other.id != session)
        .map(|other| Background {
            session: other.id,
            root: other.project.root.clone(),
            name: other.project.name.clone(),
            services: other
                .project
                .services
                .iter()
                .map(|service| service.id.clone())
                .collect(),
            states: other.states(),
        })
        .collect();
    Ok(Dashboard {
        profiles,
        states: current.states(),
        background,
        session,
        project: info,
        services,
    })
}
