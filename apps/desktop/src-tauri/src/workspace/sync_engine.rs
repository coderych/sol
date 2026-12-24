use super::client::{CLIPBOARD_BLOBS_BUCKET, PLUGIN_PACKAGES_BUCKET, SupabaseClient};
use super::store::{AccountPrefs, LocalStore, StoredIssue, join_record_key};
use super::types::{
    AdoptDeviceResult, Area, AuthSession, GLOBAL_SCOPE, GZIP_COMPRESS_THRESHOLD,
    MAX_CLIPBOARD_BLOB_BYTES, MAX_PLUGIN_PACKAGE_BYTES, MAX_SYNC_TEXT_BYTES, SyncChangePayload,
    WorkspaceDecision, device_scope,
};
use crate::clipboard::history::{Content, StoredImage, StoredPath};
use crate::error::{HostError, HostResult};
use crate::settings::Settings;
use crate::state::AppState;
use base64::Engine;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use tauri::{AppHandle, Manager};

/// 跨设备共享的普通应用设置单键。
const GLOBAL_PREF_KEYS: &[&str] = &[
    "theme",
    "language",
    "displayMode",
    "blurPolicy",
    "blurDelayMs",
    "autoPasteSeconds",
    "clearQueryAfterLaunch",
    "spaceToOpen",
    "clearSearchIdle",
    "returnToSearch",
    "pluginReturnSeconds",
    "pluginSessionIdleMinutes",
    "clipboardHistory",
    "showHotkeyHint",
    "showResultPath",
    "showHostCommands",
    "showRecent",
    "maxResults",
    "animationsEnabled",
    "placeholder",
];

/// 仅当前设备同步的应用设置单键（快捷键、本地搜索目录、窗口布局、自启、日志级别）。
const DEVICE_PREF_KEYS: &[&str] = &[
    "hotkey",
    "quickActions",
    "fileSearchEnabled",
    "fileSearchDirectories",
    "autostart",
    "alwaysOnTop",
    "windowPosition",
    "windowTop",
    "logLevel",
];

const PUSH_BATCH_MAX_ITEMS: usize = 50;
const PUSH_BATCH_MAX_BYTES: usize = 4 * 1024 * 1024;
const CLIPBOARD_SYNC_LIMIT: i64 = 500;
const GZIP_ENCODING_TAG: &str = "gzip-base64";

pub struct SyncOutcome {
    pub clipboard_updated: bool,
}

type ScopedKey = (String, String); // (scope, record_key)

#[derive(Clone, Debug)]
struct LocalPackageRef {
    path: PathBuf,
    sha256: String,
    byte_size: u64,
    plugin_id: String,
    version: String,
}

#[derive(Clone, Debug)]
struct LocalBlobRef {
    sha256: String,
    role: String, // "image" | "file"
    mime_type: String,
    byte_size: usize,
    file_path: PathBuf,
}

#[derive(Clone, Debug)]
struct LocalItem {
    value: Value,
    updated_at: i64,
}

#[derive(Default)]
struct LocalAreaState {
    items: BTreeMap<ScopedKey, LocalItem>,
    /// 本机跳过同步的键（如开发态插件包、超过 1 MiB 剪贴板或未开启剪贴板文件），不能被当成删除。
    skipped: HashSet<ScopedKey>,
    packages: HashMap<String, LocalPackageRef>,
    blobs: HashMap<String, Vec<LocalBlobRef>>,
    explicit_removals: Vec<String>,
}

struct ParsedBaseline {
    seq: i64,
    deleted: bool,
    value: Option<Value>,
}

