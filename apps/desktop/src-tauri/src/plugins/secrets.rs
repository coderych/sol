use super::{
    config,
    manifest::{Manifest, validate_schema},
};
use crate::{
    error::{HostError, HostResult},
    state::AppState,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, path::Path};
use tauri::{AppHandle, Emitter, Manager};

fn unavailable() -> HostError {
    HostError::new("IO_ERROR", "系统凭据服务不可用，未使用明文存储")
}

fn namespace(root: &Path) -> String {
    let path = root
        .canonicalize()
        .unwrap_or_else(|_| root.into())
        .to_string_lossy()
        .into_owned();
    #[cfg(windows)]
    let path = path.to_lowercase();
    let hash: String = Sha256::digest(path.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("Sol/plugins/{hash}/")
}
fn prefix(root: &Path, plugin: &str) -> String {
    format!("{}{plugin}/", namespace(root))
}
fn target(root: &Path, plugin: &str, reference: &str) -> HostResult<String> {
    if !config::valid_reference(reference) {
        return Err(unavailable());
    }
    Ok(format!("{}{reference}", prefix(root, plugin)))
}

#[cfg(windows)]
mod vault {
    use super::*;
    use std::sync::{Mutex, MutexGuard};
    use windows_sys::Win32::{
        Foundation::{ERROR_NOT_FOUND, GetLastError},
        Security::Credentials::*,
    };

    // Windows 用户凭据库并发写入/删除时会丢失独立目标；在宿主内串行执行原生调用。
    static ACCESS: Mutex<()> = Mutex::new(());
    fn access() -> MutexGuard<'static, ()> {
        ACCESS.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }
    struct Credential(*mut CREDENTIALW);
    impl Drop for Credential {
        fn drop(&mut self) {
            // CredReadW 返回的分配只交回 CredFree；读取已在 guard 生命周期内完成。
            unsafe {
                CredFree(self.0.cast());
            }
        }
    }
    fn open(name: &str) -> HostResult<Option<Credential>> {
        let name = wide(name);
        let mut credential = std::ptr::null_mut();
        // NUL 结尾名称和输出指针在调用期间有效。
        if unsafe { CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) } == 0 {
            return if unsafe { GetLastError() } == ERROR_NOT_FOUND {
                Ok(None)
            } else {
                Err(unavailable())
            };
        }
        Ok(Some(Credential(credential)))
    }
    pub fn has(name: &str) -> HostResult<bool> {
        let _access = access();
        Ok(open(name)?.is_some())
    }
    pub fn read(name: &str) -> HostResult<Option<String>> {
        let _access = access();
        let Some(credential) = open(name)? else {
            return Ok(None);
        };
        // 原生结构及 blob 由 guard 保持有效，尺寸受 Windows 凭据上限约束。
        let credential = unsafe { &*credential.0 };
        if credential.CredentialBlobSize > CRED_MAX_CREDENTIAL_BLOB_SIZE {
            return Err(unavailable());
        }
        let bytes = if credential.CredentialBlobSize == 0 {
            &[]
        } else {
            unsafe {
                std::slice::from_raw_parts(
                    credential.CredentialBlob,
                    credential.CredentialBlobSize as usize,
                )
            }
        };
        String::from_utf8(bytes.to_vec())
            .map(Some)
            .map_err(|_| unavailable())
    }
    pub fn write(name: &str, value: &str) -> HostResult<()> {
        let _access = access();
        let mut name = wide(name);
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: name.as_mut_ptr(),
            CredentialBlobSize: value.len() as u32,
            CredentialBlob: value.as_ptr().cast_mut(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // CredWriteW 同步复制 UTF-8 blob，不保存指针；内容不进入普通文件或日志。
        if unsafe { CredWriteW(&credential, 0) } == 0 {
            Err(unavailable())
        } else {
            Ok(())
        }
    }
    pub fn remove(name: &str) -> HostResult<()> {
        let _access = access();
        let name = wide(name);
        if unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) } != 0
            || unsafe { GetLastError() } == ERROR_NOT_FOUND
        {
            Ok(())
        } else {
            Err(unavailable())
        }
    }
    pub fn list(prefix: &str) -> HostResult<Vec<String>> {
        let _access = access();
        let filter = wide(&format!("{prefix}*"));
        let mut count = 0;
        let mut credentials = std::ptr::null_mut();
        if unsafe { CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut credentials) } == 0 {
            return if unsafe { GetLastError() } == ERROR_NOT_FOUND {
                Ok(vec![])
            } else {
                Err(unavailable())
            };
        }
        let mut names = Vec::new();
        // 数组、结构和名称由同一原生分配持有；只复制名称，不复制秘密。
        for pointer in unsafe { std::slice::from_raw_parts(credentials, count as usize) } {
            let name = unsafe { (**pointer).TargetName };
            let mut length = 0;
            while length < 32768 && unsafe { *name.add(length) } != 0 {
                length += 1;
            }
            if length < 32768
                && let Ok(name) =
                    String::from_utf16(unsafe { std::slice::from_raw_parts(name, length) })
            {
                names.push(name);
            }
        }
        unsafe {
            CredFree(credentials.cast());
        }
        Ok(names)
    }
}
#[cfg(target_os = "macos")]
#[path = "secrets/macos.rs"]
mod vault;
#[cfg(target_os = "linux")]
#[path = "secrets/linux.rs"]
mod vault;
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod vault {
    use super::*;
    fn unsupported() -> HostError {
        HostError::new("UNSUPPORTED_PLATFORM", "此平台尚未提供系统凭据服务")
    }
    pub fn has(_: &str) -> HostResult<bool> {
        Err(unsupported())
    }
    pub fn read(_: &str) -> HostResult<Option<String>> {
        Err(unsupported())
    }
    pub fn write(_: &str, _: &str) -> HostResult<()> {
        Err(unsupported())
    }
    pub fn remove(_: &str) -> HostResult<()> {
        Err(unsupported())
    }
    pub fn list(_: &str) -> HostResult<Vec<String>> {
        Err(unsupported())
    }
}

