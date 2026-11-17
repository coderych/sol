// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--sol-script-host") {
        std::process::exit(app_lib::plugins::script::run_helper());
    }
    app_lib::run();
}