pub async fn run_sync(
    app: &AppHandle,
    root: &Path,
    client: &SupabaseClient,
    session: &AuthSession,
    prefs: &mut AccountPrefs,
    store: &LocalStore,
) -> HostResult<SyncOutcome> {
    if prefs.scopes.is_empty() {
        return Ok(SyncOutcome {
            clipboard_updated: false,
        });
    }

    let is_initial_sync = prefs.last_seq == 0;
    let own_device_scope = device_scope(&prefs.device_id);

    // 1. 拉取云端增量变更（优先处理插件安装包，再处理应用设置、插件设置、插件数据与剪贴板）
    let mut pulled = client
        .pull(
            &session.access_token,
            prefs.last_seq,
            &prefs.device_id,
            &prefs.scopes,
        )
        .await?;

    if pulled.full_resync_required {
        log::info!(
            "检测到云端墓碑已回收 (last_seq={} < min_seq={})，执行全量快照校准",
            prefs.last_seq,
            pulled.min_seq
        );
        store.clear_all_baselines(&prefs.account_id)?;
    }

    pulled.records.sort_by_key(|r| {
        let priority = match r.area {
            Area::Installations => 0,
            Area::Preferences => 1,
            Area::Options => 2,
            Area::Entries => 3,
            Area::Clipboard => 4,
        };
        (priority, r.seq)
    });

    let mut clipboard_updated = false;
    let mut local_cache: HashMap<Area, LocalAreaState> = HashMap::new();
    let mut baseline_cache: HashMap<Area, HashMap<ScopedKey, ParsedBaseline>> = HashMap::new();
    let default_settings_json =
        serde_json::to_value(Settings::default()).unwrap_or_else(|_| json!({}));

    // 2. 应用远端变更到本地
    for record in &pulled.records {
        if let std::collections::hash_map::Entry::Vacant(entry) = local_cache.entry(record.area) {
            let state = read_local_area_async(
                app,
                root,
                record.area,
                &own_device_scope,
                prefs.clipboard_files,
            )
            .await?;
            entry.insert(state);
        }
        if let std::collections::hash_map::Entry::Vacant(entry) = baseline_cache.entry(record.area)
        {
            let map = baseline_as_map(store, &prefs.account_id, record.area)?;
            entry.insert(map);
        }

        let sk: ScopedKey = (record.scope.clone(), record.key.clone());
        let (local_item, local_skipped) = {
            let local_state = &local_cache[&record.area];
            (
                local_state.items.get(&sk).cloned(),
                local_state.skipped.contains(&sk),
            )
        };
        let local_val = local_item.as_ref().map(|i| &i.value);
        let base_entry = baseline_cache[&record.area].get(&sk);
        let base_val = base_entry.and_then(|b| b.value.as_ref());
        let remote_val = if record.deleted {
            None
        } else {
            record.value.as_ref()
        };

        if record.area == Area::Installations {
            if local_skipped {
                store.remove_issue(
                    &prefs.account_id,
                    &record.scope,
                    Area::Installations,
                    &record.key,
                )?;
                continue;
            }
            apply_remote_installation(
                app,
                root,
                client,
                session,
                store,
                &prefs.account_id,
                &record.scope,
                &record.key,
                record.seq,
                record.client_updated_at,
                local_val,
                base_val,
                remote_val,
                &own_device_scope,
            )
            .await?;
            continue;
        }

        if record.area == Area::Clipboard {
            if !prefs.clipboard_files
                && remote_val
                    .and_then(|v| v.get("kind"))
                    .and_then(Value::as_str)
                    == Some("paths")
            {
                // 本机未开启「剪贴板文件」，跳过文件类远端条目。
                continue;
            }
            match apply_remote_clipboard(root, client, session, &record.key, remote_val).await {
                Ok(()) => {
                    store.upsert_baseline(
                        &prefs.account_id,
                        &record.scope,
                        Area::Clipboard,
                        &record.key,
                        record.seq,
                        record.deleted,
                        remote_val,
                        record.client_updated_at,
                    )?;
                    if let Some(base_map) = baseline_cache.get_mut(&Area::Clipboard) {
                        base_map.insert(
                            sk.clone(),
                            ParsedBaseline {
                                seq: record.seq,
                                deleted: record.deleted,
                                value: remote_val.cloned(),
                            },
                        );
                    }
                    store.remove_issue(
                        &prefs.account_id,
                        &record.scope,
                        Area::Clipboard,
                        &record.key,
                    )?;
                    clipboard_updated = true;
                }
                Err(error) => {
                    log::warn!("应用云端剪贴板失败 ({}): {}", record.key, error.message);
                }
            }
            continue;
        }

        let local_is_untouched_default = is_initial_sync
            && base_val.is_none()
            && is_untouched_default(
                app,
                record.area,
                &record.key,
                local_val,
                &default_settings_json,
            );

        let local_changed = !local_skipped
            && !local_is_untouched_default
            && !values_effectively_equal(record.area, local_val, base_val);

        let same_as_remote = values_effectively_equal(record.area, local_val, remote_val);

        // Markdown 笔记正文并发修改：自动行级三方合并，重叠段落则自动生成冲突副本，永不阻塞同步
        if local_changed
            && !same_as_remote
            && record.area == Area::Entries
            && is_markdown_note_key(&record.key)
            && handle_markdown_concurrent_edit(
                root,
                &record.scope,
                &record.key,
                base_val,
                local_val,
                remote_val,
                record.seq,
                record.client_updated_at,
                store,
                &prefs.account_id,
            )
            .await?
        {
            if let Some(base_map) = baseline_cache.get_mut(&record.area) {
                base_map.insert(
                    sk.clone(),
                    ParsedBaseline {
                        seq: record.seq,
                        deleted: record.deleted,
                        value: remote_val.cloned(),
                    },
                );
            }
            store.remove_issue(&prefs.account_id, &record.scope, record.area, &record.key)?;
            continue;
        }

        // 其余常规设置、插件设置、KV：采用 LWW 收敛
        let local_ts = local_item.as_ref().map(|i| i.updated_at).unwrap_or(0);
        let should_adopt_remote =
            !local_changed || same_as_remote || record.client_updated_at >= local_ts;

        if should_adopt_remote {
            let applied = apply_remote_entry(
                app,
                root,
                client,
                session,
                &record.scope,
                record.area,
                &record.key,
                remote_val,
            )
            .await;

            match applied {
                Ok(true) => {
                    store.upsert_baseline(
                        &prefs.account_id,
                        &record.scope,
                        record.area,
                        &record.key,
                        record.seq,
                        record.deleted,
                        remote_val,
                        record.client_updated_at,
                    )?;
                    if let Some(base_map) = baseline_cache.get_mut(&record.area) {
                        base_map.insert(
                            sk,
                            ParsedBaseline {
                                seq: record.seq,
                                deleted: record.deleted,
                                value: remote_val.cloned(),
                            },
                        );
                    }
                    store.remove_issue(
                        &prefs.account_id,
                        &record.scope,
                        record.area,
                        &record.key,
                    )?;
                }
                Ok(false) => {
                    // 未实际落地（例如目标插件尚未安装）时不推进 baseline。
                }
                Err(error) => {
                    log::warn!(
                        "应用云端变更失败 ({:?} / {} / {}): {}",
                        record.area,
                        record.scope,
                        record.key,
                        error.message
                    );
                    store.upsert_issue(
                        &prefs.account_id,
                        &StoredIssue {
                            scope: record.scope.clone(),
                            area: record.area,
                            key: record.key.clone(),
                            revision: record.seq,
                            device_stamp: format!("local:{}", prefs.last_seq),
                            kind: "cannot_apply".to_string(),
                            device_summary: summarize_value(local_val),
                            cloud_summary: summarize_value(remote_val),
                            has_package: false,
                            remote_value_json: remote_val.map(|v| v.to_string()),
                        },
                    )?;
                }
            }
        }
    }

    if pulled.seq > prefs.last_seq {
        prefs.last_seq = pulled.seq;
    }

    // 3. 扫描本地变更准备推送
    let now_ms = crate::util::now_millis_i64();
    let mut non_clipboard_changes: Vec<SyncChangePayload> = Vec::new();
    let mut clipboard_changes: Vec<SyncChangePayload> = Vec::new();
    let mut packages_to_sync: Vec<LocalPackageRef> = Vec::new();
    let mut clipboard_blobs_by_key: HashMap<String, Vec<LocalBlobRef>> = HashMap::new();
    let mut pushed_clipboard_removals: Vec<String> = Vec::new();

    for &area in &prefs.scopes {
        let local_state =
            read_local_area_async(app, root, area, &own_device_scope, prefs.clipboard_files)
                .await?;
        let baseline_map = baseline_as_map(store, &prefs.account_id, area)?;
        let active_issues: HashSet<ScopedKey> = store
            .list_issues(&prefs.account_id)?
            .into_iter()
            .filter(|i| i.area == area && i.kind != "clipboard_quota")
            .map(|i| (i.scope, i.key))
            .collect();

        for (sk, item) in &local_state.items {
            if active_issues.contains(sk) {
                continue;
            }
            let (scope, key) = sk;
            let base = baseline_map.get(sk);
            let base_val = base.and_then(|b| b.value.as_ref());
            if values_effectively_equal(area, Some(&item.value), base_val) {
                continue;
            }
            if is_initial_sync
                && base.is_none()
                && is_untouched_default(app, area, key, Some(&item.value), &default_settings_json)
            {
                continue;
            }
            if area == Area::Installations
                && let Some(pkg) = local_state.packages.get(key)
            {
                packages_to_sync.push(pkg.clone());
            }
            if area == Area::Clipboard
                && let Some(item_blobs) = local_state.blobs.get(key)
            {
                clipboard_blobs_by_key.insert(key.clone(), item_blobs.clone());
            }
            let mode = if area == Area::Entries && is_markdown_note_key(key) {
                "optimistic"
            } else {
                "lww"
            };
            let payload = SyncChangePayload {
                scope: scope.clone(),
                area,
                key: key.clone(),
                base_seq: base.map(|b| b.seq).unwrap_or(0),
                deleted: false,
                value: Some(item.value.clone()),
                client_updated_at: if item.updated_at > 0 {
                    item.updated_at
                } else {
                    now_ms
                },
                mode,
            };
            if area == Area::Clipboard {
                clipboard_changes.push(payload);
            } else {
                non_clipboard_changes.push(payload);
            }
        }

        if area == Area::Clipboard {
            for clip_id in &local_state.explicit_removals {
                let sk = (GLOBAL_SCOPE.to_string(), clip_id.clone());
                if let Some(base) = baseline_map.get(&sk)
                    && !base.deleted
                {
                    clipboard_changes.push(SyncChangePayload {
                        scope: GLOBAL_SCOPE.to_string(),
                        area,
                        key: clip_id.clone(),
                        base_seq: base.seq,
                        deleted: true,
                        value: None,
                        client_updated_at: now_ms,
                        mode: "lww",
                    });
                }
                pushed_clipboard_removals.push(clip_id.clone());
            }
        } else {
            for (sk, base) in &baseline_map {
                if base.deleted
                    || local_state.items.contains_key(sk)
                    || local_state.skipped.contains(sk)
                    || active_issues.contains(sk)
                {
                    continue;
                }
                let (scope, key) = sk;
                non_clipboard_changes.push(SyncChangePayload {
                    scope: scope.clone(),
                    area,
                    key: key.clone(),
                    base_seq: base.seq,
                    deleted: true,
                    value: None,
                    client_updated_at: now_ms,
                    mode: "lww",
                });
            }
        }
    }

    // 4. 插件安装包去重上传到 Supabase Storage
    if !packages_to_sync.is_empty() {
        sync_plugin_packages(client, session, &packages_to_sync).await?;
    }

    // 5. 剪贴板图片/文件（<= 1 MiB）去重上传 + 1 GiB 满额自动淘汰
    clipboard_changes.sort_by(|a, b| {
        let rank = |c: &SyncChangePayload| {
            if c.deleted {
                (0u8, 0u8, i64::MAX)
            } else {
                let pinned = c
                    .value
                    .as_ref()
                    .and_then(|v| v.get("pinned"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let created_at = c
                    .value
                    .as_ref()
                    .and_then(|v| v.get("createdAt"))
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                (1u8, u8::from(!pinned), i64::MAX.saturating_sub(created_at))
            }
        };
        rank(a).cmp(&rank(b))
    });

    let admitted_clipboard = admit_and_upload_clipboard_changes(
        client,
        session,
        store,
        prefs,
        clipboard_changes,
        &clipboard_blobs_by_key,
    )
    .await?;

    let mut changes = non_clipboard_changes;
    changes.extend(admitted_clipboard);

    // 6. 分批推送到 Supabase Postgres
    if !changes.is_empty() {
        let device_name = hostname();
        let platform = std::env::consts::OS.to_string();
        let version = env!("CARGO_PKG_VERSION").to_string();
        let mut markdown_followup: Vec<SyncChangePayload> = Vec::new();

        for batch in chunk_changes(&changes) {
            let pushed = client
                .push(
                    &session.access_token,
                    &prefs.device_id,
                    &device_name,
                    &platform,
                    &version,
                    batch,
                )
                .await?;

            let change_map: HashMap<(String, Area, String), &SyncChangePayload> = batch
                .iter()
                .map(|c| ((c.scope.clone(), c.area, c.key.clone()), c))
                .collect();

            for applied in &pushed.applied {
                if let Some(orig) =
                    change_map.get(&(applied.scope.clone(), applied.area, applied.key.clone()))
                {
                    store.upsert_baseline(
                        &prefs.account_id,
                        &applied.scope,
                        applied.area,
                        &applied.key,
                        applied.seq,
                        orig.deleted,
                        orig.value.as_ref(),
                        orig.client_updated_at,
                    )?;
                    store.remove_issue(
                        &prefs.account_id,
                        &applied.scope,
                        applied.area,
                        &applied.key,
                    )?;
                }
            }

            // LWW 云端胜出：静默采纳云端版本，不弹人工冲突
            for superseded in &pushed.superseded {
                let remote_val = if superseded.remote_deleted {
                    None
                } else {
                    superseded.remote_value.as_ref()
                };
                if apply_remote_entry(
                    app,
                    root,
                    client,
                    session,
                    &superseded.scope,
                    superseded.area,
                    &superseded.key,
                    remote_val,
                )
                .await
                .unwrap_or(false)
                {
                    store.upsert_baseline(
                        &prefs.account_id,
                        &superseded.scope,
                        superseded.area,
                        &superseded.key,
                        superseded.remote_seq,
                        superseded.remote_deleted,
                        remote_val,
                        superseded.remote_updated_at,
                    )?;
                    if superseded.area == Area::Clipboard {
                        clipboard_updated = true;
                    }
                }
            }

            // 仅 Markdown 笔记使用 optimistic 模式，撞车时自动三方合并或生成冲突副本
            for conflict in &pushed.conflicts {
                let orig =
                    change_map.get(&(conflict.scope.clone(), conflict.area, conflict.key.clone()));
                let local_val = orig.and_then(|c| c.value.as_ref());
                let remote_val = if conflict.remote_deleted {
                    None
                } else {
                    conflict.remote_value.as_ref()
                };

                if conflict.area == Area::Entries && is_markdown_note_key(&conflict.key) {
                    let base_map = baseline_as_map(store, &prefs.account_id, Area::Entries)?;
                    let base_val = base_map
                        .get(&(conflict.scope.clone(), conflict.key.clone()))
                        .and_then(|b| b.value.as_ref());
                    let merged_to_push = handle_markdown_push_conflict(
                        root,
                        &conflict.scope,
                        &conflict.key,
                        base_val,
                        local_val,
                        remote_val,
                        conflict.remote_seq,
                        conflict.remote_updated_at,
                        store,
                        &prefs.account_id,
                    )
                    .await?;
                    if let Some(merged_val) = merged_to_push {
                        markdown_followup.push(SyncChangePayload {
                            scope: conflict.scope.clone(),
                            area: Area::Entries,
                            key: conflict.key.clone(),
                            base_seq: conflict.remote_seq,
                            deleted: false,
                            value: Some(merged_val),
                            client_updated_at: crate::util::now_millis_i64(),
                            mode: "optimistic",
                        });
                    }
                    continue;
                }

                store.upsert_issue(
                    &prefs.account_id,
                    &StoredIssue {
                        scope: conflict.scope.clone(),
                        area: conflict.area,
                        key: conflict.key.clone(),
                        revision: conflict.remote_seq,
                        device_stamp: format!("local:{}", prefs.last_seq),
                        kind: "conflict".to_string(),
                        device_summary: summarize_value(local_val),
                        cloud_summary: summarize_value(remote_val),
                        has_package: false,
                        remote_value_json: remote_val.map(|v| v.to_string()),
                    },
                )?;
            }

            if pushed.seq > prefs.last_seq {
                prefs.last_seq = pushed.seq;
            }
        }

        if !markdown_followup.is_empty() {
            let pushed = client
                .push(
                    &session.access_token,
                    &prefs.device_id,
                    &device_name,
                    &platform,
                    &version,
                    &markdown_followup,
                )
                .await?;
            let map: HashMap<(String, Area, String), &SyncChangePayload> = markdown_followup
                .iter()
                .map(|c| ((c.scope.clone(), c.area, c.key.clone()), c))
                .collect();
            for applied in &pushed.applied {
                if let Some(orig) =
                    map.get(&(applied.scope.clone(), applied.area, applied.key.clone()))
                {
                    store.upsert_baseline(
                        &prefs.account_id,
                        &applied.scope,
                        applied.area,
                        &applied.key,
                        applied.seq,
                        false,
                        orig.value.as_ref(),
                        orig.client_updated_at,
                    )?;
                }
            }
            if pushed.seq > prefs.last_seq {
                prefs.last_seq = pushed.seq;
            }
        }
    }

    if !pushed_clipboard_removals.is_empty() {
        let root_buf = root.to_path_buf();
        let _ = tokio::task::spawn_blocking(move || {
            clear_clipboard_removals(&root_buf, &pushed_clipboard_removals);
        })
        .await;
    }

    prefs.last_sync_at = Some(crate::util::now_millis_i64());
    store.save_prefs(prefs)?;

    Ok(SyncOutcome { clipboard_updated })
}

/// 从历史设备接管/导入其全部设备专属配置（快捷键、搜索目录、项目目录、工作区文件夹等）。
#[allow(clippy::too_many_arguments)]
pub async fn adopt_device_sync(
    app: &AppHandle,
    root: &Path,
    client: &SupabaseClient,
    session: &AuthSession,
    prefs: &mut AccountPrefs,
    store: &LocalStore,
    source_device_id: &str,
    remove_source: bool,
) -> HostResult<AdoptDeviceResult> {
    let adopted = client
        .adopt_device(
            &session.access_token,
            source_device_id,
            &prefs.device_id,
            remove_source,
        )
        .await?;

    let own_device_scope = device_scope(&prefs.device_id);
    store.clear_scope_baseline(&prefs.account_id, &own_device_scope)?;

    let all_areas = [
        Area::Preferences,
        Area::Installations,
        Area::Options,
        Area::Entries,
    ];
    let pulled = client
        .pull(&session.access_token, 0, &prefs.device_id, &all_areas)
        .await?;

    for record in &pulled.records {
        if record.scope != own_device_scope || record.deleted {
            continue;
        }
        let applied = apply_remote_entry(
            app,
            root,
            client,
            session,
            &record.scope,
            record.area,
            &record.key,
            record.value.as_ref(),
        )
        .await;
        if let Ok(true) = applied {
            store.upsert_baseline(
                &prefs.account_id,
                &record.scope,
                record.area,
                &record.key,
                record.seq,
                false,
                record.value.as_ref(),
                record.client_updated_at,
            )?;
        }
    }

    if pulled.seq > prefs.last_seq {
        prefs.last_seq = pulled.seq;
    }
    prefs.last_sync_at = Some(crate::util::now_millis_i64());
    store.save_prefs(prefs)?;

    Ok(adopted)
}

pub async fn resolve_decision(
    app: &AppHandle,
    root: &Path,
    client: &SupabaseClient,
    session: &AuthSession,
    prefs: &mut AccountPrefs,
    store: &LocalStore,
    decision: &WorkspaceDecision,
) -> HostResult<SyncOutcome> {
    let key = join_record_key(decision.area, &decision.key);
    let scope = decision
        .scope
        .clone()
        .unwrap_or_else(|| GLOBAL_SCOPE.to_string());
    let Some(issue) = store.get_issue(&prefs.account_id, &scope, decision.area, &key)? else {
        return Ok(SyncOutcome {
            clipboard_updated: false,
        });
    };

    let own_device_scope = device_scope(&prefs.device_id);
    let mut clipboard_updated = false;
    let now_ms = crate::util::now_millis_i64();

    if decision.choice == "cloud" {
        let remote_val: Option<Value> = issue
            .remote_value_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());

        if decision.area == Area::Clipboard {
            apply_remote_clipboard(root, client, session, &key, remote_val.as_ref()).await?;
            clipboard_updated = true;
        } else {
            apply_remote_entry(
                app,
                root,
                client,
                session,
                &scope,
                decision.area,
                &key,
                remote_val.as_ref(),
            )
            .await?;
        }
        store.upsert_baseline(
            &prefs.account_id,
            &scope,
            decision.area,
            &key,
            issue.revision,
            remote_val.is_none(),
            remote_val.as_ref(),
            now_ms,
        )?;
        store.remove_issue(&prefs.account_id, &scope, decision.area, &key)?;
    } else {
        let local_state = read_local_area_async(
            app,
            root,
            decision.area,
            &own_device_scope,
            prefs.clipboard_files,
        )
        .await?;
        let local_val = local_state
            .items
            .get(&(scope.clone(), key.clone()))
            .map(|i| i.value.clone());

        if decision.area == Area::Installations
            && let Some(pkg) = local_state.packages.get(&key)
        {
            sync_plugin_packages(client, session, std::slice::from_ref(pkg)).await?;
        }
        if decision.area == Area::Clipboard {
            let needed = local_val
                .as_ref()
                .map(|v| serde_json::to_vec(v).map(|b| b.len() as u64).unwrap_or(0))
                .unwrap_or(0)
                .saturating_add(
                    local_state
                        .blobs
                        .get(&key)
                        .map(|items| items.iter().map(|b| b.byte_size as u64).sum())
                        .unwrap_or(0),
                );
            if !ensure_cloud_quota(client, session, needed, std::slice::from_ref(&key)).await? {
                return Err(HostError::new(
                    "QUOTA_EXCEEDED",
                    "云端附件空间不足，可取消固定或手动删除不需要的剪贴板后重试",
                ));
            }
            if let Some(item_blobs) = local_state.blobs.get(&key) {
                sync_clipboard_blobs(client, session, item_blobs).await?;
            }
        }

        let change = SyncChangePayload {
            scope: scope.clone(),
            area: decision.area,
            key: key.clone(),
            base_seq: issue.revision,
            deleted: local_val.is_none(),
            value: local_val.clone(),
            client_updated_at: now_ms,
            mode: "lww",
        };
        let pushed = client
            .push(
                &session.access_token,
                &prefs.device_id,
                &hostname(),
                std::env::consts::OS,
                env!("CARGO_PKG_VERSION"),
                &[change],
            )
            .await?;

        if let Some(applied) = pushed.applied.first() {
            store.upsert_baseline(
                &prefs.account_id,
                &applied.scope,
                applied.area,
                &applied.key,
                applied.seq,
                local_val.is_none(),
                local_val.as_ref(),
                now_ms,
            )?;
            store.remove_issue(&prefs.account_id, &scope, decision.area, &key)?;
        }
        if pushed.seq > prefs.last_seq {
            prefs.last_seq = pushed.seq;
            store.save_prefs(prefs)?;
        }
    }

    Ok(SyncOutcome { clipboard_updated })
}

/// 申请云端可用配额：未满直接放行；满额时由服务端原子淘汰最旧未固定剪贴板，并清理 Storage 旧附件。
async fn ensure_cloud_quota(
    client: &SupabaseClient,
    session: &AuthSession,
    needed_bytes: u64,
    keep_keys: &[String],
) -> HostResult<bool> {
    if needed_bytes == 0 {
        return Ok(true);
    }
    let eviction = client
        .evict_clipboard_for_quota(&session.access_token, needed_bytes, keep_keys)
        .await?;
    if !eviction.ok {
        return Ok(false);
    }
    if !eviction.evicted_blobs.is_empty() {
        let paths: Vec<String> = eviction
            .evicted_blobs
            .iter()
            .map(|sha| format!("{}/{}", session.user.id, sha))
            .collect();
        client
            .delete_storage_objects(&session.access_token, CLIPBOARD_BLOBS_BUCKET, &paths)
            .await?;
    }
    if !eviction.evicted_keys.is_empty() || !eviction.evicted_blobs.is_empty() {
        log::info!(
            "云端配额满额自动淘汰 {} 条最旧未固定剪贴板及 {} 个附件，释放 {} B",
            eviction.evicted_keys.len(),
            eviction.evicted_blobs.len(),
            eviction.freed_bytes
        );
    }
    Ok(true)
}

async fn admit_and_upload_clipboard_changes(
    client: &SupabaseClient,
    session: &AuthSession,
    store: &LocalStore,
    prefs: &AccountPrefs,
    clipboard_changes: Vec<SyncChangePayload>,
    blobs_by_key: &HashMap<String, Vec<LocalBlobRef>>,
) -> HostResult<Vec<SyncChangePayload>> {
    if clipboard_changes.is_empty() {
        return Ok(Vec::new());
    }

    let mut all_hashes: Vec<String> = clipboard_changes
        .iter()
        .filter(|c| !c.deleted)
        .filter_map(|c| blobs_by_key.get(&c.key))
        .flat_map(|items| items.iter().map(|b| b.sha256.clone()))
        .collect();
    all_hashes.sort();
    all_hashes.dedup();

    let mut missing: HashSet<String> = if all_hashes.is_empty() {
        HashSet::new()
    } else {
        client
            .check_clipboard_blobs(&session.access_token, &all_hashes)
            .await?
            .missing
            .into_iter()
            .collect()
    };

    let keep_keys: Vec<String> = clipboard_changes.iter().map(|c| c.key.clone()).collect();

    let mut counted_hashes: HashSet<String> = HashSet::new();
    let mut total_needed: u64 = 0;
    for change in &clipboard_changes {
        if change.deleted {
            continue;
        }
        total_needed = total_needed.saturating_add(change_value_bytes(change));
        if let Some(items) = blobs_by_key.get(&change.key) {
            for blob in items {
                if missing.contains(&blob.sha256) && counted_hashes.insert(blob.sha256.clone()) {
                    total_needed = total_needed.saturating_add(blob.byte_size as u64);
                }
            }
        }
    }

    if ensure_cloud_quota(client, session, total_needed, &keep_keys).await? {
        let mut all_blobs: Vec<LocalBlobRef> = Vec::new();
        for change in &clipboard_changes {
            if !change.deleted
                && let Some(items) = blobs_by_key.get(&change.key)
            {
                all_blobs.extend(items.iter().cloned());
            }
        }
        upload_missing_clipboard_blobs(client, session, &all_blobs, &mut missing).await?;
        return Ok(clipboard_changes);
    }

    let mut admitted: Vec<SyncChangePayload> = Vec::new();
    for change in clipboard_changes {
        if change.deleted {
            admitted.push(change);
            continue;
        }
        let item_blobs = blobs_by_key.get(&change.key).cloned().unwrap_or_default();
        let mut item_hashes: HashSet<String> = HashSet::new();
        let mut item_needed = change_value_bytes(&change);
        for blob in &item_blobs {
            if missing.contains(&blob.sha256) && item_hashes.insert(blob.sha256.clone()) {
                item_needed = item_needed.saturating_add(blob.byte_size as u64);
            }
        }

        if ensure_cloud_quota(client, session, item_needed, &keep_keys).await? {
            upload_missing_clipboard_blobs(client, session, &item_blobs, &mut missing).await?;
            admitted.push(change);
        } else {
            store.upsert_issue(
                &prefs.account_id,
                &StoredIssue {
                    scope: GLOBAL_SCOPE.to_string(),
                    area: Area::Clipboard,
                    key: change.key.clone(),
                    revision: change.base_seq,
                    device_stamp: format!("local:{}", prefs.last_seq),
                    kind: "clipboard_quota".to_string(),
                    device_summary: summarize_value(change.value.as_ref()),
                    cloud_summary: String::new(),
                    has_package: false,
                    remote_value_json: None,
                },
            )?;
        }
    }
    Ok(admitted)
}

fn change_value_bytes(change: &SyncChangePayload) -> u64 {
    change
        .value
        .as_ref()
        .map(|v| serde_json::to_vec(v).map(|b| b.len() as u64).unwrap_or(0))
        .unwrap_or(0)
}

async fn sync_plugin_packages(
    client: &SupabaseClient,
    session: &AuthSession,
    packages: &[LocalPackageRef],
) -> HostResult<()> {
    let access_token = &session.access_token;
    let mut unique_hashes: Vec<String> = packages.iter().map(|p| p.sha256.clone()).collect();
    unique_hashes.sort();
    unique_hashes.dedup();

    let missing: HashSet<String> = client
        .check_packages(access_token, &unique_hashes)
        .await?
        .missing
        .into_iter()
        .collect();

    let mut needed_pkg_bytes: u64 = 0;
    let mut seen_pkg_hashes: HashSet<String> = HashSet::new();
    for pkg in packages {
        if missing.contains(&pkg.sha256) && seen_pkg_hashes.insert(pkg.sha256.clone()) {
            needed_pkg_bytes = needed_pkg_bytes.saturating_add(pkg.byte_size);
        }
    }
    if !ensure_cloud_quota(client, session, needed_pkg_bytes, &[]).await? {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "云端配额已满且无可清理的未固定剪贴板，无法上传插件安装包",
        ));
    }

    let mut uploaded: HashSet<String> = HashSet::new();
    for pkg in packages {
        if missing.contains(&pkg.sha256) && uploaded.insert(pkg.sha256.clone()) {
            let pkg_path = pkg.path.clone();
            let bytes = tokio::task::spawn_blocking(move || {
                crate::plugins::distribution::archive_bytes(&pkg_path)
            })
            .await
            .map_err(|e| HostError::with_detail("SYNC_IO", "读取插件安装包失败", e))??;
            if bytes.len() > MAX_PLUGIN_PACKAGE_BYTES {
                return Err(HostError::new("QUOTA_EXCEEDED", "插件安装包超过 128 MiB"));
            }
            if crate::util::sha256_hex(&bytes) != pkg.sha256 {
                return Err(HostError::new("CONFLICT", "插件安装包校验摘要不匹配"));
            }
            let object_path = format!("{}/{}.zip", session.user.id, pkg.sha256);
            client
                .upload_storage_object(
                    access_token,
                    PLUGIN_PACKAGES_BUCKET,
                    &object_path,
                    "application/zip",
                    bytes,
                )
                .await?;
        }
        let registered = client
            .register_package(
                access_token,
                &pkg.sha256,
                &pkg.plugin_id,
                &pkg.version,
                pkg.byte_size,
            )
            .await?;
        if !registered.ok {
            return Err(HostError::new("SYNC_HTTP", "登记云端插件安装包失败"));
        }
    }
    Ok(())
}