/// 账号会话与插件凭据共用系统凭据服务；命名空间由调用方区分。
pub(crate) fn vault_read(name: &str) -> HostResult<Option<String>> {
    vault::read(name)
}

pub(crate) fn vault_write(name: &str, value: &str) -> HostResult<()> {
    vault::write(name, value)
}

pub(crate) fn vault_remove(name: &str) -> HostResult<()> {
    vault::remove(name)
}

fn declared(manifest: &Manifest, field: &str) -> HostResult<()> {
    config::secret_schema(&manifest.settings_schema, field)
        .map(|_| ())
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "凭据字段未在插件 schema 中声明"))
}
pub fn has(
    root: &Path,
    manifest: &Manifest,
    document: &config::Document,
    field: &str,
) -> HostResult<bool> {
    declared(manifest, field)?;
    match document.secret_refs.get(field) {
        Some(reference) => vault::has(&target(root, &manifest.id, reference)?),
        None => Ok(false),
    }
}
pub fn get(
    root: &Path,
    manifest: &Manifest,
    document: &config::Document,
    field: &str,
) -> HostResult<Option<String>> {
    declared(manifest, field)?;
    match document.secret_refs.get(field) {
        Some(reference) => vault::read(&target(root, &manifest.id, reference)?),
        None => Ok(None),
    }
}

pub fn save(
    root: &Path,
    manifest: &Manifest,
    current: &config::Document,
    field: &str,
    value: Option<&str>,
) -> HostResult<config::Document> {
    declared(manifest, field)?;
    config::check_current(root, manifest, current)?;
    let mut next = current.clone();
    next.revision = next.revision.checked_add(1).ok_or_else(unavailable)?;
    let created = if let Some(value) = value {
        if value.len() > 2560 {
            return Err(HostError::new("QUOTA_EXCEEDED", "凭据超过 2560 字节"));
        }
        validate_schema(
            config::secret_schema(&manifest.settings_schema, field).unwrap(),
            &json!(value),
        )?;
        let reference = uuid::Uuid::new_v4().to_string();
        let name = target(root, &manifest.id, &reference)?;
        vault::write(&name, value)?;
        next.secret_refs.insert(field.into(), reference);
        Some(name)
    } else {
        if next.secret_refs.remove(field).is_none() {
            return Ok(current.clone());
        }
        None
    };
    if let Err(error) = config::persist(root, manifest, current, &next) {
        if let Some(name) = created
            && crate::config_write::ensure_clear(
                root,
                crate::config_write::Item::Plugin(&manifest.id),
            )
            .is_ok()
            && vault::remove(&name).is_err()
        {
            log::warn!("本次孤立凭据清理失败，将在下次启动重试");
        }
        return Err(error);
    }
    Ok(next)
}

