use crate::{
    error::{Error, Result},
    logs::Line,
    orchestration::Engine,
    projects::{Draft, Entry, ProjectChange, Registry, StartupPage},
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
    SetStartupPage(StartupPage),
    Open(PathBuf),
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

pub struct Dashboard {
    pub session: u64,
    pub project: Entry,
    pub services: Vec<ServiceInfo>,
}

pub enum Response {
    Loaded {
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

pub struct Client {
    commands: SyncSender<Request>,
    pub replies: Receiver<Result<Response>>,
    pub changes: Receiver<Transition>,
    pub output: Receiver<Output>,
}

impl Client {
    pub fn connect(directory: PathBuf) -> Self {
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
            if results.send(Ok(worker.load_workspace())).is_err() {
                return;
            }
            let done = AtomicBool::new(false);
            thread::scope(|scope| {
                let engine = &worker.engine;
                scope.spawn(|| monitor(engine, logs, &done));
                for request in requests {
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
            replies,
            changes,
            output,
        }
    }

    pub fn submit(&self, request: Request) -> Result<()> {
        self.commands
            .try_send(request)
            .map_err(|_| Error::state("Application worker unavailable or busy."))
    }
}

fn monitor(engine: &Engine, logs: SyncSender<Output>, done: &AtomicBool) {
    let mut last = (0, 0);
    while !done.load(SeqCst) {
        if let Some(session) = engine.current() {
            session.states();
            if session.id != last.0 {
                last = (session.id, 0);
            }
            let (cursor, dropped, lines) = session.logs.since(last.1);
            if cursor != last.1
                && logs
                    .try_send(Output {
                        session: session.id,
                        dropped,
                        lines,
                    })
                    .is_ok()
            {
                last.1 = cursor;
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
                )
            })
            .transpose();
        Response::Loaded {
            projects: self.registry.projects.clone(),
            startup_page: self.registry.startup_page,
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
    match request {
        Request::SetStartupPage(page) => {
            registry.set_startup_page(page)?;
            return Ok(Response::StartupPageSaved(page));
        }
        Request::Control(session, action, target) => {
            if action != Action::Stop {
                let loaded = current()?;
                let (root, text) = Project::read(&loaded.root)?;
                if root != loaded.root || text != loaded.text() {
                    return Err(Error::state(
                        "Configuration changed. Stop services, reload and review it.",
                    ));
                }
                if action == Action::Trust {
                    let reviewed = engine
                        .current()
                        .filter(|active| active.id == session)
                        .ok_or_else(|| Error::state("Project changed. Review it again."))?;
                    registry.register(&reviewed.project, &text, true)?;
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
        _ if engine.active() => {
            return Err(Error::state(
                "Stop all services before changing projects or configuration.",
            ));
        }
        Request::Remove(root) => {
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
            *draft = Some(Draft::read(&path, false)?);
            let source = draft.as_ref().unwrap();
            let text = source.text();
            match source.parse(&text) {
                Ok(project) => {
                    let board = activate(engine, registry, active, draft, project)?;
                    return Ok(Response::Opened(board, registry.projects.clone()));
                }
                Err(error) => return Ok(Response::Editor(source.root.clone(), text, Some(error))),
            }
        }
        Request::Save(text) => {
            let project = draft
                .as_mut()
                .ok_or_else(|| Error::state("Open the editor first."))?
                .save(text)?;
            let board = activate(engine, registry, active, draft, project)?;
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
) -> Result<Dashboard> {
    let source = draft
        .as_ref()
        .ok_or_else(|| Error::state("Missing project configuration."))?;
    let info = registry.register(&project, &source.text(), false)?;
    let services = project
        .services
        .iter()
        .enumerate()
        .map(|(index, item)| ServiceInfo {
            endpoint: item.endpoint.clone(),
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
    engine.open(project)?;
    let session = engine.current().unwrap().id;
    if info.trusted() {
        engine.control(session, Action::Trust, None)?;
    }
    *active = draft.take();
    Ok(Dashboard {
        session,
        project: info,
        services,
    })
}