async fn sync_clipboard_blobs(
    client: &SupabaseClient,
    session: &AuthSession,
    blobs: &[LocalBlobRef],
) -> HostResult<()> {
    let mut unique_hashes: Vec<String> = blobs.iter().map(|b| b.sha256.clone()).collect();
    unique_hashes.sort();
    unique_hashes.dedup();

    let mut missing: HashSet<String> = client
        .check_clipboard_blobs(&session.access_token, &unique_hashes)
        .await?
        .missing
        .into_iter()
        .collect();

    upload_missing_clipboard_blobs(client, session, blobs, &mut missing).await
}

async fn upload_missing_clipboard_blobs(
    client: &SupabaseClient,
    session: &AuthSession,
    blobs: &[LocalBlobRef],
    missing: &mut HashSet<String>,
) -> HostResult<()> {
    for blob in blobs {
        if !missing.contains(&blob.sha256) {
            continue;
        }
        if blob.byte_size == 0 || blob.byte_size > MAX_CLIPBOARD_BLOB_BYTES {
            continue;
        }
        let file_path = blob.file_path.clone();
        let bytes = tokio::task::spawn_blocking(move || {
            std::fs::read(&file_path).map_err(|e| HostError::io("SYNC_IO", "读取剪贴板附件失败", e))
        })
        .await
        .map_err(|e| HostError::with_detail("SYNC_IO", "读取剪贴板附件失败", e))??;
        if bytes.is_empty() || bytes.len() > MAX_CLIPBOARD_BLOB_BYTES {
            continue;
        }
        if crate::util::sha256_hex(&bytes) != blob.sha256 {
            continue;
        }
        let object_path = format!("{}/{}", session.user.id, blob.sha256);
        let byte_len = bytes.len();
        client
            .upload_storage_object(
                &session.access_token,
                CLIPBOARD_BLOBS_BUCKET,
                &object_path,
                &blob.mime_type,
                bytes,
            )
            .await?;
        client
            .register_clipboard_blob(
                &session.access_token,
                &blob.sha256,
                &blob.role,
                &blob.mime_type,
                byte_len,
            )
            .await?;
        missing.remove(&blob.sha256);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn apply_remote_installation(
    app: &AppHandle,
    root: &Path,
    client: &SupabaseClient,
    session: &AuthSession,
    store: &LocalStore,
    account_id: &str,
    scope: &str,
    plugin_id: &str,
    seq: i64,
    updated_at: i64,
    local_val: Option<&Value>,
    base_val: Option<&Value>,
    remote_val: Option<&Value>,
    own_device_scope: &str,
) -> HostResult<()> {
    match (local_val, remote_val) {
        (None, None) => {
            store.upsert_baseline(
                account_id,
                scope,
                Area::Installations,
                plugin_id,
                seq,
                true,
                None,
                updated_at,
            )?;
            store.remove_issue(account_id, scope, Area::Installations, plugin_id)?;
        }
        (Some(local), Some(remote)) if installation_matches(local, remote) => {
            let mut synced_local = local.clone();
            let local_enabled = local.get("enabled").and_then(Value::as_bool);
            let remote_enabled = remote.get("enabled").and_then(Value::as_bool);
            if local_enabled != remote_enabled
                && let Some(target_enabled) = remote_enabled
                && crate::plugins::distribution::set_enabled(app, plugin_id, target_enabled, None)
                    .await
                    .is_ok()
                && let Some(obj) = synced_local.as_object_mut()
            {
                obj.insert("enabled".into(), Value::Bool(target_enabled));
            }
            store.upsert_baseline(
                account_id,
                scope,
                Area::Installations,
                plugin_id,
                seq,
                false,
                Some(&synced_local),
                updated_at,
            )?;
            store.remove_issue(account_id, scope, Area::Installations, plugin_id)?;
        }
        (local, Some(remote)) => {
            let local_unchanged =
                local.is_none() || values_effectively_equal(Area::Installations, local, base_val);
            if local_unchanged {
                match auto_install_remote_plugin(
                    app,
                    root,
                    client,
                    session,
                    plugin_id,
                    remote,
                    own_device_scope,
                )
                .await
                {
                    Ok(Some(installed_val)) => {
                        store.upsert_baseline(
                            account_id,
                            scope,
                            Area::Installations,
                            plugin_id,
                            seq,
                            false,
                            Some(&installed_val),
                            updated_at,
                        )?;
                        store.remove_issue(account_id, scope, Area::Installations, plugin_id)?;
                        return Ok(());
                    }
                    Ok(None) => {}
                    Err(error) => {
                        log::warn!("自动下载安装云端插件 {plugin_id} 失败：{}", error.message);
                    }
                }
            }
            upsert_review_plugin_issue(
                store,
                account_id,
                scope,
                plugin_id,
                seq,
                local,
                Some(remote),
            )?;
        }
        (local, None) => {
            upsert_review_plugin_issue(store, account_id, scope, plugin_id, seq, local, None)?;
        }
    }
    Ok(())
}

async fn auto_install_remote_plugin(
    app: &AppHandle,
    root: &Path,
    client: &SupabaseClient,
    session: &AuthSession,
    plugin_id: &str,
    remote: &Value,
    own_device_scope: &str,
) -> HostResult<Option<Value>> {
    let version = remote
        .get("version")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "云端插件版本无效"))?
        .to_string();
    let enabled = remote
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let remote_source = remote
        .get("sourceId")
        .and_then(Value::as_str)
        .map(str::to_owned);

    if let Some(sha256) = remote
        .get("packageSha256")
        .and_then(Value::as_str)
        .filter(|s| super::is_digest(s))
        .map(str::to_owned)
    {
        let object_path = format!("{}/{sha256}.zip", session.user.id);
        let bytes = client
            .download_storage_object(&session.access_token, PLUGIN_PACKAGES_BUCKET, &object_path)
            .await?;
        if crate::util::sha256_hex(&bytes) != sha256 {
            return Err(HostError::new("CONFLICT", "云端插件安装包校验失败"));
        }
        crate::plugins::distribution::install_synced(
            app,
            bytes,
            plugin_id.to_string(),
            version,
            sha256,
            enabled,
            remote_source,
        )
        .await?;
    } else if !crate::plugins::market::install_from_market_for_sync(
        app,
        plugin_id,
        &version,
        remote_source.as_deref(),
        enabled,
    )
    .await?
    {
        return Ok(None);
    }

    let refreshed =
        read_local_area_async(app, root, Area::Installations, own_device_scope, false).await?;
    Ok(refreshed
        .items
        .get(&(GLOBAL_SCOPE.to_string(), plugin_id.to_string()))
        .map(|i| i.value.clone())
        .or_else(|| Some(remote.clone())))
}

