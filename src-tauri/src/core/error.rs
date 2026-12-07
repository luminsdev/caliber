use serde::{Deserialize, Serialize};
use specta::Type;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidInput,
    ConfigCorrupt,
    ConfigUnsupportedVersion,
    ConfigIo,
    AuditIo,
    ModuleNotFound,
    ModuleDisabled,
    ModuleStartFailed,
    ModuleStopFailed,
    ShortcutInvalid,
    ShortcutConflict,
    PowerApiFailed,
    ProtectedProcess,
    ProcessNotFound,
    PathNotAllowed,
    CleanupPartial,
    RegistryError,
    PermissionDenied,
    Unavailable,
    Internal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCategory {
    User,
    Permission,
    Unavailable,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, Error)]
#[error("{message}")]
pub struct AppError {
    pub code: ErrorCode,
    pub category: ErrorCategory,
    pub message: String,
    pub detail: Option<String>,
    pub recoverable: bool,
}

impl AppError {
    pub fn new(
        code: ErrorCode,
        category: ErrorCategory,
        message: impl Into<String>,
        recoverable: bool,
    ) -> Self {
        Self {
            code,
            category,
            message: message.into(),
            detail: None,
            recoverable,
        }
    }

    pub fn user(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::User, message, true)
    }

    pub fn module_disabled(module_name: &str) -> Self {
        Self::user(
            ErrorCode::ModuleDisabled,
            format!("{module_name} module is disabled. Enable it in Settings first."),
        )
    }

    pub fn permission(message: impl Into<String>) -> Self {
        Self::new(
            ErrorCode::PermissionDenied,
            ErrorCategory::Permission,
            message,
            true,
        )
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(
            ErrorCode::Unavailable,
            ErrorCategory::Unavailable,
            message,
            true,
        )
    }

    pub fn internal(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(code, ErrorCategory::Internal, message, false)
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_error_serializes_structured_ipc_contract() {
        let err = AppError::user(ErrorCode::InvalidInput, "Unknown window label")
            .with_detail("label=ghost");

        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["code"], "invalid_input");
        assert_eq!(json["category"], "user");
        assert_eq!(json["message"], "Unknown window label");
        assert_eq!(json["detail"], "label=ghost");
        assert_eq!(json["recoverable"], true);
    }
}
