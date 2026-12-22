// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--sol-script-host") {
        std::process::exit(app_lib::plugins::script::run_helper());
    }
    #[cfg(all(target_os = "macos", dev))]
    launch_dev_bundle().expect("无法启动 Sol 开发应用");
    app_lib::run();
}

// 台前调度从进程所属的应用包读取图标。exec 保留 Tauri 开发服务器监控的 PID。
#[cfg(all(target_os = "macos", dev))]
fn launch_dev_bundle() -> Result<(), Box<dyn std::error::Error>> {
    use std::{env, fs, os::unix::process::CommandExt, process::Command};

    let exe = env::current_exe()?;
    if exe.file_name().is_none_or(|name| name != "app") {
        return Ok(());
    }
    let contents = exe.with_file_name("Sol.app").join("Contents");
    let binary = contents.join("MacOS/Sol");
    fs::create_dir_all(contents.join("MacOS"))?;
    fs::create_dir_all(contents.join("Resources"))?;
    let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))?;
    let mut info: plist::Dictionary = plist::from_bytes(include_bytes!("../Info.plist"))?;
    info.insert("CFBundlePackageType".into(), "APPL".into());
    info.insert("CFBundleExecutable".into(), "Sol".into());
    info.insert("CFBundleName".into(), "Sol".into());
    info.insert("CFBundleIconFile".into(), "icon.icns".into());
    info.insert("LSUIElement".into(), true.into());
    info.insert(
        "CFBundleIdentifier".into(),
        config["identifier"].as_str().ok_or("缺少应用标识")?.into(),
    );
    plist::to_file_xml(contents.join("Info.plist"), &info)?;
    fs::write(
        contents.join("Resources/icon.icns"),
        include_bytes!("../icons/icon.icns"),
    )?;
    let next = contents.join("MacOS/Sol.new");
    fs::copy(exe, &next)?;
    fs::rename(next, &binary)?;
    Err(Command::new(binary)
        .args(env::args_os().skip(1))
        .exec()
        .into())
}