fn upsert_review_plugin_issue(
    store: &LocalStore,
    account_id: &str,
    scope: &str,
    plugin_id: &str,
    seq: i64,
    local: Option<&Value>,
    remote: Option<&Value>,
) -> HostResult<()> {
    let has_package = remote
        .and_then(|v| v.get("packageSha256"))
        .and_then(Value::as_str)
        .is_some_and(super::is_digest);
    store.upsert_issue(
        account_id,
        &StoredIssue {
            scope: scope.to_string(),
            area: Area::Installations,
            key: plugin_id.to_string(),
            revision: seq,
            device_stamp: if local.is_some() {
                "installed".to_string()
            } else {
                "absent".to_string()
            },
            kind: "review_plugin".to_string(),
            device_summary: installation_summary(local),
            cloud_summary: installation_summary(remote),
            has_package,
            remote_value_json: remote.map(|v| v.to_string()),
        },
    )
}

fn installation_matches(local: &Value, remote: &Value) -> bool {
    match (
        local.get("version").and_then(Value::as_str),
        remote.get("version").and_then(Value::as_str),
    ) {
        (Some(lv), Some(rv)) if !lv.is_empty() => lv == rv,
        _ => false,
    }
}

fn installation_summary(val: Option<&Value>) -> String {
    match val {
        None => String::new(),
        Some(v) => v
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
    }
}

fn is_markdown_note_key(key: &str) -> bool {
    key.starts_with("file/com.sol.markdown/notes/") && key.ends_with(".md")
}

#[allow(clippy::too_many_arguments)]
async fn handle_markdown_concurrent_edit(
    root: &Path,
    scope: &str,
    key: &str,
    base_val: Option<&Value>,
    local_val: Option<&Value>,
    remote_val: Option<&Value>,
    remote_seq: i64,
    remote_updated_at: i64,
    store: &LocalStore,
    account_id: &str,
) -> HostResult<bool> {
    let Some(rest) = key.strip_prefix("file/") else {
        return Ok(false);
    };
    let Some((plugin_id, rel_path)) = rest.split_once('/') else {
        return Ok(false);
    };
    let local_text = local_val.and_then(|v| decode_text_payload(v).ok());
    let remote_text = remote_val.and_then(|v| decode_text_payload(v).ok());
    let base_text = base_val.and_then(|v| decode_text_payload(v).ok());
    let storage_scope = if scope == GLOBAL_SCOPE {
        "global"
    } else {
        "device"
    };

    match (
        base_text.as_deref(),
        local_text.as_deref(),
        remote_text.as_deref(),
    ) {
        (Some(base), Some(local), Some(remote)) => {
            match merge_text_three_way(base, local, remote) {
                MergeResult::Merged(merged) => {
                    let root_buf = root.to_path_buf();
                    let pid = plugin_id.to_string();
                    let rel = rel_path.to_string();
                    let sc = storage_scope.to_string();
                    tokio::task::spawn_blocking(move || {
                        write_plugin_file_text(&root_buf, &sc, &pid, &rel, Some(&merged))
                    })
                    .await
                    .map_err(|e| HostError::with_detail("SYNC_IO", "写入合并后的笔记失败", e))??;
                    store.upsert_baseline(
                        account_id,
                        scope,
                        Area::Entries,
                        key,
                        remote_seq,
                        false,
                        remote_val,
                        remote_updated_at,
                    )?;
                    Ok(true)
                }
                MergeResult::Conflict => {
                    write_markdown_conflict_copy(
                        root,
                        storage_scope,
                        plugin_id,
                        rel_path,
                        local,
                        Some(remote),
                    )
                    .await?;
                    store.upsert_baseline(
                        account_id,
                        scope,
                        Area::Entries,
                        key,
                        remote_seq,
                        false,
                        remote_val,
                        remote_updated_at,
                    )?;
                    Ok(true)
                }
            }
        }
        (None, Some(local), Some(remote)) if local != remote => {
            write_markdown_conflict_copy(
                root,
                storage_scope,
                plugin_id,
                rel_path,
                local,
                Some(remote),
            )
            .await?;
            store.upsert_baseline(
                account_id,
                scope,
                Area::Entries,
                key,
                remote_seq,
                false,
                remote_val,
                remote_updated_at,
            )?;
            Ok(true)
        }
        (_, Some(local), None) => {
            write_markdown_conflict_copy(root, storage_scope, plugin_id, rel_path, local, None)
                .await?;
            store.upsert_baseline(
                account_id,
                scope,
                Area::Entries,
                key,
                remote_seq,
                true,
                None,
                remote_updated_at,
            )?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_markdown_push_conflict(
    root: &Path,
    scope: &str,
    key: &str,
    base_val: Option<&Value>,
    local_val: Option<&Value>,
    remote_val: Option<&Value>,
    remote_seq: i64,
    remote_updated_at: i64,
    store: &LocalStore,
    account_id: &str,
) -> HostResult<Option<Value>> {
    let Some(rest) = key.strip_prefix("file/") else {
        return Ok(None);
    };
    let Some((plugin_id, rel_path)) = rest.split_once('/') else {
        return Ok(None);
    };
    let storage_scope = if scope == GLOBAL_SCOPE {
        "global"
    } else {
        "device"
    };
    let base_text = base_val.and_then(|v| decode_text_payload(v).ok());
    let local_text = local_val.and_then(|v| decode_text_payload(v).ok());
    let remote_text = remote_val.and_then(|v| decode_text_payload(v).ok());

    if let (Some(base), Some(local), Some(remote)) = (
        base_text.as_deref(),
        local_text.as_deref(),
        remote_text.as_deref(),
    ) && let MergeResult::Merged(merged) = merge_text_three_way(base, local, remote)
    {
        let root_buf = root.to_path_buf();
        let pid = plugin_id.to_string();
        let rel = rel_path.to_string();
        let sc = storage_scope.to_string();
        let merged_clone = merged.clone();
        tokio::task::spawn_blocking(move || {
            write_plugin_file_text(&root_buf, &sc, &pid, &rel, Some(&merged_clone))
        })
        .await
        .map_err(|e| HostError::with_detail("SYNC_IO", "写入合并后的笔记失败", e))??;
        store.upsert_baseline(
            account_id,
            scope,
            Area::Entries,
            key,
            remote_seq,
            false,
            remote_val,
            remote_updated_at,
        )?;
        let encoded = encode_text_payload(&merged)?;
        return Ok(Some(encoded));
    }

    if let Some(local) = local_text.as_deref() {
        write_markdown_conflict_copy(
            root,
            storage_scope,
            plugin_id,
            rel_path,
            local,
            remote_text.as_deref(),
        )
        .await?;
    }
    store.upsert_baseline(
        account_id,
        scope,
        Area::Entries,
        key,
        remote_seq,
        remote_val.is_none(),
        remote_val,
        remote_updated_at,
    )?;
    Ok(None)
}

async fn write_markdown_conflict_copy(
    root: &Path,
    storage_scope: &str,
    plugin_id: &str,
    rel_path: &str,
    local_text: &str,
    remote_text: Option<&str>,
) -> HostResult<()> {
    let conflict_path = build_conflict_copy_path(rel_path, &hostname());
    let root_buf = root.to_path_buf();
    let sc = storage_scope.to_string();
    let pid = plugin_id.to_string();
    let rel = rel_path.to_string();
    let local_owned = local_text.to_string();
    let remote_owned = remote_text.map(str::to_owned);
    tokio::task::spawn_blocking(move || {
        write_plugin_file_text(&root_buf, &sc, &pid, &conflict_path, Some(&local_owned))?;
        write_plugin_file_text(&root_buf, &sc, &pid, &rel, remote_owned.as_deref())?;
        Ok::<(), HostError>(())
    })
    .await
    .map_err(|e| HostError::with_detail("SYNC_IO", "写入笔记冲突副本失败", e))??;
    Ok(())
}

fn build_conflict_copy_path(rel_path: &str, device_name: &str) -> String {
    let safe_device: String = device_name
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ' '))
        .take(24)
        .collect();
    let safe_device = safe_device.trim();
    let device_tag = if safe_device.is_empty() {
        "device"
    } else {
        safe_device
    };
    let stamp = jiff::Zoned::now().strftime("%Y%m%d-%H%M%S").to_string();
    if let Some(stem) = rel_path.strip_suffix(".md") {
        format!("{stem} (冲突副本 {device_tag} {stamp}).md")
    } else {
        format!("{rel_path} (冲突副本 {device_tag} {stamp})")
    }
}

#[derive(Debug, PartialEq, Eq)]
enum MergeResult {
    Merged(String),
    Conflict,
}

fn merge_text_three_way(base: &str, local: &str, remote: &str) -> MergeResult {
    if local == remote {
        return MergeResult::Merged(local.to_string());
    }
    if local == base {
        return MergeResult::Merged(remote.to_string());
    }
    if remote == base {
        return MergeResult::Merged(local.to_string());
    }

    let base_lines: Vec<&str> = base.split('\n').collect();
    let local_lines: Vec<&str> = local.split('\n').collect();
    let remote_lines: Vec<&str> = remote.split('\n').collect();

    let local_edits = diff_hunks(&base_lines, &local_lines);
    let remote_edits = diff_hunks(&base_lines, &remote_lines);

    let mut i = 0usize;
    let mut j = 0usize;
    let mut cursor = 0usize;
    let mut out: Vec<&str> = Vec::new();

    while i < local_edits.len() || j < remote_edits.len() {
        match (local_edits.get(i), remote_edits.get(j)) {
            (Some(le), Some(re)) => {
                let overlaps = if le.base_start == le.base_end && re.base_start == re.base_end {
                    le.base_start == re.base_start
                } else {
                    le.base_start < re.base_end && re.base_start < le.base_end
                        || (le.base_start == le.base_end
                            && le.base_start >= re.base_start
                            && le.base_start <= re.base_end)
                        || (re.base_start == re.base_end
                            && re.base_start >= le.base_start
                            && re.base_start <= le.base_end)
                };
                if overlaps {
                    if le.base_start == re.base_start
                        && le.base_end == re.base_end
                        && le.replacement == re.replacement
                    {
                        out.extend_from_slice(&base_lines[cursor..le.base_start]);
                        out.extend_from_slice(&le.replacement);
                        cursor = le.base_end;
                        i += 1;
                        j += 1;
                        continue;
                    }
                    return MergeResult::Conflict;
                }
                if le.base_end <= re.base_start {
                    out.extend_from_slice(&base_lines[cursor..le.base_start]);
                    out.extend_from_slice(&le.replacement);
                    cursor = le.base_end;
                    i += 1;
                } else {
                    out.extend_from_slice(&base_lines[cursor..re.base_start]);
                    out.extend_from_slice(&re.replacement);
                    cursor = re.base_end;
                    j += 1;
                }
            }
            (Some(le), None) => {
                out.extend_from_slice(&base_lines[cursor..le.base_start]);
                out.extend_from_slice(&le.replacement);
                cursor = le.base_end;
                i += 1;
            }
            (None, Some(re)) => {
                out.extend_from_slice(&base_lines[cursor..re.base_start]);
                out.extend_from_slice(&re.replacement);
                cursor = re.base_end;
                j += 1;
            }
            (None, None) => break,
        }
    }

    out.extend_from_slice(&base_lines[cursor..]);
    MergeResult::Merged(out.join("\n"))
}

#[derive(Debug, Clone)]
struct EditHunk<'a> {
    base_start: usize,
    base_end: usize,
    replacement: Vec<&'a str>,
}

fn diff_hunks<'a>(base: &[&'a str], target: &[&'a str]) -> Vec<EditHunk<'a>> {
    let mut prefix = 0;
    while prefix < base.len() && prefix < target.len() && base[prefix] == target[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (base.len() - prefix)
        && suffix < (target.len() - prefix)
        && base[base.len() - 1 - suffix] == target[target.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let b_mid = &base[prefix..base.len() - suffix];
    let t_mid = &target[prefix..target.len() - suffix];

    if b_mid.is_empty() && t_mid.is_empty() {
        return Vec::new();
    }

    const MAX_LCS_CELLS: usize = 2_000_000;
    if b_mid.len().saturating_mul(t_mid.len()) > MAX_LCS_CELLS {
        return vec![EditHunk {
            base_start: prefix,
            base_end: base.len() - suffix,
            replacement: t_mid.to_vec(),
        }];
    }

    let m = b_mid.len();
    let n = t_mid.len();
    let mut dp = vec![0u32; (m + 1) * (n + 1)];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i * (n + 1) + j] = if b_mid[i] == t_mid[j] {
                dp[(i + 1) * (n + 1) + (j + 1)] + 1
            } else {
                dp[(i + 1) * (n + 1) + j].max(dp[i * (n + 1) + (j + 1)])
            };
        }
    }

    let mut hunks = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while i < m || j < n {
        if i < m && j < n && b_mid[i] == t_mid[j] {
            i += 1;
            j += 1;
            continue;
        }
        let b_start = i;
        let t_start = j;
        while i < m || j < n {
            if i < m && j < n && b_mid[i] == t_mid[j] {
                break;
            }
            if i < m && (j == n || dp[(i + 1) * (n + 1) + j] >= dp[i * (n + 1) + (j + 1)]) {
                i += 1;
            } else {
                j += 1;
            }
        }
        hunks.push(EditHunk {
            base_start: prefix + b_start,
            base_end: prefix + i,
            replacement: t_mid[t_start..j].to_vec(),
        });
    }
    hunks
}

