mod runtime;
mod supervision;
use crate::projects::Draft;
use orchestrator_core::Readiness;

use crate::{
    config::Project,
    error::{Error, Result},
    logs::{Logs, now},
    process::{Process, Stream},
};
use orchestrator_core::{Action, State, Status, Transition};
use runtime::Runtime;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst},
    },
    thread,
    time::Duration,
};

#[derive(Default)]
pub struct Engine {
    current: Mutex<Option<Arc<Session>>>,
    background: Mutex<Vec<Arc<Session>>>,
    pub cancel: Arc<AtomicBool>,
    pub monitor_usage: AtomicBool,
    gate: Mutex<()>,
    closing: AtomicBool,
    observer: Option<std::sync::mpsc::Sender<Transition>>,
}

impl Engine {
    pub fn observed(observer: std::sync::mpsc::Sender<Transition>) -> Self {
        Self {
            observer: Some(observer),
            ..Self::default()
        }
    }

    pub fn close_project(&self) -> Result<()> {
        let _guard = self.enter()?;
        if self
            .current()
            .is_some_and(|session| session.states().iter().any(|state| state.active()))
        {
            return Err(Error::state("Stop all services first."));
        }
        *self.current.lock().unwrap() = None;
        Ok(())
    }
    pub fn current(&self) -> Option<Arc<Session>> {
        self.current.lock().unwrap().clone()
    }

    pub fn sessions(&self) -> Vec<Arc<Session>> {
        let mut sessions = self.background.lock().unwrap().clone();
        sessions.extend(self.current());
        sessions
    }

    pub fn background(&self, root: &std::path::Path) -> Option<Arc<Session>> {
        self.background
            .lock()
            .unwrap()
            .iter()
            .find(|session| session.project.root == root)
            .cloned()
    }

    pub fn busy(&self) -> bool {
        self.gate.try_lock().is_err()
    }

    pub fn active(&self) -> bool {
        self.busy()
            || self
                .current()
                .is_some_and(|session| session.states().iter().any(|state| state.active()))
    }

    fn enter(&self) -> Result<std::sync::MutexGuard<'_, ()>> {
        let guard = self
            .gate
            .try_lock()
            .map_err(|_| Error::state("Wait for the current operation to finish."))?;
        if self.closing.load(SeqCst) {
            return Err(Error::state("Application is closing."));
        }
        Ok(guard)
    }

    #[cfg(test)]
    pub fn open(&self, project: Project) -> Result<()> {
        self.activate(project, None, false)
    }

    pub fn activate(&self, project: Project, source: Option<Draft>, keep: bool) -> Result<()> {
        let _guard = self.enter()?;
        let mut background = self.background.lock().unwrap();
        let previous = self.current();
        if let Some(current) = &previous
            && current.states().iter().any(State::active)
            && (!keep || current.project.root == project.root)
        {
            return Err(Error::state("Stop all services before switching projects."));
        }
        let restoring = background
            .iter()
            .position(|other| other.project.root == project.root);
        if keep && restoring.is_none() && background.len() >= 7 {
            return Err(Error::state(
                "Up to eight projects can run together. Stop one before switching.",
            ));
        }
        if keep && let Some(previous) = previous {
            background.push(previous);
        }
        if let Some(index) = restoring {
            let restored = background.swap_remove(index);
            *restored.output_cursor.lock().unwrap() = 0;
            *self.current.lock().unwrap() = Some(restored);
            return Ok(());
        }
        let mut session = Session::new(project);
        session.source = source;
        session.cancel = self.cancel.clone();
        if let Some(observer) = &self.observer {
            for (index, runtime) in session.runtimes.iter_mut().enumerate() {
                runtime.get_mut().unwrap().observer = Some((session.id, index, observer.clone()));
            }
        }
        *self.current.lock().unwrap() = Some(Arc::new(session));
        Ok(())
    }

    pub fn control(&self, session_id: u64, action: Action, target: Option<&str>) -> Result<()> {
        let _guard = self.enter()?;
        let session = self
            .current()
            .filter(|session| session.id == session_id)
            .ok_or_else(|| Error::state("Project changed. Refresh the dashboard."))?;
        if action == Action::Trust {
            session.trusted.store(true, SeqCst);
            return Ok(());
        }
        if action != Action::Stop && !session.trusted.load(SeqCst) {
            return Err(Error::new(
                "ProjectNotTrusted",
                "Review commands before starting.",
            ));
        }
        let index = target
            .filter(|_| action != Action::Profile)
            .map(|id| {
                session
                    .index(id)
                    .ok_or_else(|| Error::state("Unknown service ID."))
            })
            .transpose()?;
        if action == Action::Stop || action == Action::Restart {
            match index {
                Some(index) => {
                    let id = &session.project.services[index].id;
                    for (service, state) in session.project.services.iter().zip(session.states()) {
                        if state.active() && service.depends_on.contains(id) {
                            return Err(Error::state(format!(
                                "Stop {} before {id}.",
                                service.name
                            )));
                        }
                    }
                    session.stop(index);
                    let runtime = session.runtimes[index].lock().unwrap();
                    if let Some(error) = &runtime.state.error
                        && error.code == "ProcessCleanupFailed"
                    {
                        return Err(error.clone());
                    }
                }
                None => {
                    session.stop_all();
                    if let Some(error) = session
                        .states()
                        .into_iter()
                        .filter_map(|state| state.error)
                        .find(|error| error.code == "ProcessCleanupFailed")
                    {
                        return Err(error);
                    }
                }
            }
        }
        if action != Action::Stop {
            let needed = session.project.selection(action, target)?;
            for level in &session.project.levels {
                for batch in level.chunks(4) {
                    if self.closing.load(SeqCst) || self.cancel.load(SeqCst) {
                        return Err(Error::state("Startup cancelled."));
                    }
                    thread::scope(|scope| {
                        for &candidate in batch {
                            if needed.contains(&candidate) {
                                let session = &session;
                                scope.spawn(move || session.start(candidate));
                            }
                        }
                    });
                }
            }
        }
        Ok(())
    }

    pub fn shutdown(&self) {
        self.closing.store(true, SeqCst);
        self.cancel.store(true, SeqCst);
        let _guard = self.gate.lock().unwrap();
        thread::scope(|scope| {
            for session in self.sessions() {
                scope.spawn(move || session.stop_all());
            }
        });
    }
}

