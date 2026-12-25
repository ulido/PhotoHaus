use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Datenbankfehler: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("Dateisystemfehler: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON-Fehler: {0}")]
    Json(#[from] serde_json::Error),

    #[error("XML-Fehler: {0}")]
    Xml(String),

    #[error("Bildverarbeitungsfehler: {0}")]
    Image(String),

    #[error("NAS oder Ordner nicht verbunden: {0}")]
    RootOffline(String),

    #[error("Nicht gefunden: {0}")]
    NotFound(String),

    #[error("Ungültige Eingabe: {0}")]
    InvalidInput(String),

    #[error("Export abgebrochen")]
    Cancelled,

    #[error("Update-Fehler: {0}")]
    Update(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
