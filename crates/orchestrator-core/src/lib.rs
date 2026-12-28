pub mod config;
mod endpoint;
pub mod error;

pub use endpoint::Endpoint;
use error::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start,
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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub status: Status,
    pub endpoint: Option<Endpoint>,
    pub pid: Option<u32>,
    pub started_at: Option<u64>,
    pub exit_code: Option<i32>,
    pub error: Option<Error>,
}

#[derive(Clone, Debug)]
pub struct Transition {
    pub session: u64,
    pub index: usize,
    pub state: State,
}