#[allow(clippy::too_many_arguments)]
async fn apply_remote_entry(
    app: &AppHandle,
    root: &Path,
    client: &SupabaseClient,
    session: &AuthSession,
    scope: &str,
    area: Area,
    key: &str,
    remote_val: Option<&Value>,
) -> HostResult<bool> {
    match area {
        Area::Preferences => {
            let state = app.state::<AppState>();
            if let Some(plugin_id) = key.strip_prefix("pluginPref/") {
                return crate::settings_service::apply_workspace_map_entry(
                    app,
                    &state,
                    "pluginPreferences",
                    plugin_id,
                    remote_val,
                );
            }
            if let Some(command_id) = key.strip_prefix("cmdPref/") {
                return crate::settings_service::apply_workspace_map_entry(
                    app,
                    &state,
                    "commandPreferences",
                    command_id,
                    remote_val,
                );
            }
            if let Some(source_id) = key
                .strip_prefix("source/")
                .or_else(|| key.strip_prefix("localSource/"))
            {
                return crate::settings_service::apply_workspace_plugin_source(
                    app, &state, source_id, remote_val,
                );
            }
            let allowed = if scope == GLOBAL_SCOPE {
                GLOBAL_PREF_KEYS.contains(&key)
            } else {
                DEVICE_PREF_KEYS.contains(&key)
            };
            if !allowed {
                return Ok(false);
            }
            let Some(next) = remote_val else {
                return Ok(true);
            };
            crate::settings_service::apply_workspace_field(app, &state, key, next)
        }
        Area::Options => {
            if let Some((plugin_id, field_key)) = key.split_once('/') {
                return crate::plugins::apply_workspace_option_field(
                    app, plugin_id, field_key, remote_val,
                );
            }
            Ok(false)
        }
        Area::Entries => {
            let storage_scope = if scope == GLOBAL_SCOPE {
                "global"
            } else {
                "device"
            };
            if let Some(rest) = key.strip_prefix("kv/")
                && let Some((plugin_id, entry_key)) = rest.split_once('/')
            {
                let decoded = match remote_val {
                    Some(v) => Some(decode_kv_payload(v)?),
                    None => None,
                };
                write_plugin_kv(app, plugin_id, entry_key, storage_scope, decoded.as_ref())?;
                return Ok(true);
            }
            if let Some(rest) = key.strip_prefix("file/")
                && let Some((plugin_id, rel_path)) = rest.split_once('/')
            {
                let decoded = match remote_val {
                    Some(v) => Some(decode_text_payload(v)?),
                    None => None,
                };
                let root_buf = root.to_path_buf();
                let sc = storage_scope.to_string();
                let pid = plugin_id.to_string();
                let rel = rel_path.to_string();
                tokio::task::spawn_blocking(move || {
                    write_plugin_file_text(&root_buf, &sc, &pid, &rel, decoded.as_deref())
                })
                .await
                .map_err(|e| HostError::with_detail("SYNC_IO", "写入插件文件失败", e))??;
                return Ok(true);
            }
            Ok(false)
        }
        Area::Clipboard => {
            apply_remote_clipboard(root, client, session, key, remote_val).await?;
            Ok(true)
        }
        Area::Installations => Ok(false),
    }
}

fn write_plugin_kv(
    app: &AppHandle,
    plugin_id: &str,
    entry_key: &str,
    scope: &str,
    value: Option<&Value>,
) -> HostResult<()> {
    let state = app.state::<AppState>();
    let usage = state.usage.lock().unwrap_or_else(|e| e.into_inner());
    let store = usage
        .as_ref()
        .filter(|s| !s.in_memory)
        .ok_or_else(|| HostError::new("SYNC_DB", "插件存储数据库不可用"))?;
    let method = if value.is_some() {
        "storage.set"
    } else {
        "storage.remove"
    };
    store.plugin_storage_scoped(
        plugin_id,
        method,
        entry_key,
        value.unwrap_or(&Value::Null),
        Some(scope),
    )?;
    Ok(())
}

fn safe_plugin_file_path(
    root: &Path,
    storage_scope: &str,
    plugin_id: &str,
    rel_path: &str,
) -> HostResult<PathBuf> {
    if !crate::settings::is_plugin_command(&format!("{plugin_id}:check"))
        || rel_path.is_empty()
        || rel_path.len() > 512
        || rel_path.contains('\0')
    {
        return Err(HostError::new("INVALID_ARGUMENT", "插件文件路径无效"));
    }
    let relative = Path::new(rel_path);
    if relative.is_absolute() {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "插件文件路径必须是相对路径",
        ));
    }
    let mut path =
        crate::plugins::plugin_files::base_dir_for_scope(root, storage_scope).join(plugin_id);
    for component in relative.components() {
        match component {
            Component::Normal(part) => path.push(part),
            _ => return Err(HostError::new("INVALID_ARGUMENT", "插件文件路径非法")),
        }
    }
    Ok(path)
}

fn reject_symlinks_under(base: &Path, target: &Path) -> HostResult<()> {
    let mut cursor = base.to_path_buf();
    if let Ok(meta) = std::fs::symlink_metadata(&cursor)
        && meta.file_type().is_symlink()
    {
        return Err(HostError::new(
            "INVALID_ARGUMENT",
            "插件文件目录不允许符号链接",
        ));
    }
    if let Ok(rel) = target.strip_prefix(base) {
        for component in rel.components() {
            cursor.push(component);
            if let Ok(meta) = std::fs::symlink_metadata(&cursor)
                && meta.file_type().is_symlink()
            {
                return Err(HostError::new(
                    "INVALID_ARGUMENT",
                    "插件文件路径不允许符号链接",
                ));
            }
        }
    }
    Ok(())
}

fn write_plugin_file_text(
    root: &Path,
    storage_scope: &str,
    plugin_id: &str,
    rel_path: &str,
    text: Option<&str>,
) -> HostResult<()> {
    let path = safe_plugin_file_path(root, storage_scope, plugin_id, rel_path)?;
    let base_dir = crate::plugins::plugin_files::base_dir_for_scope(root, storage_scope);
    reject_symlinks_under(&base_dir, &path)?;
    match text {
        Some(text) => {
            if text.len() > MAX_SYNC_TEXT_BYTES {
                return Ok(());
            }
            let parent = path
                .parent()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "插件文件路径无效"))?;
            std::fs::create_dir_all(parent)
                .map_err(|e| HostError::io("SYNC_IO", "创建插件文件目录失败", e))?;
            reject_symlinks_under(&base_dir, &path)?;
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
            let tmp = parent.join(format!(".{name}.{}.tmp", uuid::Uuid::new_v4()));
            let write_result = (|| -> std::io::Result<()> {
                let mut file = std::fs::File::create(&tmp)?;
                file.write_all(text.as_bytes())?;
                file.sync_all()?;
                std::fs::rename(&tmp, &path)?;
                Ok(())
            })();
            if let Err(err) = write_result {
                let _ = std::fs::remove_file(&tmp);
                return Err(HostError::io("SYNC_IO", "写入插件文件失败", err));
            }
        }
        None => {
            if let Ok(meta) = std::fs::symlink_metadata(&path)
                && meta.is_file()
            {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    Ok(())
}

async fn apply_remote_clipboard(
    root: &Path,
    client: &SupabaseClient,
    session: &AuthSession,
    clip_id: &str,
    remote_val: Option<&Value>,
) -> HostResult<()> {
    let Some(v) = remote_val else {
        let root_buf = root.to_path_buf();
        let clip_id_owned = clip_id.to_string();
        tokio::task::spawn_blocking(move || {
            let conn = open_sol_db(&root_buf)?;
            let _ = conn.execute(
                "DELETE FROM clipboard_item WHERE id = ?1",
                params![clip_id_owned],
            );
            Ok::<(), HostError>(())
        })
        .await
        .map_err(|e| HostError::with_detail("SYNC_DB", "删除剪贴板记录失败", e))??;
        return Ok(());
    };

    let kind = v
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("text")
        .to_string();
    if !matches!(kind.as_str(), "text" | "image" | "paths") {
        return Err(HostError::new("INVALID_ARGUMENT", "剪贴板条目类型无效"));
    }

    let preview = v
        .get("preview")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let content_hash = v
        .get("contentHash")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let created_at = v
        .get("createdAt")
        .and_then(Value::as_i64)
        .unwrap_or_else(crate::util::now_millis_i64);
    let last_used_at = v.get("lastUsedAt").and_then(Value::as_i64);
    let pinned = v.get("pinned").and_then(Value::as_bool).unwrap_or(false);

    // CRDT 式合并：若本机已有相同 ID 或 content_hash，只更新 pinned 并将 last_used_at 取 max(local, remote)
    {
        let root_buf = root.to_path_buf();
        let clip_id_owned = clip_id.to_string();
        let content_hash_owned = content_hash.clone();
        let updated_existing = tokio::task::spawn_blocking(move || {
            let conn = open_sol_db(&root_buf)?;
            let existing: Option<(String, Option<i64>)> = conn
                .query_row(
                    "SELECT id, last_used_at FROM clipboard_item
                     WHERE id = ?1 OR (content_hash <> '' AND content_hash = ?2)
                     LIMIT 1",
                    params![clip_id_owned, content_hash_owned],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|e| HostError::io("SYNC_DB", "查询剪贴板记录失败", e))?;
            if let Some((local_id, local_last_used)) = existing {
                let merged_last_used = match (local_last_used, last_used_at) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                conn.execute(
                    "UPDATE clipboard_item SET pinned = ?2, last_used_at = ?3 WHERE id = ?1",
                    params![local_id, i64::from(pinned), merged_last_used],
                )
                .map_err(|e| HostError::io("SYNC_DB", "更新剪贴板记录失败", e))?;
                return Ok::<bool, HostError>(true);
            }
            Ok(false)
        })
        .await
        .map_err(|e| HostError::with_detail("SYNC_DB", "查询剪贴板记录失败", e))??;
        if updated_existing {
            return Ok(());
        }
    }

    let mut content: Content =
        serde_json::from_value(v.get("content").cloned().unwrap_or_else(|| json!({})))
            .map_err(|e| HostError::with_detail("SYNC_DECODE", "解析剪贴板内容失败", e))?;

    struct DownloadedAsset {
        asset_id: String,
        role: String,
        mime_type: String,
        sha256: String,
        bytes: Vec<u8>,
        width: Option<u32>,
        height: Option<u32>,
    }

    let mut downloaded: Vec<DownloadedAsset> = Vec::new();
    let mut total_blob_bytes = 0usize;

    // 下载图片附件（<= 1 MiB）
    if let Some(img_blob) = v.get("imageBlob").filter(|b| !b.is_null()) {
        let sha = img_blob
            .get("sha256")
            .and_then(Value::as_str)
            .filter(|s| super::is_digest(s))
            .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "剪贴板图片摘要无效"))?;
        let mime = img_blob
            .get("mimeType")
            .and_then(Value::as_str)
            .unwrap_or("image/png");
        let object_path = format!("{}/{sha}", session.user.id);
        let bytes = client
            .download_storage_object(&session.access_token, CLIPBOARD_BLOBS_BUCKET, &object_path)
            .await?;
        if bytes.is_empty() || bytes.len() > MAX_CLIPBOARD_BLOB_BYTES {
            return Err(HostError::new("QUOTA_EXCEEDED", "云端剪贴板图片超过 1 MiB"));
        }
        if crate::util::sha256_hex(&bytes) != sha {
            return Err(HostError::new("CONFLICT", "云端剪贴板图片校验失败"));
        }
        total_blob_bytes = total_blob_bytes.saturating_add(bytes.len());
        if total_blob_bytes > MAX_CLIPBOARD_BLOB_BYTES {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "云端剪贴板附件总大小超过 1 MiB",
            ));
        }
        let asset_id = crate::plugins::id("asset");
        let (width, height) = if let Some(ref mut img) = content.image {
            img.asset_id = asset_id.clone();
            (Some(img.width), Some(img.height))
        } else {
            (None, None)
        };
        downloaded.push(DownloadedAsset {
            asset_id,
            role: "image".to_string(),
            mime_type: mime.to_string(),
            sha256: sha.to_string(),
            bytes,
            width,
            height,
        });
    }

    // 下载文件快照附件（<= 1 MiB）
    if let Some(file_blobs) = v.get("fileBlobs").and_then(Value::as_array) {
        if file_blobs.len() != content.paths.len() {
            return Err(HostError::new(
                "INVALID_ARGUMENT",
                "剪贴板文件附件数量不匹配",
            ));
        }
        for (idx, fb) in file_blobs.iter().enumerate() {
            let sha = fb
                .get("sha256")
                .and_then(Value::as_str)
                .filter(|s| super::is_digest(s))
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "剪贴板文件摘要无效"))?;
            let mime = fb
                .get("mimeType")
                .and_then(Value::as_str)
                .unwrap_or("application/octet-stream");
            let object_path = format!("{}/{sha}", session.user.id);
            let bytes = client
                .download_storage_object(
                    &session.access_token,
                    CLIPBOARD_BLOBS_BUCKET,
                    &object_path,
                )
                .await?;
            if bytes.is_empty() || bytes.len() > MAX_CLIPBOARD_BLOB_BYTES {
                return Err(HostError::new("QUOTA_EXCEEDED", "云端剪贴板文件超过 1 MiB"));
            }
            if crate::util::sha256_hex(&bytes) != sha {
                return Err(HostError::new("CONFLICT", "云端剪贴板文件校验失败"));
            }
            total_blob_bytes = total_blob_bytes.saturating_add(bytes.len());
            if total_blob_bytes > MAX_CLIPBOARD_BLOB_BYTES {
                return Err(HostError::new(
                    "QUOTA_EXCEEDED",
                    "云端剪贴板文件总大小超过 1 MiB",
                ));
            }
            let asset_id = crate::plugins::id("asset");
            content.paths[idx].snapshot_asset_id = Some(asset_id.clone());
            content.paths[idx].availability = "available".to_string();
            content.paths[idx].error = None;
            content.paths[idx].byte_size = Some(bytes.len() as u64);
            downloaded.push(DownloadedAsset {
                asset_id,
                role: "file-snapshot".to_string(),
                mime_type: mime.to_string(),
                sha256: sha.to_string(),
                bytes,
                width: None,
                height: None,
            });
        }
    }

    let payload_json = serde_json::to_string(&content)
        .map_err(|e| HostError::with_detail("SYNC_ENCODE", "序列化剪贴板内容失败", e))?;

    let root_buf = root.to_path_buf();
    let clip_id_owned = clip_id.to_string();
    tokio::task::spawn_blocking(move || {
        let assets_dir = root_buf.join("assets");
        if !downloaded.is_empty() {
            std::fs::create_dir_all(&assets_dir)
                .map_err(|e| HostError::io("SYNC_IO", "创建剪贴板资产目录失败", e))?;
            for asset in &downloaded {
                let dest = assets_dir.join(&asset.asset_id);
                std::fs::write(&dest, &asset.bytes)
                    .map_err(|e| HostError::io("SYNC_IO", "写入剪贴板资产失败", e))?;
            }
        }

        let mut conn = open_sol_db(&root_buf)?;
        let tx = conn
            .transaction()
            .map_err(|e| HostError::io("SYNC_DB", "开启剪贴板写入事务失败", e))?;

        let now = crate::util::now_millis_i64();
        for asset in &downloaded {
            tx.execute(
                "INSERT INTO asset(id, owner_plugin_id, relative_path, mime_type, byte_size, content_hash, created_at, width, height)
                 VALUES (?1, NULL, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    asset.asset_id,
                    asset.mime_type,
                    asset.bytes.len() as i64,
                    asset.sha256,
                    now,
                    asset.width,
                    asset.height,
                ],
            )
            .map_err(|e| HostError::io("SYNC_DB", "写入剪贴板资产元数据失败", e))?;
        }

        tx.execute(
            "INSERT INTO clipboard_item
             (id, primary_kind, payload_json, preview, content_hash, snapshot_state, created_at, last_used_at, pinned)
             VALUES (?1, ?2, ?3, ?4, ?5, 'ready', ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
               payload_json = excluded.payload_json,
               preview = excluded.preview,
               pinned = excluded.pinned,
               last_used_at = MAX(COALESCE(clipboard_item.last_used_at, 0), COALESCE(excluded.last_used_at, 0))",
            params![
                clip_id_owned,
                kind,
                payload_json,
                preview,
                content_hash,
                created_at,
                last_used_at,
                i64::from(pinned),
            ],
        )
        .map_err(|e| HostError::io("SYNC_DB", "写入剪贴板记录失败", e))?;

        for asset in &downloaded {
            tx.execute(
                "INSERT OR IGNORE INTO clipboard_asset(item_id, asset_id, role) VALUES (?1, ?2, ?3)",
                params![clip_id_owned, asset.asset_id, asset.role],
            )
            .map_err(|e| HostError::io("SYNC_DB", "关联剪贴板资产失败", e))?;
        }

        if let Err(err) = tx.commit() {
            for asset in &downloaded {
                let _ = std::fs::remove_file(assets_dir.join(&asset.asset_id));
            }
            return Err(HostError::io("SYNC_DB", "提交剪贴板记录失败", err));
        }

        Ok::<(), HostError>(())
    })
    .await
    .map_err(|e| HostError::with_detail("SYNC_DB", "写入剪贴板记录失败", e))??;

    Ok(())
}

