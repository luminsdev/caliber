//! Tells the user why Caliber did not start. The release build has no console, so without this
//! a failed start would end with nothing on screen.

use std::error::Error;
use std::path::Path;

use crate::core::error::AppError;
use crate::core::platform::message_box;
use crate::runtime::sign_in::is_background_launch;

/// Shows why Caliber did not start. A start at sign-in stays silent, because the user did not
/// ask for it at that moment; the log has the reason either way.
pub fn report_startup_error(error: &(dyn Error + 'static), data_dir: Option<&Path>) {
    if !is_background_launch(std::env::args_os()) {
        message_box::show_error("Caliber", &startup_error_text(error, data_dir));
    }
}

/// An error in one line, with the technical detail that `Display` leaves out.
pub fn describe_app_error(error: &AppError) -> String {
    match &error.detail {
        Some(detail) => format!("{} ({detail})", error.message),
        None => error.message.clone(),
    }
}

fn startup_error_text(error: &(dyn Error + 'static), data_dir: Option<&Path>) -> String {
    let reason = if let Some(tauri::Error::PluginInitialization(_, reason)) = error.downcast_ref() {
        reason.clone()
    } else if let Some(app_error) = error.downcast_ref::<AppError>() {
        describe_app_error(app_error)
    } else {
        error.to_string()
    };

    let mut text = format!("Caliber could not start.\n\n{reason}");
    if let Some(dir) = data_dir {
        text.push_str(&format!("\n\nSettings and logs are in:\n{}", dir.display()));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::ErrorCode;

    #[test]
    fn startup_error_text_shows_the_reason_and_the_data_folder() {
        let error = AppError::internal(ErrorCode::ConfigIo, "Failed to read config.json")
            .with_detail("Access is denied.");

        assert_eq!(
            startup_error_text(&error, Some(Path::new(r"C:\Data\Caliber"))),
            "Caliber could not start.\n\nFailed to read config.json (Access is denied.)\n\n\
             Settings and logs are in:\nC:\\Data\\Caliber"
        );
        assert_eq!(
            startup_error_text(&error, None),
            "Caliber could not start.\n\nFailed to read config.json (Access is denied.)"
        );
    }

    #[test]
    fn startup_error_text_leaves_out_the_plugin_name() {
        let error = tauri::Error::PluginInitialization(
            "caliber-runtime".to_string(),
            "Failed to read config.json".to_string(),
        );

        assert_eq!(
            startup_error_text(&error, None),
            "Caliber could not start.\n\nFailed to read config.json"
        );
    }
}
