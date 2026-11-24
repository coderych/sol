use super::{bridge, sessions::Session};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use serde::Deserialize;
use serde_json::Value;
use tauri::AppHandle;
use tauri::Manager;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    action: String,
}
pub(super) fn permission(action: &str) -> HostResult<&'static str> {
    match action {
        "lock" => Ok("system:lock"),
        "sleep" => Ok("system:sleep"),
        "empty-recycle-bin" => Ok("system:empty-recycle-bin"),
        _ => Err(HostError::new(
            "INVALID_ARGUMENT",
            "只允许锁屏、睡眠或清空回收站三个固定动作",
        )),
    }
}
pub async fn execute(
    app: &AppHandle,
    session: &Session,
    request: &bridge::Request,
) -> HostResult<Value> {
    let options: Options = serde_json::from_value(request.params.clone())
        .map_err(|_| HostError::new("INVALID_ARGUMENT", "系统动作参数无效"))?;
    permission(&options.action)?;
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = (app, session);
        Err(HostError::new(
            "UNSUPPORTED_PLATFORM",
            "当前平台尚未接入固定系统动作",
        ))
    }
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        use tauri_plugin_dialog::DialogExt;
        if options.action == "empty-recycle-bin" {
            let plugin = super::installed(app, &session.plugin_id)?;
            let owner = app
                .get_window(&session.window)
                .ok_or_else(|| HostError::new("INVALID_CONTEXT", "确认框所属窗口已关闭"))?;
            let _guard = bridge::DialogGuard::new(app, &session.window);
            let (sender, receiver) = tokio::sync::oneshot::channel();
            app.dialog()
                .message(format!(
                    "插件 {} 请求永久删除所有回收站中的项目。此操作无法撤销，是否清空？",
                    super::manifest::localize(
                        &plugin.package.manifest.name,
                        &super::active_locale(app),
                        &plugin.package.manifest.languages,
                    )
                ))
                .title("清空回收站")
                .parent(&owner)
                .buttons(tauri_plugin_dialog::MessageDialogButtons::OkCancel)
                .show(move |answer| {
                    let _ = sender.send(answer);
                });
            let answer = receiver.await.unwrap_or(false);
            bridge::ensure_active(app, &session.id, request)?;
            if !answer {
                return Err(HostError::new("CANCELLED", "已取消清空回收站"));
            }
        }
        let app = app.clone();
        let session = session.id.clone();
        let request = request.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let state = app.state::<AppState>();
            let _mutation = state
                .plugins
                .mutation
                .try_lock()
                .map_err(|_| HostError::new("CONFLICT", "正在更改插件，请稍后执行系统动作"))?;
            bridge::ensure_active(&app, &session, &request)?;
            native(&options.action)?;
            Ok(Value::Null)
        })
        .await
        .map_err(|_| HostError::new("IO_ERROR", "系统动作任务异常结束"))?
    }
}

