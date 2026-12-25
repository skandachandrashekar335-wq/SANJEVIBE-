#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|a| a == "--self-check") {
        let code = sanjevibe_app_lib::run_headless_self_check();
        std::process::exit(code);
    }
    sanjevibe_app_lib::run();
}
