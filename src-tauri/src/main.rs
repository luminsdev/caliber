#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(err) = caliber_lib::run() {
        tracing::error!(error = %err, "Caliber exited with a fatal startup error");
        std::process::exit(1);
    }
}
