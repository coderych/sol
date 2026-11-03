// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|arg| arg == "--sol-script-runtime") {
        std::process::exit(app_lib::plugin_runtime::run_script_runtime());
    }
    app_lib::run();
}
