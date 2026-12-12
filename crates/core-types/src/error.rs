use thiserror::Error;

#[derive(Debug, Error)]
pub enum AvError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("Media probe or extraction failed: {0}")]
    MediaExtraction(String),

    #[error("VAD processing failed: {0}")]
    Vad(String),

    #[error("ASR inference failed: {0}")]
    Asr(String),

    #[error("Translation failed: {0}")]
    Translation(String),

    #[error("Model management error: {0}")]
    ModelManager(String),

    #[error("Cache / storage error: {0}")]
    Storage(String),

    #[error("Worker IPC error: {0}")]
    WorkerIpc(String),

    #[error("Operation cancelled")]
    Cancelled,

    #[error("Invalid configuration or input: {0}")]
    InvalidInput(String),
}

pub type AvResult<T> = Result<T, AvError>;
