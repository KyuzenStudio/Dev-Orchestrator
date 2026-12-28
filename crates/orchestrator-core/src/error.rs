use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Error {
    pub code: &'static str,
    pub message: String,
}

pub type Result<Value> = std::result::Result<Value, Error>;

impl Error {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("ConfigValidation", message)
    }

    pub fn state(message: impl Into<String>) -> Self {
        Self::new("InvalidStateTransition", message)
    }
}