/// 文本超过 64 KiB 时自动 gzip 压缩为 `{ "__solEncoding": "gzip-base64", "data": "..." }`。
fn encode_text_payload(text: &str) -> HostResult<Value> {
    if text.len() > MAX_SYNC_TEXT_BYTES {
        return Err(HostError::new("QUOTA_EXCEEDED", "同步文本超过 8 MiB 上限"));
    }
    if text.len() <= GZIP_COMPRESS_THRESHOLD {
        return Ok(Value::String(text.to_string()));
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(text.as_bytes())
        .map_err(|e| HostError::with_detail("SYNC_ENCODE", "压缩同步文本失败", e))?;
    let compressed = encoder
        .finish()
        .map_err(|e| HostError::with_detail("SYNC_ENCODE", "完成压缩同步文本失败", e))?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(compressed);
    Ok(json!({
        "__solEncoding": GZIP_ENCODING_TAG,
        "data": b64,
    }))
}

fn decode_text_payload(val: &Value) -> HostResult<String> {
    if let Some(s) = val.as_str() {
        return Ok(s.to_string());
    }
    if val.get("__solEncoding").and_then(Value::as_str) == Some(GZIP_ENCODING_TAG)
        && let Some(b64) = val.get("data").and_then(Value::as_str)
    {
        let compressed = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| HostError::with_detail("SYNC_DECODE", "解码压缩同步文本失败", e))?;
        let decoder = GzDecoder::new(&compressed[..]);
        let mut limited = decoder.take((MAX_SYNC_TEXT_BYTES + 1) as u64);
        let mut out = String::new();
        limited
            .read_to_string(&mut out)
            .map_err(|e| HostError::with_detail("SYNC_DECODE", "解压同步文本失败", e))?;
        if out.len() > MAX_SYNC_TEXT_BYTES {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "解压后的同步文本超过 8 MiB",
            ));
        }
        return Ok(out);
    }
    Err(HostError::new("INVALID_ARGUMENT", "插件文件内容格式无效"))
}

fn encode_kv_payload(val: &Value) -> HostResult<Value> {
    let raw = serde_json::to_string(val)
        .map_err(|e| HostError::with_detail("SYNC_ENCODE", "序列化插件数据失败", e))?;
    if raw.len() > MAX_SYNC_TEXT_BYTES {
        return Err(HostError::new(
            "QUOTA_EXCEEDED",
            "插件 KV 数据超过 8 MiB 上限",
        ));
    }
    if raw.len() <= GZIP_COMPRESS_THRESHOLD {
        return Ok(val.clone());
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(raw.as_bytes())
        .map_err(|e| HostError::with_detail("SYNC_ENCODE", "压缩插件数据失败", e))?;
    let compressed = encoder
        .finish()
        .map_err(|e| HostError::with_detail("SYNC_ENCODE", "完成压缩插件数据失败", e))?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(compressed);
    Ok(json!({
        "__solEncoding": "gzip-json",
        "data": b64,
    }))
}

fn decode_kv_payload(val: &Value) -> HostResult<Value> {
    if val.get("__solEncoding").and_then(Value::as_str) == Some("gzip-json")
        && let Some(b64) = val.get("data").and_then(Value::as_str)
    {
        let compressed = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| HostError::with_detail("SYNC_DECODE", "解码压缩插件数据失败", e))?;
        let decoder = GzDecoder::new(&compressed[..]);
        let mut limited = decoder.take((MAX_SYNC_TEXT_BYTES + 1) as u64);
        let mut raw = String::new();
        limited
            .read_to_string(&mut raw)
            .map_err(|e| HostError::with_detail("SYNC_DECODE", "解压插件数据失败", e))?;
        if raw.len() > MAX_SYNC_TEXT_BYTES {
            return Err(HostError::new(
                "QUOTA_EXCEEDED",
                "解压后的插件数据超过 8 MiB",
            ));
        }
        return serde_json::from_str(&raw)
            .map_err(|e| HostError::with_detail("SYNC_DECODE", "解析解压后的插件数据失败", e));
    }
    Ok(val.clone())
}

/// 比较两条记录的语义等价性：
/// - 剪贴板忽略 `lastUsedAt`，避免两台设备粘贴同一记录触发冲突或无意义推送；
/// - 插件清单忽略 ZIP 重打包导致的 `packageSha256`/`packageSize` 哈希波动，仅比较 version/enabled/sourceId。
fn values_effectively_equal(area: Area, a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(av), Some(bv)) => match area {
            Area::Clipboard => strip_clipboard_ephemeral(av) == strip_clipboard_ephemeral(bv),
            Area::Installations => {
                av.get("version") == bv.get("version")
                    && av.get("enabled") == bv.get("enabled")
                    && av.get("sourceId") == bv.get("sourceId")
            }
            _ => av == bv,
        },
        _ => false,
    }
}

fn strip_clipboard_ephemeral(v: &Value) -> Value {
    let mut cloned = v.clone();
    if let Some(obj) = cloned.as_object_mut() {
        obj.remove("lastUsedAt");
    }
    cloned
}

fn is_untouched_default(
    app: &AppHandle,
    area: Area,
    key: &str,
    local_val: Option<&Value>,
    default_settings: &Value,
) -> bool {
    let Some(local) = local_val else {
        return true;
    };
    match area {
        Area::Preferences => {
            if GLOBAL_PREF_KEYS.contains(&key) || DEVICE_PREF_KEYS.contains(&key) {
                return default_settings.get(key) == Some(local);
            }
            false
        }
        Area::Options => {
            if let Some((plugin_id, field_key)) = key.split_once('/') {
                let defaults = crate::plugins::plugin_option_defaults(app, plugin_id);
                return defaults.get(field_key) == Some(local);
            }
            false
        }
        _ => false,
    }
}

fn baseline_as_map(
    store: &LocalStore,
    account_id: &str,
    area: Area,
) -> HostResult<HashMap<ScopedKey, ParsedBaseline>> {
    let entries = store.load_baseline(account_id, area)?;
    let mut map = HashMap::with_capacity(entries.len());
    for entry in entries {
        let value = entry
            .value_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        map.insert(
            (entry.scope, entry.key),
            ParsedBaseline {
                seq: entry.seq,
                deleted: entry.deleted,
                value,
            },
        );
    }
    Ok(map)
}

async fn read_local_area_async(
    app: &AppHandle,
    root: &Path,
    area: Area,
    own_device_scope: &str,
    include_clipboard_files: bool,
) -> HostResult<LocalAreaState> {
    let option_scopes: HashMap<String, HashMap<String, String>> = if area == Area::Options {
        let state = app.state::<AppState>();
        let ids: Vec<String> = state
            .plugins
            .installed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect();
        ids.into_iter()
            .map(|id| {
                let scopes = crate::plugins::plugin_option_field_scopes(app, &id);
                (id, scopes)
            })
            .collect()
    } else {
        HashMap::new()
    };

    let root_buf = root.to_path_buf();
    let dev_scope = own_device_scope.to_string();
    tokio::task::spawn_blocking(move || {
        read_local_area(
            &root_buf,
            area,
            &dev_scope,
            include_clipboard_files,
            &option_scopes,
        )
    })
    .await
    .map_err(|e| HostError::with_detail("SYNC_IO", "读取本机同步状态失败", e))?
}

fn file_mtime_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or_else(crate::util::now_millis_i64)
}

