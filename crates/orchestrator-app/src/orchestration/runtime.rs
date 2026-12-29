use super::*;
use std::process::ExitStatus;

#[derive(Default)]
pub struct Runtime {
    pub state: State,
    pub limit: u8,
    pub attempts: u8,
    pub sample: Option<(std::time::Instant, u64)>,
    pub discovery: Option<Arc<std::sync::OnceLock<orchestrator_core::Endpoint>>>,
    pub process: Option<Process>,
    pub probe: Option<Arc<AtomicBool>>,
    pub observer: Option<(u64, usize, std::sync::mpsc::Sender<Transition>)>,
}

impl Runtime {
    pub fn publish(&self) {
        if let Some((session, index, events)) = &self.observer {
            let _ = events.send(Transition {
                session: *session,
                index: *index,
                state: self.state.clone(),
            });
        }
    }
    pub fn failed(&mut self, error: Error, logs: &Logs, id: &str) {
        logs.push(id, Stream::System, &error.message);
        self.state.error = Some(error);
        self.state.status = Status::Failed;
        self.state.endpoint = None;
        self.discovery = None;
        self.state.pid = None;
        self.process = None;
        self.publish();
    }

    pub fn exited(&mut self, status: ExitStatus, logs: &Logs, id: &str) {
        self.state.exit_code = status.code();
        self.state.readiness = Readiness::Unchecked;
        self.state.error = None;
        self.probe = None;
        if self.attempts < self.limit {
            let seconds = 1u64 << self.attempts.min(5);
            self.attempts += 1;
            self.state.retry_at = Some(now() + seconds * 1000);
            logs.push(
                id,
                Stream::System,
                &format!(
                    "Automatic restart {}/{} in {seconds}s.",
                    self.attempts, self.limit
                ),
            );
        }
        if status.success() {
            self.state.endpoint = None;
            self.discovery = None;
            self.process = None;
            self.state.pid = None;
            self.state.status = Status::Exited;
            logs.push(id, Stream::System, "The service finished normally.");
            self.publish();
            return;
        }
        self.failed(
            Error::new(
                "ProcessExited",
                "Stopped unexpectedly. Check the service output before restarting.",
            ),
            logs,
            id,
        );
    }

    pub fn refresh(&mut self, logs: &Logs, id: &str) {
        if let Some(process) = self.process.as_mut() {
            match process.poll() {
                Ok(None) => {
                    if let Some(endpoint) = self.discovery.as_ref().and_then(|slot| slot.get()) {
                        self.state.endpoint = Some(endpoint.clone());
                        self.discovery = None;
                        if self.state.status == Status::Running {
                            self.publish();
                        }
                    }
                }
                Ok(Some(status)) => self.exited(status, logs, id),
                Err(_) => self.failed(
                    Error::new(
                        "ProcessCleanupFailed",
                        "Lost process status. Check that the service has stopped before starting it again.",
                    ),
                    logs,
                    id,
                ),
            }
        }
    }
}
