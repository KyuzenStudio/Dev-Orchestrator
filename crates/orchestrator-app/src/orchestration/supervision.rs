use super::*;
use crate::{
    config::{local_addresses, probe_address},
    worker::Usage,
};
use std::{net::TcpStream, time::Instant};

impl Session {
    pub fn verified_text(&self) -> Result<String> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| Error::state("Reload the project before starting."))?;
        let (root, text) = Project::read(&source.root)?;
        if root != source.root
            || text != source.text()
            || source.parse(&text)?.services != self.project.services
        {
            return Err(Error::state(
                "Configuration changed. Stop services, reload and review it.",
            ));
        }
        Ok(text)
    }
    pub fn conflicts(&self, action: Action, target: Option<&str>) -> Result<String> {
        let selected = self.project.selection(action, target)?;
        let states = self.states();
        let mut warnings = Vec::new();
        for &index in self.project.levels.iter().flatten() {
            if !selected.contains(&index) || states[index].pid.is_some() {
                continue;
            }
            let service = &self.project.services[index];
            let address = service
                .endpoint
                .as_ref()
                .map(|endpoint| endpoint.address())
                .or_else(|| service.readiness.as_deref().and_then(probe_address));
            let Some(address) = address else { continue };
            let mut addresses = local_addresses(address);
            if addresses.is_empty()
                && let Ok(ip) = address.parse()
            {
                addresses.push(ip);
            }
            for socket in addresses {
                match orchestrator_platform::ports::listener(socket) {
                    Ok(Some(owner)) => warnings.push(format!(
                        "{} · {socket} is listening (PID {owner})",
                        service.id
                    )),
                    Ok(None) => continue,
                    Err(_) => warnings.push(format!("{} · Could not verify {socket}", service.id)),
                }
                break;
            }
        }
        Ok(warnings.join("\n"))
    }

    pub fn recover(self: &Arc<Self>) {
        for (index, slot) in self.runtimes.iter().enumerate() {
            if self.cancel.load(SeqCst)
                || !slot
                    .lock()
                    .unwrap()
                    .state
                    .retry_at
                    .is_some_and(|time| time <= now())
            {
                continue;
            }
            let service = &self.project.services[index];
            if self.verified_text().is_ok()
                && self.trusted.load(SeqCst)
                && self
                    .conflicts(Action::Start, Some(&service.id))
                    .is_ok_and(|message| message.is_empty())
            {
                self.launch(index, true);
                if let Some(check) = service.readiness.clone()
                    && let Some(signal) = slot.lock().unwrap().probe.clone()
                {
                    let session = self.clone();
                    thread::spawn(move || session.wait_ready(index, &check, &signal, false));
                }
            } else {
                let mut runtime = slot.lock().unwrap();
                runtime.state.retry_at = None;
                runtime.failed(Error::state("Automatic restart blocked. Review the configuration and check for occupied ports."),&self.logs,&service.id);
            }
        }
    }

    pub fn usage(&self) -> Vec<Option<Usage>> {
        self.runtimes
            .iter()
            .map(|slot| {
                let mut runtime = slot.lock().unwrap();
                let process = runtime.process.as_ref()?;
                let pid = process.id();
                let (ticks, peak, memory) = process.usage().ok()?;
                let at = Instant::now();
                let cpu = runtime
                    .sample
                    .replace((at, ticks))
                    .map(|(previous, total)| {
                        (ticks.saturating_sub(total) as f64 / 100000.0)
                            / at.duration_since(previous).as_secs_f64().max(0.001)
                    })
                    .unwrap_or_default();
                Some(Usage {
                    pid,
                    cpu,
                    peak,
                    memory,
                })
            })
            .collect()
    }

    pub(super) fn wait_ready(
        &self,
        index: usize,
        check: &str,
        seen: &Arc<AtomicBool>,
        manual: bool,
    ) {
        let service = &self.project.services[index];
        let deadline =
            Instant::now() + Duration::from_millis(service.startup_timeout_ms.unwrap_or(10000));
        let client = check
            .starts_with("http")
            .then(|| {
                reqwest::blocking::Client::builder()
                    .no_proxy()
                    .redirect(reqwest::redirect::Policy::none())
                    .build()
                    .ok()
            })
            .flatten();
        let sockets = probe_address(check)
            .map(local_addresses)
            .unwrap_or_default();
        loop {
            let remaining = || {
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(300))
            };
            let timed_out = (manual && self.cancel.load(SeqCst)) || Instant::now() >= deadline;
            let ready = !timed_out
                && (seen.load(SeqCst)
                    || if check.starts_with("tcp:") {
                        sockets
                            .iter()
                            .any(|socket| TcpStream::connect_timeout(socket, remaining()).is_ok())
                    } else {
                        client.as_ref().is_some_and(|client| {
                            client
                                .get(check)
                                .timeout(remaining())
                                .send()
                                .is_ok_and(|response| response.status().is_success())
                        })
                    });
            {
                let mut runtime = self.runtimes[index].lock().unwrap();
                runtime.refresh(&self.logs, &service.id);
                if runtime.process.is_none()
                    || !runtime
                        .probe
                        .as_ref()
                        .is_some_and(|current| Arc::ptr_eq(current, seen))
                {
                    return;
                }
                if ready || timed_out || Instant::now() >= deadline {
                    if ready && Instant::now() < deadline {
                        runtime.state.readiness = Readiness::Ready;
                        self.logs
                            .push(&service.id, Stream::System, "Readiness check passed.");
                    } else {
                        let error = Error::new(
                            "ReadinessTimeout",
                            "Readiness check timed out or was cancelled. Check output and restart the service to retry.",
                        );
                        self.logs.push(&service.id, Stream::System, &error.message);
                        runtime.state.readiness = Readiness::TimedOut;
                        runtime.state.error = Some(error);
                    }
                    runtime.publish();
                    return;
                }
            }
            thread::sleep(remaining().min(Duration::from_millis(100)));
        }
    }
}