#[cfg(test)]
mod tests;

pub struct Session {
    pub id: u64,
    pub project: Project,
    pub source: Option<Draft>,
    cancel: Arc<AtomicBool>,
    pub logs: Arc<Logs>,
    pub output_cursor: Mutex<u64>,
    pub trusted: AtomicBool,
    runtimes: Vec<Mutex<Runtime>>,
}

impl Session {
    fn stop_all(&self) {
        let mut dependents = vec![0; self.project.services.len()];
        for service in &self.project.services {
            for dependency in &service.depends_on {
                dependents[self.index(dependency).unwrap()] += 1;
            }
        }
        let remaining: Vec<_> = dependents.iter().copied().map(AtomicUsize::new).collect();
        thread::scope(|scope| {
            for (index, count) in dependents.into_iter().enumerate() {
                if count == 0 {
                    self.schedule_stop(scope, index, &remaining);
                }
            }
        });
    }

    fn schedule_stop<'scope>(
        &'scope self,
        scope: &'scope thread::Scope<'scope, '_>,
        index: usize,
        remaining: &'scope [AtomicUsize],
    ) {
        scope.spawn(move || {
            self.stop(index);
            for dependency in &self.project.services[index].depends_on {
                let prerequisite = self.index(dependency).unwrap();
                if remaining[prerequisite].fetch_sub(1, SeqCst) == 1 {
                    self.schedule_stop(scope, prerequisite, remaining);
                }
            }
        });
    }

    pub fn new(project: Project) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, SeqCst),
            logs: Arc::new(Logs::new(&project)),
            output_cursor: Mutex::new(0),
            trusted: AtomicBool::new(false),
            runtimes: project
                .services
                .iter()
                .map(|service| {
                    Mutex::new(Runtime {
                        limit: service.restart_limit,
                        ..Default::default()
                    })
                })
                .collect(),
            project,
            source: None,
            cancel: Arc::default(),
        }
    }

    pub fn states(&self) -> Vec<State> {
        self.runtimes
            .iter()
            .enumerate()
            .map(|(index, runtime)| {
                let mut runtime = runtime.lock().unwrap();
                runtime.refresh(&self.logs, &self.project.services[index].id);
                runtime.state.clone()
            })
            .collect()
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.project
            .services
            .iter()
            .position(|service| service.id == id)
    }

    fn start(&self, index: usize) {
        self.launch(index, false)
    }

    fn launch(&self, index: usize, retry: bool) {
        if self.cancel.load(SeqCst) {
            return;
        }
        let service = &self.project.services[index];
        let id = &service.id;
        {
            let mut runtime = self.runtimes[index].lock().unwrap();
            runtime.refresh(&self.logs, id);
            if runtime.process.is_some() {
                return;
            }
            if !retry {
                runtime.attempts = 0;
            }
            runtime.sample = None;
            runtime.probe = None;
            runtime.state = State {
                status: Status::Starting,
                ..Default::default()
            };
            runtime.publish();
            for dep in &service.depends_on {
                let mut dependency = self.runtimes[self.index(dep).unwrap()].lock().unwrap();
                dependency.refresh(&self.logs, dep);
                if dependency.state.status != Status::Running
                    || matches!(
                        dependency.state.readiness,
                        Readiness::Waiting | Readiness::TimedOut
                    )
                {
                    runtime.failed(
                        Error::new(
                            "DependencyFailed",
                            format!("Could not start because '{dep}' is not running or ready. Start '{dep}' first, then try again."),
                        ),
                        &self.logs,
                        id,
                    );
                    return;
                }
            }
        }
        self.logs.push(id, Stream::System, "Starting process");
        let logs = self.logs.clone();
        let service_id = id.clone();
        let discovery = service.endpoint.is_none().then(Arc::default);
        let reader = discovery.clone();
        let seen = Arc::new(AtomicBool::new(false));
        let signal = seen.clone();
        let pattern = service
            .readiness
            .as_deref()
            .and_then(|check| check.strip_prefix("log:"))
            .map(str::to_owned);
        let result = Process::start(service, move |stream, text| {
            if stream != Stream::System
                && pattern
                    .as_ref()
                    .is_some_and(|pattern| crate::logs::strip_ansi(text).contains(pattern))
            {
                signal.store(true, SeqCst);
            }
            logs.record(&service_id, stream, text, reader.as_deref())
        });
        let mut runtime = self.runtimes[index].lock().unwrap();
        match result {
            Ok(process) => {
                let pid = process.id();
                runtime.state.pid = Some(pid);
                runtime.state.started_at = Some(now());
                runtime.process = Some(process);
                runtime.discovery = discovery;
                runtime.refresh(&self.logs, id);
                if runtime.process.is_some() {
                    runtime.state.status = Status::Running;
                    runtime.probe = service.readiness.as_ref().map(|_| seen.clone());
                    if service.readiness.is_some() {
                        runtime.state.readiness = Readiness::Waiting;
                    }
                    runtime.publish();
                    self.logs
                        .push(id, Stream::System, &format!("Running · PID {pid}"));
                    drop(runtime);
                    if !retry && let Some(check) = &service.readiness {
                        self.wait_ready(index, check, &seen, true);
                    }
                }
            }
            Err(error) => {
                let (code, message) = match error.kind() {
                    std::io::ErrorKind::NotFound => (
                        "ExecutableNotFound",
                        "Could not start. Check that the program is installed and that program and cwd point to the right locations.",
                    ),
                    std::io::ErrorKind::TimedOut => (
                        "StartupTimeout",
                        "Could not start in time. Check the program or increase startup_timeout_ms.",
                    ),
                    std::io::ErrorKind::PermissionDenied => (
                        "SpawnFailed",
                        "Could not start. Check that you have permission to run the program and open its working folder.",
                    ),
                    _ => (
                        "SpawnFailed",
                        "Could not start. Check the executable in program, the folder in cwd and the arguments in args.",
                    ),
                };
                runtime.failed(Error::new(code, message), &self.logs, id);
            }
        }
    }

    fn stop(&self, index: usize) {
        let service = &self.project.services[index];
        let id = &service.id;
        let mut process = {
            let mut runtime = self.runtimes[index].lock().unwrap();
            runtime.refresh(&self.logs, id);
            if runtime.state.retry_at.take().is_some() {
                runtime.state = State::default();
                runtime.publish();
                self.logs
                    .push(id, Stream::System, "Automatic restart cancelled.");
            }
            let Some(process) = runtime.process.take() else {
                return;
            };
            runtime.probe = None;
            runtime.state.status = Status::Stopping;
            runtime.state.endpoint = None;
            runtime.discovery = None;
            runtime.publish();
            process
        };
        self.logs.push(
            id,
            Stream::System,
            "Stopping the service and its child processes…",
        );
        let result = process.stop(Duration::from_millis(
            service.shutdown_timeout_ms.unwrap_or(5000),
        ));
        drop(process);
        let mut runtime = self.runtimes[index].lock().unwrap();
        match result {
            Ok((status, forced)) => {
                runtime.state = State {
                    exit_code: status.code(),
                    ..Default::default()
                };
                runtime.publish();
                self.logs.push(
                    id,
                    Stream::System,
                    if forced {
                        "Warning: The service did not stop in time. Dev Orchestrator forced it and its child processes to close."
                    } else {
                        "Stopped"
                    },
                );
            }
            Err(_) => runtime.failed(
                Error::new(
                    "ProcessCleanupFailed",
                    "Stop failed. Check that the service has stopped before starting it again.",
                ),
                &self.logs,
                id,
            ),
        }
    }
}