pub fn cleanup(root: &Path, document: &config::Document) -> HostResult<()> {
    if !cfg!(any(windows, target_os = "macos", target_os = "linux"))
        && document.secret_refs.is_empty()
    {
        return Ok(());
    }
    let prefix = prefix(root, &document.plugin_id);
    let retained: HashSet<_> = document
        .secret_refs
        .values()
        .map(|reference| target(root, &document.plugin_id, reference))
        .collect::<HostResult<_>>()?;
    for name in vault::list(&prefix)? {
        if name
            .strip_prefix(&prefix)
            .is_some_and(|reference| uuid::Uuid::parse_str(reference).is_ok())
            && !retained.contains(&name)
        {
            vault::remove(&name)?;
        }
    }
    Ok(())
}

pub fn recover(root: &Path) -> HostResult<()> {
    if !cfg!(any(windows, target_os = "macos", target_os = "linux")) {
        return Ok(());
    }
    let namespace = namespace(root);
    let mut failed = false;
    for name in vault::list(&namespace)? {
        let Some((plugin, reference)) = name
            .strip_prefix(&namespace)
            .and_then(|name| name.split_once('/'))
        else {
            continue;
        };
        if uuid::Uuid::parse_str(reference).is_err()
            || plugin.len() > 160
            || !plugin.split('.').all(|part| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            })
        {
            continue;
        }
        let file = config::path(root, plugin);
        if crate::config_write::ensure_clear(root, crate::config_write::Item::Plugin(plugin))
            .is_err()
            || super::uninstall::ensure_ready(root, plugin).is_err()
        {
            failed = true;
            continue;
        }
        let retained = if file.exists() {
            // 损坏文档无法证明引用缺失，保留此插件全部凭据。
            match config::read(&file) {
                Ok(document) if document.plugin_id == plugin => document
                    .secret_refs
                    .values()
                    .any(|value| value == reference),
                _ => {
                    failed = true;
                    continue;
                }
            }
        } else {
            false
        };
        if !retained && vault::remove(&name).is_err() {
            failed = true;
        }
    }
    if failed { Err(unavailable()) } else { Ok(()) }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    Has,
    Set,
    Remove,
}

pub async fn read(
    app: &AppHandle,
    plugin_id: &str,
    field: &str,
    reveal: bool,
) -> HostResult<Value> {
    let state = app.state::<AppState>();
    let _mutation = state.plugins.mutation.lock().await;
    super::recover_settings(app, plugin_id)?;
    let plugin = super::installed(app, plugin_id)?;
    if reveal {
        if !plugin.enabled
            || !plugin
                .permissions
                .iter()
                .any(|permission| permission == "secrets:read")
        {
            return Err(HostError::new("PERMISSION_DENIED", "未授权读取凭据"));
        }
        Ok(json!(get(
            &crate::paths::root(),
            &plugin.package.manifest,
            &plugin.document,
            field
        )?))
    } else {
        Ok(json!(has(
            &crate::paths::root(),
            &plugin.package.manifest,
            &plugin.document,
            field
        )?))
    }
}

pub fn change(
    app: &AppHandle,
    plugin_id: &str,
    field: &str,
    value: Option<&str>,
) -> HostResult<Value> {
    let state = app.state::<AppState>();
    let _mutation = state
        .plugins
        .mutation
        .try_lock()
        .map_err(|_| HostError::new("CONFLICT", "正在更改插件，请稍后保存凭据"))?;
    super::recover_settings(app, plugin_id)?;
    let plugin = super::installed(app, plugin_id)?;
    let document = save(
        &crate::paths::root(),
        &plugin.package.manifest,
        &plugin.document,
        field,
        value,
    )?;
    let snapshot = json!({"revision":document.revision,"values":document.values});
    state
        .plugins
        .installed
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(plugin_id)
        .ok_or_else(|| HostError::new("NOT_FOUND", "插件已移除"))?
        .document = document.clone();
    super::sessions::broadcast_plugin(app, plugin_id, "settings", &snapshot);
    let _ = app.emit("plugins:changed", ());
    // 已提交的引用是唯一有效凭据；删除旧项失败明确返回，并由重试或启动恢复继续清理。
    cleanup(&crate::paths::root(), &document)?;
    Ok(snapshot)
}