fn read_local_area(
    root: &Path,
    area: Area,
    own_device_scope: &str,
    include_clipboard_files: bool,
    option_scopes: &HashMap<String, HashMap<String, String>>,
) -> HostResult<LocalAreaState> {
    let mut state = LocalAreaState::default();
    match area {
        Area::Preferences => {
            let path = root.join("settings.json");
            if path.exists() {
                let mtime = file_mtime_ms(&path);
                let raw = std::fs::read_to_string(&path)
                    .map_err(|e| HostError::with_detail("SYNC_IO", "读取本机设置文件失败", e))?;
                let doc: Value = serde_json::from_str(&raw)
                    .map_err(|e| HostError::with_detail("SYNC_IO", "解析本机设置文件失败", e))?;
                let values = doc
                    .get("values")
                    .and_then(Value::as_object)
                    .ok_or_else(|| HostError::new("SYNC_IO", "本机设置文件缺少 values 字段"))?;

                for &key in GLOBAL_PREF_KEYS {
                    if let Some(v) = values.get(key) {
                        state.items.insert(
                            (GLOBAL_SCOPE.to_string(), key.to_string()),
                            LocalItem {
                                value: v.clone(),
                                updated_at: mtime,
                            },
                        );
                    }
                }
                for &key in DEVICE_PREF_KEYS {
                    if let Some(v) = values.get(key) {
                        state.items.insert(
                            (own_device_scope.to_string(), key.to_string()),
                            LocalItem {
                                value: v.clone(),
                                updated_at: mtime,
                            },
                        );
                    }
                }
                if let Some(map) = values.get("pluginPreferences").and_then(Value::as_object) {
                    for (plugin_id, pref) in map {
                        state.items.insert(
                            (GLOBAL_SCOPE.to_string(), format!("pluginPref/{plugin_id}")),
                            LocalItem {
                                value: pref.clone(),
                                updated_at: mtime,
                            },
                        );
                    }
                }
                if let Some(map) = values.get("commandPreferences").and_then(Value::as_object) {
                    for (command_id, pref) in map {
                        state.items.insert(
                            (GLOBAL_SCOPE.to_string(), format!("cmdPref/{command_id}")),
                            LocalItem {
                                value: pref.clone(),
                                updated_at: mtime,
                            },
                        );
                    }
                }
                if let Some(sources) = values.get("pluginSources").and_then(Value::as_array) {
                    for source in sources {
                        let Some(id) = source.get("id").and_then(Value::as_str) else {
                            continue;
                        };
                        if id == crate::settings::OFFICIAL_SOURCE_ID {
                            continue;
                        }
                        let is_local_dir =
                            source.get("kind").and_then(Value::as_str) == Some("directory");
                        let (scope, key) = if is_local_dir {
                            (own_device_scope.to_string(), format!("localSource/{id}"))
                        } else {
                            (GLOBAL_SCOPE.to_string(), format!("source/{id}"))
                        };
                        state.items.insert(
                            (scope, key),
                            LocalItem {
                                value: source.clone(),
                                updated_at: mtime,
                            },
                        );
                    }
                }
            }
        }
        Area::Installations => {
            for dev_id in dev_plugin_ids(root)? {
                state.skipped.insert((GLOBAL_SCOPE.to_string(), dev_id));
            }
            let conn = open_sol_db(root)
                .map_err(|e| HostError::with_detail("SYNC_IO", "打开本机数据库失败", e))?;
            let mut stmt = conn
                .prepare(
                    "SELECT p.id, p.version, p.enabled, p.source_id, p.installed_at
                     FROM installed_plugin p
                     WHERE NOT EXISTS (
                         SELECT 1 FROM development_plugin d WHERE d.plugin_id = p.id
                     )",
                )
                .map_err(|e| HostError::with_detail("SYNC_IO", "查询已安装插件失败", e))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)? != 0,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                })
                .map_err(|e| HostError::with_detail("SYNC_IO", "读取已安装插件列表失败", e))?;
            for row in rows {
                let (id, version, enabled, source_id, installed_at) = row
                    .map_err(|e| HostError::with_detail("SYNC_IO", "解析已安装插件记录失败", e))?;
                let plugin_dir = root.join("plugins").join(&id).join(&version);
                if !plugin_dir.is_dir() {
                    state.skipped.insert((GLOBAL_SCOPE.to_string(), id));
                    continue;
                }
                match crate::plugins::distribution::sync_archive(&plugin_dir) {
                    Ok((archive_path, sha256)) => {
                        let byte_size = std::fs::metadata(&archive_path)
                            .map(|m| m.len())
                            .unwrap_or(0);
                        if byte_size == 0 || byte_size > MAX_PLUGIN_PACKAGE_BYTES as u64 {
                            state.skipped.insert((GLOBAL_SCOPE.to_string(), id));
                            continue;
                        }
                        state.items.insert(
                            (GLOBAL_SCOPE.to_string(), id.clone()),
                            LocalItem {
                                value: json!({
                                    "version": version,
                                    "enabled": enabled,
                                    "sourceId": source_id,
                                    "packageSha256": sha256,
                                    "packageSize": byte_size,
                                }),
                                updated_at: installed_at,
                            },
                        );
                        state.packages.insert(
                            id.clone(),
                            LocalPackageRef {
                                path: archive_path,
                                sha256,
                                byte_size,
                                plugin_id: id,
                                version,
                            },
                        );
                    }
                    Err(error) => {
                        log::warn!("打包插件 {id} 用于同步失败：{}", error.message);
                        state.skipped.insert((GLOBAL_SCOPE.to_string(), id));
                    }
                }
            }
        }
        Area::Options => {
            let installed = installed_plugin_ids(root)?;
            let dir = crate::paths::plugin_settings_dir(root);
            if dir.exists() {
                let entries = std::fs::read_dir(&dir)
                    .map_err(|e| HostError::with_detail("SYNC_IO", "读取插件设置目录失败", e))?;
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("json") {
                        continue;
                    }
                    let Some(plugin_id) = path.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if plugin_id.starts_with('.') || !installed.contains(plugin_id) {
                        continue;
                    }
                    let mtime = file_mtime_ms(&path);
                    let Some(values) = std::fs::read_to_string(&path)
                        .ok()
                        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                        .and_then(|doc| doc.get("values").cloned())
                        .and_then(|v| v.as_object().cloned())
                    else {
                        log::warn!("插件设置文件损坏，跳过同步：{plugin_id}");
                        continue;
                    };
                    let field_scopes = option_scopes.get(plugin_id);
                    for (field_key, field_val) in values {
                        let scope_str = field_scopes
                            .and_then(|m| m.get(&field_key))
                            .map(String::as_str)
                            .unwrap_or("global");
                        if scope_str == "local" {
                            continue;
                        }
                        let target_scope = if scope_str == "device" {
                            own_device_scope.to_string()
                        } else {
                            GLOBAL_SCOPE.to_string()
                        };
                        let record_key = format!("{plugin_id}/{field_key}");
                        if record_key.len() > 512 {
                            continue;
                        }
                        state.items.insert(
                            (target_scope, record_key),
                            LocalItem {
                                value: field_val,
                                updated_at: mtime,
                            },
                        );
                    }
                }
            }
        }
        Area::Entries => {
            let conn = open_sol_db(root)
                .map_err(|e| HostError::with_detail("SYNC_IO", "打开本机数据库失败", e))?;
            let mut stmt = conn
                .prepare("SELECT plugin_id, key, scope, value_json, updated_at FROM plugin_storage")
                .map_err(|e| HostError::with_detail("SYNC_IO", "查询插件数据失败", e))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                })
                .map_err(|e| HostError::with_detail("SYNC_IO", "读取插件数据列表失败", e))?;
            for row in rows {
                let (plugin_id, entry_key, kv_scope, value_json, updated_at) =
                    row.map_err(|e| HostError::with_detail("SYNC_IO", "解析插件数据记录失败", e))?;
                if kv_scope == "local" {
                    continue;
                }
                let sync_scope = if kv_scope == "device" {
                    own_device_scope.to_string()
                } else {
                    GLOBAL_SCOPE.to_string()
                };
                let record_key = format!("kv/{plugin_id}/{entry_key}");
                if record_key.len() > 512 || record_key.contains('\0') {
                    continue;
                }
                if value_json.len() > MAX_SYNC_TEXT_BYTES {
                    state.skipped.insert((sync_scope, record_key));
                    continue;
                }
                match serde_json::from_str::<Value>(&value_json)
                    .ok()
                    .and_then(|val| encode_kv_payload(&val).ok())
                {
                    Some(encoded) => {
                        state.items.insert(
                            (sync_scope, record_key),
                            LocalItem {
                                value: encoded,
                                updated_at,
                            },
                        );
                    }
                    None => {
                        state.skipped.insert((sync_scope, record_key));
                    }
                }
            }

            for (dir, sync_scope) in [
                (crate::paths::plugin_data_dir(root), GLOBAL_SCOPE),
                (crate::paths::plugin_device_data_dir(root), own_device_scope),
            ] {
                if !dir.exists() {
                    continue;
                }
                let Ok(plugin_dirs) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for plugin_entry in plugin_dirs.flatten() {
                    let plugin_path = plugin_entry.path();
                    if !plugin_path.is_dir() {
                        continue;
                    }
                    let Some(plugin_id) = plugin_entry.file_name().to_str().map(str::to_owned)
                    else {
                        continue;
                    };
                    if !crate::settings::is_plugin_command(&format!("{plugin_id}:check")) {
                        continue;
                    }
                    collect_plugin_files(&plugin_path, &plugin_id, sync_scope, &mut state);
                }
            }
        }
        Area::Clipboard => {
            let conn = open_sol_db(root)
                .map_err(|e| HostError::with_detail("SYNC_IO", "打开本机数据库失败", e))?;
            {
                let mut stmt = conn
                    .prepare("SELECT clip_id FROM workspace_clipboard_removal")
                    .map_err(|e| HostError::with_detail("SYNC_IO", "查询剪贴板删除记录失败", e))?;
                let rows = stmt
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(|e| HostError::with_detail("SYNC_IO", "读取剪贴板删除记录失败", e))?;
                state.explicit_removals = rows.flatten().collect();
            }

            let mut stmt = conn
                .prepare(
                    "SELECT id, primary_kind, payload_json, preview, content_hash, created_at, last_used_at, pinned
                     FROM clipboard_item
                     WHERE snapshot_state = 'ready'
                     ORDER BY pinned DESC, created_at DESC, id DESC
                     LIMIT ?1",
                )
                .map_err(|e| HostError::with_detail("SYNC_IO", "查询剪贴板历史失败", e))?;
            let rows = stmt
                .query_map(params![CLIPBOARD_SYNC_LIMIT], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, Option<i64>>(6)?,
                        row.get::<_, i64>(7)? != 0,
                    ))
                })
                .map_err(|e| HostError::with_detail("SYNC_IO", "读取剪贴板历史失败", e))?;

            for row in rows {
                let (
                    id,
                    kind,
                    payload_json,
                    preview,
                    content_hash,
                    created_at,
                    last_used_at,
                    pinned,
                ) = row.map_err(|e| HostError::with_detail("SYNC_IO", "解析剪贴板记录失败", e))?;
                let sk = (GLOBAL_SCOPE.to_string(), id.clone());
                if payload_json.len() > MAX_CLIPBOARD_BLOB_BYTES {
                    state.skipped.insert(sk);
                    continue;
                }
                if kind == "paths" && !include_clipboard_files {
                    state.skipped.insert(sk);
                    continue;
                }
                let Ok(content) = serde_json::from_str::<Content>(&payload_json) else {
                    state.skipped.insert(sk);
                    continue;
                };
                match build_sync_clipboard_item(
                    root,
                    &conn,
                    &kind,
                    &content,
                    &preview,
                    &content_hash,
                    created_at,
                    last_used_at,
                    pinned,
                    payload_json.len(),
                ) {
                    Some((sync_val, item_blobs)) => {
                        state.items.insert(
                            sk,
                            LocalItem {
                                value: sync_val,
                                updated_at: last_used_at.unwrap_or(created_at),
                            },
                        );
                        if !item_blobs.is_empty() {
                            state.blobs.insert(id, item_blobs);
                        }
                    }
                    None => {
                        state.skipped.insert(sk);
                    }
                }
            }
        }
    }

    for item in state.items.values_mut() {
        sanitize_json_for_postgres(&mut item.value);
    }
    Ok(state)
}

#[allow(clippy::too_many_arguments)]
fn build_sync_clipboard_item(
    root: &Path,
    conn: &Connection,
    kind: &str,
    content: &Content,
    preview: &str,
    content_hash: &str,
    created_at: i64,
    last_used_at: Option<i64>,
    pinned: bool,
    payload_bytes: usize,
) -> Option<(Value, Vec<LocalBlobRef>)> {
    let mut total_bytes = payload_bytes;
    let mut blobs: Vec<LocalBlobRef> = Vec::new();
    let mut sanitized_content = content.clone();
    let mut image_blob_json = Value::Null;
    let mut file_blobs_json: Vec<Value> = Vec::new();

    if let Some(ref img) = content.image {
        let blob = load_clipboard_asset_ref(root, conn, &img.asset_id, "image")?;
        if blob.byte_size > MAX_CLIPBOARD_BLOB_BYTES {
            return None;
        }
        total_bytes = total_bytes.saturating_add(blob.byte_size);
        if total_bytes > MAX_CLIPBOARD_BLOB_BYTES {
            return None;
        }
        image_blob_json = json!({
            "sha256": blob.sha256,
            "mimeType": blob.mime_type,
            "byteSize": blob.byte_size,
        });
        sanitized_content.image = Some(StoredImage {
            asset_id: String::new(),
            mime_type: img.mime_type.clone(),
            width: img.width,
            height: img.height,
            name: img.name.clone(),
        });
        blobs.push(blob);
    }

    if kind == "paths" {
        if content.paths.is_empty() {
            return None;
        }
        let mut sanitized_paths = Vec::with_capacity(content.paths.len());
        for p in &content.paths {
            if p.kind != "file" || p.availability != "available" {
                return None;
            }
            let asset_id = p.snapshot_asset_id.as_deref()?;
            let blob = load_clipboard_asset_ref(root, conn, asset_id, "file")?;
            if blob.byte_size > MAX_CLIPBOARD_BLOB_BYTES {
                return None;
            }
            total_bytes = total_bytes.saturating_add(blob.byte_size);
            if total_bytes > MAX_CLIPBOARD_BLOB_BYTES {
                return None;
            }
            file_blobs_json.push(json!({
                "sha256": blob.sha256,
                "mimeType": blob.mime_type,
                "byteSize": blob.byte_size,
            }));
            sanitized_paths.push(StoredPath {
                path: p.name.clone(),
                name: p.name.clone(),
                kind: "file".to_string(),
                availability: "available".to_string(),
                snapshot_asset_id: None,
                error: None,
                byte_size: Some(blob.byte_size as u64),
                modified_at: p.modified_at,
            });
            blobs.push(blob);
        }
        sanitized_content.paths = sanitized_paths;
    } else {
        sanitized_content.paths.clear();
    }

    let mut obj = json!({
        "kind": kind,
        "content": sanitized_content,
        "preview": preview,
        "contentHash": content_hash,
        "createdAt": created_at,
        "lastUsedAt": last_used_at,
        "pinned": pinned,
    });
    if !image_blob_json.is_null() {
        obj["imageBlob"] = image_blob_json;
    }
    if !file_blobs_json.is_empty() {
        obj["fileBlobs"] = Value::Array(file_blobs_json);
    }

    let serialized_len = serde_json::to_vec(&obj).ok()?.len();
    if serialized_len > MAX_CLIPBOARD_BLOB_BYTES {
        return None;
    }

    Some((obj, blobs))
}

fn load_clipboard_asset_ref(
    root: &Path,
    conn: &Connection,
    asset_id: &str,
    role: &str,
) -> Option<LocalBlobRef> {
    let (relative_path, mime_type, byte_size, content_hash): (String, String, i64, String) = conn
        .query_row(
            "SELECT relative_path, mime_type, byte_size, content_hash FROM asset WHERE id = ?1",
            params![asset_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .ok()?;
    if byte_size <= 0 || byte_size as usize > MAX_CLIPBOARD_BLOB_BYTES {
        return None;
    }
    let file_path = root.join("assets").join(&relative_path);
    let actual_size = std::fs::metadata(&file_path).ok()?.len();
    if actual_size == 0 || actual_size as usize > MAX_CLIPBOARD_BLOB_BYTES {
        return None;
    }
    if !super::is_digest(&content_hash) {
        return None;
    }
    Some(LocalBlobRef {
        sha256: content_hash,
        role: role.to_string(),
        mime_type,
        byte_size: actual_size as usize,
        file_path,
    })
}

fn sanitize_json_for_postgres(value: &mut Value) {
    match value {
        Value::String(s) => {
            if s.contains('\0') {
                *s = s.replace('\0', "");
            }
        }
        Value::Array(items) => {
            for item in items {
                sanitize_json_for_postgres(item);
            }
        }
        Value::Object(map) => {
            let needs_key_fix = map.keys().any(|k| k.contains('\0'));
            if needs_key_fix {
                let old = std::mem::take(map);
                for (k, mut v) in old {
                    sanitize_json_for_postgres(&mut v);
                    map.insert(k.replace('\0', ""), v);
                }
            } else {
                for v in map.values_mut() {
                    sanitize_json_for_postgres(v);
                }
            }
        }
        _ => {}
    }
}

fn collect_plugin_files(
    plugin_dir: &Path,
    plugin_id: &str,
    sync_scope: &str,
    state: &mut LocalAreaState,
) {
    let mut stack = vec![(plugin_dir.to_path_buf(), String::new())];
    while let Some((dir, rel_prefix)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.ends_with(".tmp") {
                continue;
            }
            let rel = if rel_prefix.is_empty() {
                name
            } else {
                format!("{rel_prefix}/{name}")
            };
            if meta.is_dir() {
                stack.push((path, rel));
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            let record_key = format!("file/{plugin_id}/{rel}");
            if record_key.len() > 512 || record_key.contains('\0') {
                continue;
            }
            let sk = (sync_scope.to_string(), record_key);
            if meta.len() > MAX_SYNC_TEXT_BYTES as u64 {
                state.skipped.insert(sk);
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                state.skipped.insert(sk);
                continue;
            };
            let Ok(encoded) = encode_text_payload(&text) else {
                state.skipped.insert(sk);
                continue;
            };
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or_else(crate::util::now_millis_i64);
            state.items.insert(
                sk,
                LocalItem {
                    value: encoded,
                    updated_at: mtime,
                },
            );
        }
    }
}

fn installed_plugin_ids(root: &Path) -> HostResult<HashSet<String>> {
    let conn = open_sol_db(root)
        .map_err(|e| HostError::with_detail("SYNC_IO", "打开本机数据库失败", e))?;
    let mut stmt = conn
        .prepare("SELECT id FROM installed_plugin")
        .map_err(|e| HostError::with_detail("SYNC_IO", "查询已安装插件失败", e))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| HostError::with_detail("SYNC_IO", "读取已安装插件失败", e))?;
    rows.collect::<Result<HashSet<_>, _>>()
        .map_err(|e| HostError::with_detail("SYNC_IO", "解析已安装插件失败", e))
}

fn dev_plugin_ids(root: &Path) -> HostResult<HashSet<String>> {
    let conn = open_sol_db(root)
        .map_err(|e| HostError::with_detail("SYNC_IO", "打开本机数据库失败", e))?;
    let mut stmt = conn
        .prepare("SELECT plugin_id FROM development_plugin")
        .map_err(|e| HostError::with_detail("SYNC_IO", "查询开发插件失败", e))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| HostError::with_detail("SYNC_IO", "读取开发插件失败", e))?;
    rows.collect::<Result<HashSet<_>, _>>()
        .map_err(|e| HostError::with_detail("SYNC_IO", "解析开发插件失败", e))
}

