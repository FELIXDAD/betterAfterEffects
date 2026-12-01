use std::path::PathBuf;

/// Why an interchange file could not be read or imported.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("not a BAE interchange file: {0}")]
    Format(String),
    #[error("unsupported interchange version {0} (this BAE reads 0.2.x)")]
    Version(String),
    #[error("{0}")]
    Model(#[from] bae_model::ModelError),
}

impl From<Error> for bae_model::CommandError {
    fn from(e: Error) -> Self {
        match e {
            Error::Model(e) => e.into(),
            other => bae_model::CommandError::Failed(other.to_string()),
        }
    }
}
