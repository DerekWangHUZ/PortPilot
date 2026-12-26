use thiserror::Error;

#[derive(Debug, Error)]
pub enum PortPilotError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("YAML error: {0}")]
    Yaml(#[from] serde_yaml::Error),

    #[error("Clash Verge Rev not found: {0}")]
    ClashVergeNotFound(String),

    #[error("Mihomo controller error: {0}")]
    Mihomo(String),

    #[error("Configuration validation failed: {0}")]
    ValidationFailed(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Not found: {0}")]
    NotFound(String),
}

pub type Result<T> = std::result::Result<T, PortPilotError>;