fn clear_clipboard_removals(root: &Path, clip_ids: &[String]) {
    if let Ok(conn) = open_sol_db(root) {
        for id in clip_ids {
            let _ = conn.execute(
                "DELETE FROM workspace_clipboard_removal WHERE clip_id = ?1",
                params![id],
            );
        }
    }
}

fn chunk_changes(changes: &[SyncChangePayload]) -> Vec<&[SyncChangePayload]> {
    let mut batches = Vec::new();
    let mut start = 0;
    while start < changes.len() {
        let mut end = start;
        let mut bytes = 0usize;
        while end < changes.len() && (end - start) < PUSH_BATCH_MAX_ITEMS {
            let item_bytes = serde_json::to_vec(&changes[end])
                .map(|b| b.len())
                .unwrap_or(0);
            if end > start && bytes + item_bytes > PUSH_BATCH_MAX_BYTES {
                break;
            }
            bytes += item_bytes;
            end += 1;
        }
        batches.push(&changes[start..end]);
        start = end;
    }
    batches
}

fn open_sol_db(root: &Path) -> HostResult<Connection> {
    let conn = Connection::open(root.join("sol.db"))
        .map_err(|e| HostError::io("SYNC_DB", "打开 sol.db 失败", e))?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
        .map_err(|e| HostError::io("SYNC_DB", "配置 sol.db 连接失败", e))?;
    Ok(conn)
}

fn summarize_value(val: Option<&Value>) -> String {
    match val {
        None => "已删除".to_string(),
        Some(Value::String(s)) => s.chars().take(48).collect(),
        Some(v) => v.to_string().chars().take(64).collect(),
    }
}

fn hostname() -> String {
    crate::util::hostname()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_split_between_global_and_device_scopes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let settings = json!({
            "schemaVersion": 1,
            "revision": 1,
            "values": {
                "theme": "dark",
                "hotkey": "Alt+Space",
                "fileSearchDirectories": ["C:\\Work"],
                "pluginPreferences": {
                    "com.sol.markdown": { "autoDetach": true, "launchAtStartup": false, "sessionIdleMinutes": "inherit" }
                },
                "commandPreferences": {
                    "com.sol.markdown:open": { "enabled": true, "minimizeTo": "inherit" }
                },
                "pluginSources": [
                    { "id": "sol-official-market", "name": "官方", "kind": "index", "url": "sol://official-market", "enabled": true },
                    { "id": "remote-idx", "name": "社区", "kind": "index", "url": "https://example.com/index.json", "enabled": true },
                    { "id": "local-dir", "name": "本地", "kind": "directory", "url": "C:\\Plugins", "enabled": true }
                ]
            }
        });
        std::fs::write(root.join("settings.json"), settings.to_string()).unwrap();

        let dev_scope = device_scope("dev-1");
        let state =
            read_local_area(root, Area::Preferences, &dev_scope, false, &HashMap::new()).unwrap();

        assert!(
            state
                .items
                .contains_key(&(GLOBAL_SCOPE.into(), "theme".into()))
        );
        assert!(
            state
                .items
                .contains_key(&(GLOBAL_SCOPE.into(), "pluginPref/com.sol.markdown".into()))
        );
        assert!(
            state
                .items
                .contains_key(&(GLOBAL_SCOPE.into(), "cmdPref/com.sol.markdown:open".into()))
        );
        assert!(
            state
                .items
                .contains_key(&(GLOBAL_SCOPE.into(), "source/remote-idx".into()))
        );
        assert!(
            !state
                .items
                .contains_key(&(GLOBAL_SCOPE.into(), "source/sol-official-market".into()))
        );

        assert!(
            state
                .items
                .contains_key(&(dev_scope.clone(), "hotkey".into()))
        );
        assert!(
            state
                .items
                .contains_key(&(dev_scope.clone(), "fileSearchDirectories".into()))
        );
        assert!(
            state
                .items
                .contains_key(&(dev_scope.clone(), "localSource/local-dir".into()))
        );
        assert!(
            !state
                .items
                .contains_key(&(GLOBAL_SCOPE.into(), "hotkey".into()))
        );
    }

    #[test]
    fn entries_route_by_scope_and_compress_large_markdown_notes_over_1_mib() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let conn = crate::usage::try_open(&root.join("sol.db")).unwrap();

        conn.execute(
            "INSERT INTO plugin_storage (plugin_id, key, scope, value_json, updated_at) VALUES (?1, ?2, ?3, ?4, 100)",
            params!["com.sol.developer-tools", "projects", "device", r#"[{"root":"C:\\proj"}]"#],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO plugin_storage (plugin_id, key, scope, value_json, updated_at) VALUES (?1, ?2, ?3, ?4, 101)",
            params!["com.sol.screenshot", "screenshot_history", "local", "[]"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO plugin_storage (plugin_id, key, scope, value_json, updated_at) VALUES (?1, ?2, ?3, ?4, 102)",
            params!["com.sol.calc-pad", "sheets", "global", r#"{"active":0}"#],
        )
        .unwrap();
        drop(conn);

        let notes_dir = crate::paths::plugin_data_dir(root)
            .join("com.sol.markdown")
            .join("notes");
        std::fs::create_dir_all(&notes_dir).unwrap();
        let big_markdown =
            "# 大笔记\n".to_string() + &"这是一段可压缩的 Markdown 正文内容。\n".repeat(45_000);
        assert!(big_markdown.len() > 1024 * 1024);
        std::fs::write(notes_dir.join("big.md"), &big_markdown).unwrap();

        let dev_dir = crate::paths::plugin_device_data_dir(root)
            .join("com.sol.markdown")
            .join("workspace");
        std::fs::create_dir_all(&dev_dir).unwrap();
        std::fs::write(
            dev_dir.join("folders.json"),
            r#"[{"displayPath":"D:\\Docs"}]"#,
        )
        .unwrap();

        let local_dir = crate::paths::plugin_local_data_dir(root)
            .join("com.sol.screenshot")
            .join("history");
        std::fs::create_dir_all(&local_dir).unwrap();
        std::fs::write(local_dir.join("shot.txt"), "data:image/png;base64,abc").unwrap();

        let dev_scope = device_scope("dev-a");
        let state =
            read_local_area(root, Area::Entries, &dev_scope, false, &HashMap::new()).unwrap();

        assert!(state.items.contains_key(&(
            dev_scope.clone(),
            "kv/com.sol.developer-tools/projects".into()
        )));
        assert!(state.items.contains_key(&(
            dev_scope.clone(),
            "file/com.sol.markdown/workspace/folders.json".into()
        )));
        assert!(
            state
                .items
                .contains_key(&(GLOBAL_SCOPE.into(), "kv/com.sol.calc-pad/sheets".into()))
        );
        assert!(!state.items.contains_key(&(
            GLOBAL_SCOPE.into(),
            "kv/com.sol.screenshot/screenshot_history".into()
        )));
        assert!(!state.items.contains_key(&(
            GLOBAL_SCOPE.into(),
            "file/com.sol.screenshot/history/shot.txt".into()
        )));

        let big_item = state
            .items
            .get(&(
                GLOBAL_SCOPE.into(),
                "file/com.sol.markdown/notes/big.md".into(),
            ))
            .expect("2 MiB Markdown note should sync via gzip compression");
        assert_eq!(
            big_item.value.get("__solEncoding").and_then(Value::as_str),
            Some(GZIP_ENCODING_TAG)
        );
        assert_eq!(decode_text_payload(&big_item.value).unwrap(), big_markdown);
    }

    #[test]
    fn clipboard_supports_files_toggle_skips_over_1_mib_and_ignores_last_used_at() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let conn = crate::usage::try_open(&root.join("sol.db")).unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();

        let small_text = serde_json::to_string(&Content {
            text: Some("hello world".into()),
            ..Content::default()
        })
        .unwrap();
        conn.execute(
            "INSERT INTO clipboard_item (id, primary_kind, payload_json, preview, content_hash, snapshot_state, created_at, pinned)
             VALUES ('clip-text', 'text', ?1, 'hello', 'h1', 'ready', 100, 0)",
            params![small_text],
        )
        .unwrap();

        let small_bytes = b"small-file-content";
        let small_sha = crate::util::sha256_hex(small_bytes);
        std::fs::write(root.join("assets").join("asset-small"), small_bytes).unwrap();
        conn.execute(
            "INSERT INTO asset (id, relative_path, mime_type, byte_size, content_hash, created_at)
             VALUES ('asset-small', 'asset-small', 'application/octet-stream', ?1, ?2, 102)",
            params![small_bytes.len() as i64, small_sha],
        )
        .unwrap();
        let small_file_content = serde_json::to_string(&Content {
            paths: vec![StoredPath {
                path: "/tmp/secret/small.txt".into(),
                name: "small.txt".into(),
                kind: "file".into(),
                availability: "available".into(),
                snapshot_asset_id: Some("asset-small".into()),
                error: None,
                byte_size: Some(small_bytes.len() as u64),
                modified_at: None,
            }],
            ..Content::default()
        })
        .unwrap();
        conn.execute(
            "INSERT INTO clipboard_item (id, primary_kind, payload_json, preview, content_hash, snapshot_state, created_at, pinned)
             VALUES ('clip-file', 'paths', ?1, 'small.txt', 'h3', 'ready', 102, 0)",
            params![small_file_content],
        )
        .unwrap();
        drop(conn);

        let dev_scope = device_scope("dev-a");
        let no_files =
            read_local_area(root, Area::Clipboard, &dev_scope, false, &HashMap::new()).unwrap();
        assert!(
            no_files
                .items
                .contains_key(&(GLOBAL_SCOPE.into(), "clip-text".into()))
        );
        assert!(
            !no_files
                .items
                .contains_key(&(GLOBAL_SCOPE.into(), "clip-file".into()))
        );

        let with_files =
            read_local_area(root, Area::Clipboard, &dev_scope, true, &HashMap::new()).unwrap();
        assert!(
            with_files
                .items
                .contains_key(&(GLOBAL_SCOPE.into(), "clip-file".into()))
        );
        assert_eq!(
            with_files.items[&(GLOBAL_SCOPE.into(), "clip-file".into())].value["content"]["paths"]
                [0]["path"],
            "small.txt"
        );

        let a = json!({ "kind": "text", "contentHash": "h1", "pinned": false, "lastUsedAt": 100 });
        let b = json!({ "kind": "text", "contentHash": "h1", "pinned": false, "lastUsedAt": 999 });
        assert!(values_effectively_equal(
            Area::Clipboard,
            Some(&a),
            Some(&b)
        ));
    }

    #[test]
    fn installation_equality_ignores_zip_hash_drift() {
        let local = json!({
            "version": "0.1.0",
            "enabled": true,
            "sourceId": "sol-official-market",
            "packageSha256": "fd58f47d128a67e267ca08f41d0c4ebb29470fb3afd222fe839ed2a258d2df47",
            "packageSize": 1000,
        });
        let remote = json!({
            "version": "0.1.0",
            "enabled": true,
            "sourceId": "sol-official-market",
            "packageSha256": "faa3327a4d011b684531454590e554723555131a32e5f9c3feeaa06c52758552",
            "packageSize": 1004,
        });
        assert!(values_effectively_equal(
            Area::Installations,
            Some(&local),
            Some(&remote)
        ));
    }

    #[test]
    fn markdown_three_way_merge_combines_disjoint_edits_and_detects_overlap() {
        let base = "line 1\nline 2\nline 3\nline 4\nline 5";
        let local = "line 1 edited\nline 2\nline 3\nline 4\nline 5";
        let remote = "line 1\nline 2\nline 3\nline 4\nline 5 edited";

        assert_eq!(
            merge_text_three_way(base, local, remote),
            MergeResult::Merged("line 1 edited\nline 2\nline 3\nline 4\nline 5 edited".into())
        );

        let conflict_remote = "line 1 other edit\nline 2\nline 3\nline 4\nline 5";
        assert_eq!(
            merge_text_three_way(base, local, conflict_remote),
            MergeResult::Conflict
        );
    }
}
