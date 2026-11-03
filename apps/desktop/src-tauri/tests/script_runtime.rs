use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

fn temp_plugin() -> std::path::PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("sol-script-runtime-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn bridge_line(line: &str) -> Value {
    let frame: Value = serde_json::from_str(line).unwrap();
    assert_eq!(frame["type"], "bridge");
    frame
}

#[test]
fn script_helper_handshakes_invokes_and_completes() {
    let dir = temp_plugin();
    let entry = dir.join("runtime.js");
    std::fs::write(
        &entry,
        r#"
globalThis.__SOL_SCRIPT_DISPATCH__ = function (payload) {
  const context = payload.context;
  __SOL_SCRIPT_BRIDGE__.invoke({
    requestId: "toast",
    invocationId: context.invocationId,
    method: "ui.toast",
    params: { options: { message: "ok" } }
  });
  __SOL_SCRIPT_BRIDGE__.invoke({
    requestId: "complete",
    invocationId: context.invocationId,
    method: "commands.complete",
    params: { data: { ok: true } }
  });
};
__SOL_SCRIPT_BRIDGE__.invoke({
  requestId: "ready",
  method: "commands.ready",
  params: { handlers: ["run"], apiVersion: 2, sdkVersion: "test" }
});
"#,
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_sol-plugin-runtime"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();

    writeln!(
        stdin,
        "{}",
        json!({
            "type": "init",
            "pluginId": "dev.test.script",
            "pluginDir": dir.to_string_lossy(),
            "entry": entry.to_string_lossy(),
            "apiVersion": 2
        })
    )
    .unwrap();

    let ready = bridge_line(&lines.next().unwrap().unwrap());
    assert_eq!(ready["request"]["method"], "commands.ready");
    let ready_id = ready["request"]["requestId"].as_str().unwrap();
    writeln!(
        stdin,
        "{}",
        json!({ "requestId": ready_id, "ok": true, "result": null })
    )
    .unwrap();

    writeln!(
        stdin,
        "{}",
        json!({
            "type": "invoke",
            "context": {
                "invocationId": "inv-1",
                "sessionId": "rt-1",
                "commandId": "dev.test.script:run",
                "commandCode": "run",
                "query": "",
                "trigger": "launcher"
            }
        })
    )
    .unwrap();

    let toast = bridge_line(&lines.next().unwrap().unwrap());
    assert_eq!(toast["request"]["method"], "ui.toast");
    let toast_id = toast["request"]["requestId"].as_str().unwrap();
    writeln!(
        stdin,
        "{}",
        json!({ "requestId": toast_id, "ok": true, "result": null })
    )
    .unwrap();

    let complete = bridge_line(&lines.next().unwrap().unwrap());
    assert_eq!(complete["request"]["method"], "commands.complete");
    let complete_id = complete["request"]["requestId"].as_str().unwrap();
    writeln!(
        stdin,
        "{}",
        json!({ "requestId": complete_id, "ok": true, "result": null })
    )
    .unwrap();

    let status = child.wait().unwrap();
    assert!(status.success(), "helper 应正常退出：{status}");
}

#[test]
fn built_script_demo_runs_through_the_sdk_bridge() {
    let plugin_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/demo-script");
    let entry = plugin_dir.join("dist/index.js");
    if !entry.exists() {
        return;
    }

    let mut child = Command::new(env!("CARGO_BIN_EXE_sol-plugin-runtime"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();

    writeln!(
        stdin,
        "{}",
        json!({
            "type": "init",
            "pluginId": "dev.sol.demo-script",
            "pluginDir": plugin_dir.to_string_lossy(),
            "entry": entry.to_string_lossy(),
            "apiVersion": 2
        })
    )
    .unwrap();

    let ready = bridge_line(&lines.next().unwrap().unwrap());
    assert_eq!(ready["request"]["method"], "commands.ready");
    let handlers = ready["request"]["params"]["handlers"].as_array().unwrap();
    assert!(handlers.iter().any(|handler| handler == "echo"));
    let ready_id = ready["request"]["requestId"].as_str().unwrap();
    writeln!(
        stdin,
        "{}",
        json!({ "requestId": ready_id, "ok": true, "result": null })
    )
    .unwrap();

    writeln!(
        stdin,
        "{}",
        json!({
            "type": "invoke",
            "context": {
                "invocationId": "inv-demo",
                "sessionId": "rt-demo",
                "commandId": "dev.sol.demo-script:echo",
                "commandCode": "echo",
                "handler": "echo",
                "query": "hello",
                "trigger": "launcher"
            }
        })
    )
    .unwrap();

    let mut methods = Vec::new();
    for _ in 0..6 {
        let frame = bridge_line(&lines.next().unwrap().unwrap());
        let method = frame["request"]["method"].as_str().unwrap().to_string();
        let request_id = frame["request"]["requestId"].as_str().unwrap().to_string();
        methods.push(method.clone());
        let result = if method == "settings.get" {
            json!({ "revision": 0, "values": { "greeting": "你好" } })
        } else {
            Value::Null
        };
        writeln!(
            stdin,
            "{}",
            json!({ "requestId": request_id, "ok": true, "result": result })
        )
        .unwrap();
        if method == "commands.complete" {
            break;
        }
    }
    assert!(methods.iter().any(|method| method == "storage.set"));
    assert!(methods.iter().any(|method| method == "ui.toast"));
    assert!(methods.iter().any(|method| method == "commands.complete"));

    let status = child.wait().unwrap();
    assert!(status.success(), "script demo 应正常退出：{status}");
}
