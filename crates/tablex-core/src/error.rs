use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Message(String),
    #[error("invalid connection url: {0}")]
    InvalidUrl(String),
    #[error("invalid identifier")]
    InvalidIdent,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

impl Error {
    pub fn msg(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }
}

/// Replace a secret with a fixed mask so connect failures can be shown in the UI.
pub fn redact_secret(message: impl Into<String>, secret: &str) -> String {
    let message = message.into();
    if secret.is_empty() {
        message
    } else {
        message.replace(secret, "******")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_only_the_secret() {
        let message = redact_secret("password hunter2 rejected", "hunter2");
        assert_eq!(message, "password ****** rejected");
        assert_eq!(redact_secret("no secret here", ""), "no secret here");
    }
}