#[tauri::command]
pub async fn plugins_secret(
    app: AppHandle,
    webview: tauri::Webview,
    plugin_id: String,
    field: String,
    action: Action,
    value: Option<String>,
) -> HostResult<Value> {
    super::host_only(&webview)?;
    match action {
        Action::Has => read(&app, &plugin_id, &field, false).await,
        Action::Set => change(
            &app,
            &plugin_id,
            &field,
            Some(
                value
                    .as_deref()
                    .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "缺少凭据值"))?,
            ),
        ),
        Action::Remove => change(&app, &plugin_id, &field, None),
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(super::super::id("sol-credential-test"));
            std::fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            for name in vault::list(&namespace(&self.0)).unwrap_or_default() {
                let _ = vault::remove(&name);
            }
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn manifest() -> Manifest {
        serde_json::from_value(json!({"engines":{"sol":"^0.1.0"},"id":"com.example.credentials","name":"fixture","version":"0.1.0","icon":"assets/icon.png","permissions":[],"commands":[],
            "settingsSchema":{"type":"object","properties":{"prefix":{"type":"string"},"service":{"type":"object","properties":{"token":{"type":"string","minLength":1,"writeOnly":true,"x-sol-secret":true}},"additionalProperties":false}},"required":["prefix"],"additionalProperties":false},
            "settingsDefaults":{"prefix":""}})).unwrap()
    }

    #[test]
    fn concurrent_native_credentials_preserve_each_independent_target() {
        let barrier = std::sync::Barrier::new(8);
        let fixtures: Vec<_> = (0..8).map(|_| Fixture::new()).collect();
        std::thread::scope(|scope| {
            let workers: Vec<_> = fixtures
                .into_iter()
                .map(|fixture| {
                    let barrier = &barrier;
                    scope.spawn(move || {
                        barrier.wait();
                        let manifest = manifest();
                        let mut document = config::load(&fixture.0, &manifest).unwrap();
                        let mut missing = Vec::new();
                        for _ in 0..8 {
                            document = save(
                                &fixture.0,
                                &manifest,
                                &document,
                                "service.token",
                                Some("concurrent fixture"),
                            )
                            .unwrap();
                            let name = target(
                                &fixture.0,
                                &manifest.id,
                                &document.secret_refs["service.token"],
                            )
                            .unwrap();
                            if !vault::has(&name).unwrap() {
                                missing.push(name);
                            }
                            cleanup(&fixture.0, &document).unwrap();
                        }
                        missing
                    })
                })
                .collect();
            let missing: Vec<_> = workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap())
                .collect();
            assert!(
                missing.is_empty(),
                "newly written targets missing: {missing:?}"
            );
        });
    }

    #[test]
    fn native_credentials_survive_reset_and_never_enter_the_configuration() {
        let fixture = Fixture::new();
        let other_root = Fixture::new();
        let manifest = manifest();
        let initial = config::load(&fixture.0, &manifest).unwrap();
        let secret = "仅测试的密钥-123";
        let saved = save(
            &fixture.0,
            &manifest,
            &initial,
            "service.token",
            Some(secret),
        )
        .unwrap();
        assert!(has(&fixture.0, &manifest, &saved, "service.token").unwrap());
        assert_eq!(
            get(&fixture.0, &manifest, &saved, "service.token")
                .unwrap()
                .as_deref(),
            Some(secret)
        );
        assert!(!has(&other_root.0, &manifest, &saved, "service.token").unwrap());
        let mut other_plugin = manifest.clone();
        other_plugin.id = "com.example.other".into();
        assert_eq!(
            get(&fixture.0, &other_plugin, &saved, "service.token").unwrap(),
            None
        );
        let ordinary = config::save(
            &fixture.0,
            &manifest,
            &saved,
            &json!({"prefix":"changed"}),
            saved.revision,
        )
        .unwrap();
        let reset = config::save(
            &fixture.0,
            &manifest,
            &ordinary,
            &manifest.settings_defaults,
            ordinary.revision,
        )
        .unwrap();
        assert_eq!(
            get(&fixture.0, &manifest, &reset, "service.token")
                .unwrap()
                .as_deref(),
            Some(secret)
        );
        let serialized = std::fs::read_to_string(config::path(&fixture.0, &manifest.id)).unwrap();
        assert!(!serialized.contains(secret));
        assert_eq!(reset.secret_refs.len(), 1);
        let removed = save(&fixture.0, &manifest, &reset, "service.token", None).unwrap();
        cleanup(&fixture.0, &removed).unwrap();
        assert!(!has(&fixture.0, &manifest, &removed, "service.token").unwrap());
        assert!(
            vault::list(&prefix(&fixture.0, &manifest.id))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            save(&fixture.0, &manifest, &removed, "service.token", None).unwrap(),
            removed
        );
        assert_eq!(
            save(&fixture.0, &manifest, &removed, "undeclared", Some(secret))
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn reference_write_failure_preserves_journal_credential_until_forward_recovery() {
        let fixture = Fixture::new();
        let manifest = manifest();
        let initial = config::load(&fixture.0, &manifest).unwrap();
        let saved = save(
            &fixture.0,
            &manifest,
            &initial,
            "service.token",
            Some("old-secret"),
        )
        .unwrap();
        let file = config::path(&fixture.0, &manifest.id);
        let before = std::fs::read(&file).unwrap();
        let names = vault::list(&prefix(&fixture.0, &manifest.id)).unwrap();
        // Allow reads but deny replacement: validation succeeds, atomic publication fails.
        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();
        assert_eq!(
            save(
                &fixture.0,
                &manifest,
                &saved,
                "service.token",
                Some("new-secret")
            )
            .unwrap_err()
            .code,
            "IO_ERROR"
        );
        drop(locked);
        assert_eq!(std::fs::read(&file).unwrap(), before);
        assert_eq!(
            vault::list(&prefix(&fixture.0, &manifest.id))
                .unwrap()
                .len(),
            names.len() + 1
        );
        assert_eq!(
            get(&fixture.0, &manifest, &saved, "service.token")
                .unwrap()
                .as_deref(),
            Some("old-secret")
        );
        assert!(recover(&fixture.0).is_err());
        let recovered = config::load(&fixture.0, &manifest).unwrap();
        assert_eq!(recovered.revision, saved.revision + 1);
        assert_eq!(
            get(&fixture.0, &manifest, &recovered, "service.token")
                .unwrap()
                .as_deref(),
            Some("new-secret")
        );
        recover(&fixture.0).unwrap();
        assert_eq!(
            vault::list(&prefix(&fixture.0, &manifest.id))
                .unwrap()
                .len(),
            names.len()
        );
    }

    #[test]
    fn recovery_removes_only_orphans_and_preserves_keys_with_unreadable_references() {
        let fixture = Fixture::new();
        let manifest = manifest();
        let initial = config::load(&fixture.0, &manifest).unwrap();
        let saved = save(
            &fixture.0,
            &manifest,
            &initial,
            "service.token",
            Some("retained"),
        )
        .unwrap();
        let orphan = target(&fixture.0, &manifest.id, &uuid::Uuid::new_v4().to_string()).unwrap();
        let first_write = target(
            &fixture.0,
            "com.example.never-saved",
            &uuid::Uuid::new_v4().to_string(),
        )
        .unwrap();
        vault::write(&orphan, "orphan").unwrap();
        vault::write(&first_write, "no config committed").unwrap();
        recover(&fixture.0).unwrap();
        assert!(!vault::has(&orphan).unwrap());
        assert!(!vault::has(&first_write).unwrap());
        assert!(has(&fixture.0, &manifest, &saved, "service.token").unwrap());
        std::fs::write(config::path(&fixture.0, &manifest.id), "broken JSON").unwrap();
        assert!(recover(&fixture.0).is_err());
        assert!(has(&fixture.0, &manifest, &saved, "service.token").unwrap());
    }
}
