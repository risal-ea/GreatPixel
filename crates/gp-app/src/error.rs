use gp_core::{EditError, io::IoError, palette::PaletteError};

/// Every failure a user action can hit, so handlers can use `?` instead of ad-hoc string mapping.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error(transparent)]
    Project(#[from] IoError),
    #[error(transparent)]
    Palette(#[from] PaletteError),
    #[error("file error: {0}")]
    File(#[from] std::io::Error),
}

/// Result of a command: an optional status-bar message on success.
pub type Outcome = Result<Option<String>, AppError>;
