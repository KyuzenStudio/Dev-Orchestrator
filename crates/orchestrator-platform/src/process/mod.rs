mod job;

use job::Job;
use std::{
    io::{self, Read},
    os::windows::process::CommandExt,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

pub use orchestrator_core::Stream;

pub struct Process {
    child: Child,
    job: Job,
}

fn drain(mut pipe: impl Read, stream: Stream, output: impl Fn(Stream, &str)) {
    let mut chunk = [0; 4096];
    let mut line = Vec::new();
    let mut truncated = false;
    loop {
        let count = match pipe.read(&mut chunk) {
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                output(
                    Stream::System,
                    "Error: Could not read the service output. Some messages may be missing.",
                );
                break;
            }
        };
        if count == 0 {
            if !line.is_empty() && !truncated {
                output(stream, &String::from_utf8_lossy(&line));
            }
            break;
        }
        for &byte in &chunk[..count] {
            if byte == b'\n' {
                if !truncated {
                    output(
                        stream,
                        String::from_utf8_lossy(&line).trim_end_matches('\r'),
                    );
                }
                truncated = false;
                line.clear();
            } else if !truncated {
                if line.len() == 8192 {
                    truncated = true;
                    output(Stream::System, "Skipped an output line longer than 8 KiB");
                } else {
                    line.push(byte);
                }
            }
        }
    }
}

impl Process {
    pub fn start(
        service: &orchestrator_core::config::Service,
        output: impl Fn(Stream, &str) + Clone + Send + 'static,
    ) -> io::Result<Self> {
        let mut command = Command::new(&service.program);
        command.args(&service.args).envs(&service.env).current_dir(
            service
                .cwd
                .as_deref()
                .ok_or_else(|| io::Error::other("Missing working directory"))?,
        );
        Self::spawn(
            command,
            Duration::from_millis(service.startup_timeout_ms.unwrap_or(10000)),
            output,
        )
    }

    pub fn spawn(
        command: Command,
        timeout: Duration,
        output: impl Fn(Stream, &str) + Clone + Send + 'static,
    ) -> io::Result<Self> {
        let deadline = Instant::now() + timeout;
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        thread::Builder::new().spawn(move || {
            let _ = send.send(Self::launch(command, deadline, output));
        })?;
        receive
            .recv_timeout(timeout)
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "Startup timeout"))?
    }

    fn launch(
        mut command: Command,
        deadline: Instant,
        output: impl Fn(Stream, &str) + Clone + Send + 'static,
    ) -> io::Result<Self> {
        let job = Job::new()?;
        let mut child = command
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Err(error) = job.assign_and_resume(&child, deadline) {
            child.kill()?;
            child.wait()?;
            return Err(error);
        }
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let sink = output.clone();
        thread::Builder::new().spawn(move || drain(stdout, Stream::Stdout, sink))?;
        thread::Builder::new().spawn(move || drain(stderr, Stream::Stderr, output))?;
        Ok(Self { child, job })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn usage(&self) -> io::Result<(u64, usize, Option<usize>)> {
        self.job.usage()
    }

    pub fn poll(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    pub fn stop(&mut self, timeout: Duration) -> io::Result<(ExitStatus, bool)> {
        drop(self.child.stdin.take());
        let start = Instant::now();
        loop {
            if let Some(status) = self.poll()? {
                return Ok((status, false));
            }
            if start.elapsed() >= timeout {
                self.job.terminate()?;
                return Ok((self.child.wait()?, true));
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
