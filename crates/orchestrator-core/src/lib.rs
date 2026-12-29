pub mod config;
mod endpoint;
pub mod error;

pub use endpoint::Endpoint;
use error::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Profile,
    Stop,
    Restart,
    Trust,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
    System,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Stopped,
    Starting,
    Running,
    Stopping,
    Failed,
    Exited,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Readiness {
    #[default]
    Unchecked,
    Waiting,
    Ready,
    TimedOut,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub readiness: Readiness,
    pub retry_at: Option<u64>,
    pub status: Status,
    pub endpoint: Option<Endpoint>,
    pub pid: Option<u32>,
    pub started_at: Option<u64>,
    pub exit_code: Option<i32>,
    pub error: Option<Error>,
}

impl State {
    pub fn active(&self) -> bool {
        self.pid.is_some() || self.retry_at.is_some()
    }
}

#[derive(Clone, Debug)]
pub struct Transition {
    pub session: u64,
    pub index: usize,
    pub state: State,
}