#[cfg(windows)]
fn native(action: &str) -> HostResult<()> {
    use windows_sys::Win32::{
        Foundation::*,
        Security::*,
        System::{
            Power::SetSuspendState,
            Shutdown::LockWorkStation,
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
        UI::Shell::*,
    };
    let failed = || HostError::new("OS_PERMISSION_DENIED", "系统拒绝此动作，或当前设备不支持它");
    unsafe {
        match action {
            "lock" => {
                if LockWorkStation() == 0 {
                    Err(failed())
                } else {
                    Ok(())
                }
            }
            "empty-recycle-bin" => {
                if SHEmptyRecycleBinW(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
                ) < 0
                {
                    Err(HostError::new(
                        "IO_ERROR",
                        "回收站清空失败，可能有文件正在使用",
                    ))
                } else {
                    Ok(())
                }
            }
            "sleep" => {
                let mut token = std::ptr::null_mut();
                if OpenProcessToken(
                    GetCurrentProcess(),
                    TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                    &mut token,
                ) == 0
                {
                    return Err(failed());
                }
                let result = (|| {
                    let mut luid = LUID::default();
                    if LookupPrivilegeValueW(std::ptr::null(), SE_SHUTDOWN_NAME, &mut luid) == 0 {
                        return Err(failed());
                    }
                    let privileges = TOKEN_PRIVILEGES {
                        PrivilegeCount: 1,
                        Privileges: [LUID_AND_ATTRIBUTES {
                            Luid: luid,
                            Attributes: SE_PRIVILEGE_ENABLED,
                        }],
                    };
                    let mut previous = TOKEN_PRIVILEGES::default();
                    let mut size = 0;
                    if AdjustTokenPrivileges(
                        token,
                        0,
                        &privileges,
                        std::mem::size_of::<TOKEN_PRIVILEGES>() as u32,
                        &mut previous,
                        &mut size,
                    ) == 0
                        || GetLastError() == ERROR_NOT_ALL_ASSIGNED
                    {
                        return Err(failed());
                    }
                    let accepted = SetSuspendState(false, false, false);
                    let restored = AdjustTokenPrivileges(
                        token,
                        0,
                        &previous,
                        0,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    ) != 0;
                    if !restored {
                        Err(HostError::new(
                            "IO_ERROR",
                            "系统动作已提交，但临时权限恢复失败，请重启 Sol",
                        ))
                    } else if accepted {
                        Ok(())
                    } else {
                        Err(failed())
                    }
                })();
                CloseHandle(token);
                result
            }
            _ => permission(action).map(|_| ()),
        }
    }
}

#[cfg(target_os = "macos")]
fn native(action: &str) -> HostResult<()> {
    use std::process::{Command, Stdio};
    // 只执行宿主固定的系统脚本，没有插件提供的程序、脚本或参数。
    let mut command = match action {
        "sleep" => {
            let mut command = Command::new("/usr/bin/pmset");
            command.arg("sleepnow");
            command
        }
        "lock" | "empty-recycle-bin" => {
            let script = if action == "lock" {
                "with timeout of 30 seconds\ntell application \"System Events\" to key code 12 using {control down, command down}\nend timeout"
            } else {
                "with timeout of 30 seconds\ntell application \"Finder\" to empty trash\nend timeout"
            };
            let mut command = Command::new("/usr/bin/osascript");
            command.args(["-e", script]);
            command
        }
        _ => return permission(action).map(|_| ()),
    };
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| HostError::new("IO_ERROR", "系统动作提交失败"))?;
    if status.success() {
        Ok(())
    } else {
        Err(HostError::new(
            "OS_PERMISSION_DENIED",
            "系统拒绝此动作，请检查辅助功能、自动化权限或目标状态",
        ))
    }
}

#[cfg(target_os = "linux")]
fn native(action: &str) -> HostResult<()> {
    use dbus::{Path, blocking::Connection};
    use std::{
        process::{Command, Stdio},
        time::Duration,
    };
    if action == "empty-recycle-bin" {
        let status = Command::new("/usr/bin/gio")
            .args(["trash", "--empty"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| HostError::new("UNSUPPORTED_FEATURE", "当前桌面未提供 GIO 回收站服务"))?;
        return if status.success() {
            Ok(())
        } else {
            Err(HostError::new(
                "IO_ERROR",
                "回收站清空失败，可能有文件正在使用",
            ))
        };
    }
    let connection =
        Connection::new_system().map_err(|_| HostError::new("IO_ERROR", "无法连接系统会话服务"))?;
    let manager = connection.with_proxy(
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        Duration::from_secs(30),
    );
    let result: Result<(), dbus::Error> = match action {
        "lock" => {
            let (path,): (Path<'static>,) = manager
                .method_call(
                    "org.freedesktop.login1.Manager",
                    "GetSessionByPID",
                    (std::process::id(),),
                )
                .map_err(|_| {
                    HostError::new("TARGET_UNAVAILABLE", "当前进程不属于可锁定的桌面会话")
                })?;
            connection
                .with_proxy("org.freedesktop.login1", path, Duration::from_secs(30))
                .method_call("org.freedesktop.login1.Session", "Lock", ())
        }
        "sleep" => manager.method_call("org.freedesktop.login1.Manager", "Suspend", (true,)),
        _ => return permission(action).map(|_| ()),
    };
    result.map_err(|_| {
        HostError::new(
            "OS_PERMISSION_DENIED",
            "系统会话服务拒绝此动作，或当前设备不支持它",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_actions_have_distinct_permissions_and_reject_arbitrary_commands() {
        assert_eq!(permission("lock").unwrap(), "system:lock");
        assert_eq!(permission("sleep").unwrap(), "system:sleep");
        assert_eq!(
            permission("empty-recycle-bin").unwrap(),
            "system:empty-recycle-bin"
        );
        for action in ["cmd", "shutdown", "rm -rf /", "lock; sleep", "LOCK"] {
            assert!(permission(action).is_err());
        }
        assert!(
            serde_json::from_value::<Options>(
                serde_json::json!({"action":"lock","command":"anything"})
            )
            .is_err()
        );
    }
}
