use super::client::{CLIPBOARD_BLOBS_BUCKET, PLUGIN_PACKAGES_BUCKET, SupabaseClient};
use super::store::{AccountPrefs, LocalStore, StoredIssue, join_record_key};
use super::types::{
    Area, AuthSession, MAX_PLUGIN_PACKAGE_BYTES, MAX_SYNC_DATA_BYTES, SyncChangePayload,
    WorkspaceDecision,
};
use crate::clipboard::history::{Content, StoredImage, StoredPath};
use crate::error::{HostError, HostResult};
use crate::state::AppState;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use tauri::{AppHandle, Manager};

const PORTABLE_PREF_KEYS: &[&str] = &[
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
    "pluginPreferences",
    "commandPreferences",
    "clipboardHistory",
    "showHotkeyHint",
    "showResultPath",
    "showHostCommands",
    "showRecent",
    "logLevel",
    "maxResults",
    "animationsEnabled",
    "placeholder",
    "windowPosition",
    "windowTop",
    "alwaysOnTop",
];

const PUSH_BATCH_MAX_ITEMS: usize = 50;
const PUSH_BATCH_MAX_BYTES: usize = 2 * 1024 * 1024;
const CLIPBOARD_SYNC_LIMIT: i64 = 500;

pub struct SyncOutcome {
    pub clipboard_updated: bool,
}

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

#[derive(Default)]
struct LocalAreaState {
    values: BTreeMap<String, Value>,
    /// 本机跳过同步的键（如超过 1 MiB 或未开启剪贴板文件），不能被当成删除。
    skipped: HashSet<String>,
    packages: HashMap<String, LocalPackageRef>,
    blobs: HashMap<String, Vec<LocalBlobRef>>,
    explicit_removals: Vec<String>,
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

    // 1. 拉取云端增量变更（优先处理插件安装包，让同轮同步可直接落地对应的插件设置与数据）
    let mut pulled = client
        .pull(&session.access_token, prefs.last_seq, &prefs.scopes)
        .await?;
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
    let mut baseline_cache: HashMap<Area, HashMap<String, ParsedBaseline>> = HashMap::new();

    // 2. 应用远端变更到本地
    for record in &pulled.records {
        if let std::collections::hash_map::Entry::Vacant(entry) = local_cache.entry(record.area) {
            let state = read_local_area_async(root, record.area, prefs.clipboard_files).await?;
            entry.insert(state);
        }
        if let std::collections::hash_map::Entry::Vacant(entry) = baseline_cache.entry(record.area)
        {
            let map = baseline_as_map(store, &prefs.account_id, record.area)?;
            entry.insert(map);
        }

        let (local_val, local_skipped) = {
            let local_state = &local_cache[&record.area];
            (
                local_state.values.get(&record.key).cloned(),
                local_state.skipped.contains(&record.key),
            )
        };
        let base_val = baseline_cache[&record.area]
            .get(&record.key)
            .and_then(|b| b.value.clone());
        let remote_val = if record.deleted {
            None
        } else {
            record.value.clone()
        };

        if record.area == Area::Installations {
            // 本机处于开发态的插件包不参与安装包同步，既不自动覆盖也不产生冲突提醒，仅同步其插件数据。
            if local_skipped {
                store.remove_issue(&prefs.account_id, Area::Installations, &record.key)?;
                continue;
            }
            apply_remote_installation(
                app,
                root,
                client,
                session,
                store,
                &prefs.account_id,
                &record.key,
                record.seq,
                local_val.as_ref(),
                base_val.as_ref(),
                remote_val.as_ref(),
            )
            .await?;
            continue;
        }

        if record.area == Area::Clipboard
            && !prefs.clipboard_files
            && remote_val
                .as_ref()
                .and_then(|v| v.get("kind"))
                .and_then(Value::as_str)
                == Some("paths")
        {
            // 本机未开启「剪贴板文件」，跳过文件类远端条目。
            continue;
        }

        let local_changed = !local_skipped && local_val != base_val;

        if !local_changed || local_val == remote_val {
            let applied = apply_remote_entry(
                app,
                root,
                client,
                session,
                record.area,
                &record.key,
                local_val.as_ref(),
                remote_val.as_ref(),
            )
            .await;

            match applied {
                Ok(true) => {
                    store.upsert_baseline(
                        &prefs.account_id,
                        record.area,
                        &record.key,
                        record.seq,
                        record.deleted,
                        remote_val.as_ref(),
                    )?;
                    if let Some(base_map) = baseline_cache.get_mut(&record.area) {
                        base_map.insert(
                            record.key.clone(),
                            ParsedBaseline {
                                seq: record.seq,
                                deleted: record.deleted,
                                value: remote_val.clone(),
                            },
                        );
                    }
                    store.remove_issue(&prefs.account_id, record.area, &record.key)?;
                    if record.area == Area::Clipboard {
                        clipboard_updated = true;
                    }
                }
                Ok(false) => {
                    // 例如插件尚未安装，先不覆盖也不报错，留待安装插件后再同步。
                    store.upsert_baseline(
                        &prefs.account_id,
                        record.area,
                        &record.key,
                        record.seq,
                        record.deleted,
                        remote_val.as_ref(),
                    )?;
                    if let Some(base_map) = baseline_cache.get_mut(&record.area) {
                        base_map.insert(
                            record.key.clone(),
                            ParsedBaseline {
                                seq: record.seq,
                                deleted: record.deleted,
                                value: remote_val.clone(),
                            },
                        );
                    }
                }
                Err(error) => {
                    log::warn!(
                        "应用云端变更失败 ({:?} / {}): {}",
                        record.area,
                        record.key,
                        error.message
                    );
                    store.upsert_issue(
                        &prefs.account_id,
                        &StoredIssue {
                            area: record.area,
                            key: record.key.clone(),
                            revision: record.seq,
                            device_stamp: format!("local:{}", prefs.last_seq),
                            kind: "cannot_apply".to_string(),
                            device_summary: summarize_value(local_val.as_ref()),
                            cloud_summary: summarize_value(remote_val.as_ref()),
                            has_package: false,
                            remote_value_json: remote_val.as_ref().map(|v| v.to_string()),
                        },
                    )?;
                }
            }
        } else {
            // 双方都有修改：记录冲突待用户决策
            store.upsert_issue(
                &prefs.account_id,
                &StoredIssue {
                    area: record.area,
                    key: record.key.clone(),
                    revision: record.seq,
                    device_stamp: format!("local:{}", prefs.last_seq),
                    kind: "conflict".to_string(),
                    device_summary: summarize_value(local_val.as_ref()),
                    cloud_summary: summarize_value(remote_val.as_ref()),
                    has_package: false,
                    remote_value_json: remote_val.as_ref().map(|v| v.to_string()),
                },
            )?;
        }
    }

    if pulled.seq > prefs.last_seq {
        prefs.last_seq = pulled.seq;
    }

    // 3. 扫描本地变更（跳过超过 1 MiB 的数据与未启用的项）
    let mut non_clipboard_changes: Vec<SyncChangePayload> = Vec::new();
    let mut clipboard_changes: Vec<SyncChangePayload> = Vec::new();
    let mut packages_to_sync: Vec<LocalPackageRef> = Vec::new();
    let mut clipboard_blobs_by_key: HashMap<String, Vec<LocalBlobRef>> = HashMap::new();
    let mut pushed_clipboard_removals: Vec<String> = Vec::new();

    for &area in &prefs.scopes {
        let local_state = read_local_area_async(root, area, prefs.clipboard_files).await?;
        let baseline_map = baseline_as_map(store, &prefs.account_id, area)?;
        // clipboard_quota 允许在下一次同步时自动重试（如用户取消固定或删除了旧附件后）
        let active_issues: HashSet<String> = store
            .list_issues(&prefs.account_id)?
            .into_iter()
            .filter(|i| i.area == area && i.kind != "clipboard_quota")
            .map(|i| i.key)
            .collect();

        for (key, local_val) in &local_state.values {
            if active_issues.contains(key) {
                continue;
            }
            let base = baseline_map.get(key);
            let base_val = base.and_then(|b| b.value.as_ref());
            if base_val == Some(local_val) {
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
            let payload = SyncChangePayload {
                area,
                key: key.clone(),
                base_seq: base.map(|b| b.seq).unwrap_or(0),
                deleted: false,
                value: Some(local_val.clone()),
            };
            if area == Area::Clipboard {
                clipboard_changes.push(payload);
            } else {
                non_clipboard_changes.push(payload);
            }
        }

        if area == Area::Clipboard {
            // 剪贴板仅同步用户显式删除，不因本机保留天数/数量清理误删云端
            for clip_id in &local_state.explicit_removals {
                if let Some(base) = baseline_map.get(clip_id)
                    && !base.deleted
                {
                    clipboard_changes.push(SyncChangePayload {
                        area,
                        key: clip_id.clone(),
                        base_seq: base.seq,
                        deleted: true,
                        value: None,
                    });
                }
                pushed_clipboard_removals.push(clip_id.clone());
            }
        } else {
            for (key, base) in &baseline_map {
                if base.deleted
                    || local_state.values.contains_key(key)
                    || local_state.skipped.contains(key)
                    || active_issues.contains(key)
                {
                    continue;
                }
                non_clipboard_changes.push(SyncChangePayload {
                    area,
                    key: key.clone(),
                    base_seq: base.seq,
                    deleted: true,
                    value: None,
                });
            }
        }
    }

    // 4. 插件安装包全局去重上传（已存在相同 SHA-256 的安装包不重复保存；满额时自动淘汰最旧未固定剪贴板）
    if !packages_to_sync.is_empty() {
        sync_plugin_packages(client, session, &packages_to_sync).await?;
    }

    // 5. 剪贴板图片/文件（<= 1 MiB）去重上传 + 1 GiB 满额自动淘汰策略
    // 优先保证删除操作、已固定项、最新条目上传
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

    // 6. 分批提交记录变更到 Supabase Postgres
    if !changes.is_empty() {
        let device_name = hostname();
        let platform = std::env::consts::OS.to_string();
        let version = env!("CARGO_PKG_VERSION").to_string();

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

            let change_map: HashMap<(Area, String), &SyncChangePayload> =
                batch.iter().map(|c| ((c.area, c.key.clone()), c)).collect();

            for applied in &pushed.applied {
                if let Some(orig) = change_map.get(&(applied.area, applied.key.clone())) {
                    store.upsert_baseline(
                        &prefs.account_id,
                        applied.area,
                        &applied.key,
                        applied.seq,
                        orig.deleted,
                        orig.value.as_ref(),
                    )?;
                    if applied.area == Area::Clipboard {
                        store.remove_issue(&prefs.account_id, Area::Clipboard, &applied.key)?;
                    }
                }
            }

            for conflict in &pushed.conflicts {
                let local_val = change_map
                    .get(&(conflict.area, conflict.key.clone()))
                    .and_then(|c| c.value.as_ref());
                let remote_val = if conflict.remote_deleted {
                    None
                } else {
                    conflict.remote_value.as_ref()
                };
                let (kind, has_package, device_summary, cloud_summary) =
                    if conflict.area == Area::Installations {
                        let has_pkg = remote_val
                            .and_then(|v| v.get("packageSha256"))
                            .and_then(Value::as_str)
                            .is_some();
                        (
                            "review_plugin".to_string(),
                            has_pkg,
                            installation_summary(local_val),
                            installation_summary(remote_val),
                        )
                    } else {
                        (
                            "conflict".to_string(),
                            false,
                            summarize_value(local_val),
                            summarize_value(remote_val),
                        )
                    };
                store.upsert_issue(
                    &prefs.account_id,
                    &StoredIssue {
                        area: conflict.area,
                        key: conflict.key.clone(),
                        revision: conflict.remote_seq,
                        device_stamp: format!("local:{}", prefs.last_seq),
                        kind,
                        device_summary,
                        cloud_summary,
                        has_package,
                        remote_value_json: remote_val.map(|v| v.to_string()),
                    },
                )?;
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
    let Some(issue) = store.get_issue(&prefs.account_id, decision.area, &key)? else {
        return Ok(SyncOutcome {
            clipboard_updated: false,
        });
    };

    let mut clipboard_updated = false;

    if decision.choice == "cloud" {
        let remote_val: Option<Value> = issue
            .remote_value_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        let local_state = read_local_area_async(root, decision.area, prefs.clipboard_files).await?;
        let local_val = local_state.values.get(&key);

        apply_remote_entry(
            app,
            root,
            client,
            session,
            decision.area,
            &key,
            local_val,
            remote_val.as_ref(),
        )
        .await?;
        store.upsert_baseline(
            &prefs.account_id,
            decision.area,
            &key,
            issue.revision,
            remote_val.is_none(),
            remote_val.as_ref(),
        )?;
        store.remove_issue(&prefs.account_id, decision.area, &key)?;
        if decision.area == Area::Clipboard {
            clipboard_updated = true;
        }
    } else {
        // 保留本机版本：以观测到的远端 revision 作为 base_seq 提交覆盖
        let local_state = read_local_area_async(root, decision.area, prefs.clipboard_files).await?;
        let local_val = local_state.values.get(&key).cloned();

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
            area: decision.area,
            key: key.clone(),
            base_seq: issue.revision,
            deleted: local_val.is_none(),
            value: local_val.clone(),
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
                applied.area,
                &applied.key,
                applied.seq,
                local_val.is_none(),
                local_val.as_ref(),
            )?;
            store.remove_issue(&prefs.account_id, decision.area, &key)?;
        }
        if pushed.seq > prefs.last_seq {
            prefs.last_seq = pushed.seq;
            store.save_prefs(prefs)?;
        }
    }

    Ok(SyncOutcome { clipboard_updated })
}

/// 申请云端可用配额：未满直接放行；满额时由服务端原子淘汰最旧未固定剪贴板，
/// 并在本机调用官方 Storage API 删除对应旧附件。若腾不出足够空间，服务端不删任何数据并返回 false。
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

    // 快速路径：先计算整批所需增量字节数，一次性检查/淘汰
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

    // 整批超出配额：逐条准入（删除优先，其次已固定项、最新条目），放不下的记 clipboard_quota 仅留本机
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
        // 无论是否新上传，都登记当前用户对该去重包的引用，从而获得跨设备下载权限。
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
        if registered.deduplicated {
            log::debug!(
                "插件安装包已去重复用：{}@{} ({} B)",
                pkg.plugin_id,
                pkg.version,
                registered.byte_size
            );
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
        if blob.byte_size == 0 || blob.byte_size > MAX_SYNC_DATA_BYTES {
            continue;
        }
        let file_path = blob.file_path.clone();
        let bytes = tokio::task::spawn_blocking(move || {
            std::fs::read(&file_path).map_err(|e| HostError::io("SYNC_IO", "读取剪贴板附件失败", e))
        })
        .await
        .map_err(|e| HostError::with_detail("SYNC_IO", "读取剪贴板附件失败", e))??;
        if bytes.is_empty() || bytes.len() > MAX_SYNC_DATA_BYTES {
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
    plugin_id: &str,
    seq: i64,
    local_val: Option<&Value>,
    base_val: Option<&Value>,
    remote_val: Option<&Value>,
) -> HostResult<()> {
    match (local_val, remote_val) {
        (None, None) => {
            store.upsert_baseline(account_id, Area::Installations, plugin_id, seq, true, None)?;
            store.remove_issue(account_id, Area::Installations, plugin_id)?;
        }
        (Some(local), Some(remote)) if installation_matches(local, remote) => {
            let mut synced_local = local.clone();
            let local_enabled = local.get("enabled").and_then(Value::as_bool);
            let remote_enabled = remote.get("enabled").and_then(Value::as_bool);
            if local_enabled != remote_enabled
                && let Some(target_enabled) = remote_enabled
            {
                let base_enabled = base_val
                    .and_then(|b| b.get("enabled"))
                    .and_then(Value::as_bool);
                if (base_val.is_none() || local_enabled == base_enabled)
                    && crate::plugins::distribution::set_enabled(
                        app,
                        plugin_id,
                        target_enabled,
                        None,
                    )
                    .await
                    .is_ok()
                    && let Some(obj) = synced_local.as_object_mut()
                {
                    obj.insert("enabled".into(), Value::Bool(target_enabled));
                }
            }
            store.upsert_baseline(
                account_id,
                Area::Installations,
                plugin_id,
                seq,
                false,
                Some(&synced_local),
            )?;
            store.remove_issue(account_id, Area::Installations, plugin_id)?;
        }
        (local, Some(remote)) => {
            let local_unchanged = local.is_none() || local == base_val;
            if local_unchanged {
                match auto_install_remote_plugin(app, root, client, session, plugin_id, remote)
                    .await
                {
                    Ok(installed_val) => {
                        let baseline_val = installed_val.as_ref().unwrap_or(remote);
                        store.upsert_baseline(
                            account_id,
                            Area::Installations,
                            plugin_id,
                            seq,
                            false,
                            Some(baseline_val),
                        )?;
                        store.remove_issue(account_id, Area::Installations, plugin_id)?;
                        return Ok(());
                    }
                    Err(error) => {
                        log::warn!("自动下载安装云端插件 {plugin_id} 失败：{}", error.message);
                    }
                }
            }
            upsert_review_plugin_issue(store, account_id, plugin_id, seq, local, Some(remote))?;
        }
        (local, None) => {
            upsert_review_plugin_issue(store, account_id, plugin_id, seq, local, None)?;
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
) -> HostResult<Option<Value>> {
    let version = remote
        .get("version")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "云端插件版本无效"))?
        .to_string();
    let sha256 = remote
        .get("packageSha256")
        .and_then(Value::as_str)
        .filter(|s| super::is_digest(s))
        .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "云端插件安装包摘要无效"))?
        .to_string();
    let enabled = remote
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let remote_source = remote
        .get("sourceId")
        .and_then(Value::as_str)
        .map(str::to_owned);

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

    let refreshed = read_local_area_async(root, Area::Installations, false).await?;
    Ok(refreshed.values.get(plugin_id).cloned())
}

fn upsert_review_plugin_issue(
    store: &LocalStore,
    account_id: &str,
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

#[allow(clippy::too_many_arguments)]
async fn apply_remote_entry(
    app: &AppHandle,
    root: &Path,
    client: &SupabaseClient,
    session: &AuthSession,
    area: Area,
    key: &str,
    local_val: Option<&Value>,
    remote_val: Option<&Value>,
) -> HostResult<bool> {
    match area {
        Area::Preferences => {
            if !PORTABLE_PREF_KEYS.contains(&key) {
                return Ok(false);
            }
            let Some(next) = remote_val else {
                return Ok(true);
            };
            let state = app.state::<AppState>();
            let current_val = local_val.cloned().unwrap_or(Value::Null);
            crate::settings_service::apply_workspace_field(app, &state, key, &current_val, next)
        }
        Area::Options => {
            let Some(next) = remote_val else {
                return Ok(true);
            };
            crate::plugins::apply_workspace_settings(app, key, next)
        }
        Area::Entries => {
            if let Some(rest) = key.strip_prefix("kv/")
                && let Some((plugin_id, entry_key)) = rest.split_once('/')
            {
                if let Some(val) = remote_val {
                    let raw = serde_json::to_string(val).map_err(|e| {
                        HostError::with_detail("SYNC_ENCODE", "序列化插件数据失败", e)
                    })?;
                    if raw.len() > MAX_SYNC_DATA_BYTES {
                        return Ok(false);
                    }
                }
                write_plugin_kv(app, plugin_id, entry_key, remote_val)?;
                return Ok(true);
            }
            if let Some(rest) = key.strip_prefix("file/")
                && let Some((plugin_id, rel_path)) = rest.split_once('/')
            {
                let root_buf = root.to_path_buf();
                let plugin_id = plugin_id.to_string();
                let rel_path = rel_path.to_string();
                let val_owned = remote_val.cloned();
                tokio::task::spawn_blocking(move || {
                    write_plugin_file(&root_buf, &plugin_id, &rel_path, val_owned.as_ref())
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
    store.plugin_storage(plugin_id, method, entry_key, value.unwrap_or(&Value::Null))?;
    Ok(())
}

fn safe_plugin_file_path(root: &Path, plugin_id: &str, rel_path: &str) -> HostResult<PathBuf> {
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
    let mut path = crate::paths::plugin_data_dir(root).join(plugin_id);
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

fn write_plugin_file(
    root: &Path,
    plugin_id: &str,
    rel_path: &str,
    value: Option<&Value>,
) -> HostResult<()> {
    let path = safe_plugin_file_path(root, plugin_id, rel_path)?;
    let base_dir = crate::paths::plugin_data_dir(root);
    reject_symlinks_under(&base_dir, &path)?;
    match value {
        Some(v) => {
            let text = v
                .as_str()
                .ok_or_else(|| HostError::new("INVALID_ARGUMENT", "插件文件内容必须是字符串"))?;
            if text.len() > MAX_SYNC_DATA_BYTES {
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

    // 如果本机已存在相同 ID 或相同 content_hash，只更新元数据（置顶/时间），避免重复下载与入库。
    {
        let root_buf = root.to_path_buf();
        let clip_id_owned = clip_id.to_string();
        let content_hash_owned = content_hash.clone();
        let updated_existing = tokio::task::spawn_blocking(move || {
            let conn = open_sol_db(&root_buf)?;
            let existing_id: Option<String> = conn
                .query_row(
                    "SELECT id FROM clipboard_item WHERE id = ?1 OR (content_hash <> '' AND content_hash = ?2) LIMIT 1",
                    params![clip_id_owned, content_hash_owned],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|e| HostError::io("SYNC_DB", "查询剪贴板记录失败", e))?;
            if let Some(local_id) = existing_id {
                conn.execute(
                    "UPDATE clipboard_item SET pinned = ?2, last_used_at = COALESCE(?3, last_used_at) WHERE id = ?1",
                    params![local_id, i64::from(pinned), last_used_at],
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
        if bytes.is_empty() || bytes.len() > MAX_SYNC_DATA_BYTES {
            return Err(HostError::new("QUOTA_EXCEEDED", "云端剪贴板图片超过 1 MiB"));
        }
        if crate::util::sha256_hex(&bytes) != sha {
            return Err(HostError::new("CONFLICT", "云端剪贴板图片校验失败"));
        }
        total_blob_bytes = total_blob_bytes.saturating_add(bytes.len());
        if total_blob_bytes > MAX_SYNC_DATA_BYTES {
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
            if bytes.is_empty() || bytes.len() > MAX_SYNC_DATA_BYTES {
                return Err(HostError::new("QUOTA_EXCEEDED", "云端剪贴板文件超过 1 MiB"));
            }
            if crate::util::sha256_hex(&bytes) != sha {
                return Err(HostError::new("CONFLICT", "云端剪贴板文件校验失败"));
            }
            total_blob_bytes = total_blob_bytes.saturating_add(bytes.len());
            if total_blob_bytes > MAX_SYNC_DATA_BYTES {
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
               last_used_at = COALESCE(excluded.last_used_at, clipboard_item.last_used_at)",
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

struct ParsedBaseline {
    seq: i64,
    deleted: bool,
    value: Option<Value>,
}

fn baseline_as_map(
    store: &LocalStore,
    account_id: &str,
    area: Area,
) -> HostResult<HashMap<String, ParsedBaseline>> {
    let entries = store.load_baseline(account_id, area)?;
    let mut map = HashMap::with_capacity(entries.len());
    for entry in entries {
        let value = entry
            .value_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        map.insert(
            entry.key,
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
    root: &Path,
    area: Area,
    include_clipboard_files: bool,
) -> HostResult<LocalAreaState> {
    let root_buf = root.to_path_buf();
    tokio::task::spawn_blocking(move || read_local_area(&root_buf, area, include_clipboard_files))
        .await
        .map_err(|e| HostError::with_detail("SYNC_IO", "读取本机同步状态失败", e))?
}

fn read_local_area(
    root: &Path,
    area: Area,
    include_clipboard_files: bool,
) -> HostResult<LocalAreaState> {
    let mut state = LocalAreaState::default();
    match area {
        Area::Preferences => {
            let path = root.join("settings.json");
            if path.exists() {
                let raw = std::fs::read_to_string(&path)
                    .map_err(|e| HostError::with_detail("SYNC_IO", "读取本机设置文件失败", e))?;
                let doc: Value = serde_json::from_str(&raw)
                    .map_err(|e| HostError::with_detail("SYNC_IO", "解析本机设置文件失败", e))?;
                let values = doc
                    .get("values")
                    .and_then(Value::as_object)
                    .ok_or_else(|| HostError::new("SYNC_IO", "本机设置文件缺少 values 字段"))?;
                for &key in PORTABLE_PREF_KEYS {
                    if let Some(v) = values.get(key) {
                        state.values.insert(key.to_string(), v.clone());
                    }
                }
            }
        }
        Area::Installations => {
            // 开发中的插件包不上传、不推送删除墓碑、拉取时也不被云端安装包覆盖。
            for dev_id in dev_plugin_ids(root)? {
                state.skipped.insert(dev_id);
            }
            let conn = open_sol_db(root)
                .map_err(|e| HostError::with_detail("SYNC_IO", "打开本机数据库失败", e))?;
            let mut stmt = conn
                .prepare(
                    "SELECT p.id, p.version, p.enabled, p.source_id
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
                    ))
                })
                .map_err(|e| HostError::with_detail("SYNC_IO", "读取已安装插件列表失败", e))?;
            for row in rows {
                let (id, version, enabled, source_id) = row
                    .map_err(|e| HostError::with_detail("SYNC_IO", "解析已安装插件记录失败", e))?;
                let plugin_dir = root.join("plugins").join(&id).join(&version);
                if !plugin_dir.is_dir() {
                    state.skipped.insert(id);
                    continue;
                }
                match crate::plugins::distribution::sync_archive(&plugin_dir) {
                    Ok((archive_path, sha256)) => {
                        let byte_size = std::fs::metadata(&archive_path)
                            .map(|m| m.len())
                            .unwrap_or(0);
                        if byte_size == 0 || byte_size > MAX_PLUGIN_PACKAGE_BYTES as u64 {
                            state.skipped.insert(id);
                            continue;
                        }
                        state.values.insert(
                            id.clone(),
                            json!({
                                "version": version,
                                "enabled": enabled,
                                "sourceId": source_id,
                                "packageSha256": sha256,
                                "packageSize": byte_size,
                            }),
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
                        state.skipped.insert(id);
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
                    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                        continue;
                    };
                    if stem.starts_with('.') {
                        continue;
                    }
                    if !installed.contains(stem) {
                        state.skipped.insert(stem.to_string());
                        continue;
                    }
                    match std::fs::read_to_string(&path)
                        .ok()
                        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
                        .and_then(|doc| doc.get("values").cloned())
                    {
                        Some(values) => {
                            state.values.insert(stem.to_string(), values);
                        }
                        None => {
                            log::warn!("插件设置文件损坏，跳过同步：{stem}");
                            state.skipped.insert(stem.to_string());
                        }
                    }
                }
            }
        }
        Area::Entries => {
            // 插件数据（KV 与私有文件）独立于插件安装包同步：即使插件处于开发态、或未勾选插件安装包，数据也正常同步。
            // 1) 插件 KV 数据（plugin_storage），严格跳过 > 1 MiB
            let conn = open_sol_db(root)
                .map_err(|e| HostError::with_detail("SYNC_IO", "打开本机数据库失败", e))?;
            let mut stmt = conn
                .prepare("SELECT plugin_id, key, value_json FROM plugin_storage")
                .map_err(|e| HostError::with_detail("SYNC_IO", "查询插件数据失败", e))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })
                .map_err(|e| HostError::with_detail("SYNC_IO", "读取插件数据列表失败", e))?;
            for row in rows {
                let (plugin_id, entry_key, value_json) =
                    row.map_err(|e| HostError::with_detail("SYNC_IO", "解析插件数据记录失败", e))?;
                let record_key = format!("kv/{plugin_id}/{entry_key}");
                if record_key.len() > 512 || record_key.contains('\0') {
                    continue;
                }
                if value_json.len() > MAX_SYNC_DATA_BYTES {
                    state.skipped.insert(record_key);
                    continue;
                }
                match serde_json::from_str::<Value>(&value_json) {
                    Ok(val) => {
                        let encoded_len = serde_json::to_vec(&val)
                            .map(|b| b.len())
                            .unwrap_or(usize::MAX);
                        if encoded_len > MAX_SYNC_DATA_BYTES {
                            state.skipped.insert(record_key);
                            continue;
                        }
                        state.values.insert(record_key, val);
                    }
                    Err(_) => {
                        state.skipped.insert(record_key);
                    }
                }
            }
            // 2) 插件文件数据（data/files/<plugin_id>/...），严格跳过 > 1 MiB
            let files_root = crate::paths::plugin_data_dir(root);
            if files_root.exists() {
                let plugin_dirs = std::fs::read_dir(&files_root)
                    .map_err(|e| HostError::with_detail("SYNC_IO", "读取插件文件目录失败", e))?;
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
                    collect_plugin_files(&plugin_path, &plugin_id, &mut state);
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
                if payload_json.len() > MAX_SYNC_DATA_BYTES {
                    state.skipped.insert(id);
                    continue;
                }
                if kind == "paths" && !include_clipboard_files {
                    state.skipped.insert(id);
                    continue;
                }
                let Ok(content) = serde_json::from_str::<Content>(&payload_json) else {
                    state.skipped.insert(id);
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
                        state.values.insert(id.clone(), sync_val);
                        if !item_blobs.is_empty() {
                            state.blobs.insert(id, item_blobs);
                        }
                    }
                    None => {
                        state.skipped.insert(id);
                    }
                }
            }
        }
    }
    // 4. 统一清洗 Postgres JSONB 不允许的 \u0000 空字符
    for val in state.values.values_mut() {
        sanitize_json_for_postgres(val);
    }
    Ok(state)
}

/// PostgreSQL JSONB 不允许字符串或对象键中出现 `\u0000`（如 Windows 剪贴板尾部空字符）。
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

fn collect_plugin_files(plugin_dir: &Path, plugin_id: &str, state: &mut LocalAreaState) {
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
            if meta.len() > MAX_SYNC_DATA_BYTES as u64 {
                state.skipped.insert(record_key);
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                state.skipped.insert(record_key);
                continue;
            };
            if text.len() > MAX_SYNC_DATA_BYTES {
                state.skipped.insert(record_key);
                continue;
            }
            let val = Value::String(text);
            let encoded_len = serde_json::to_vec(&val)
                .map(|b| b.len())
                .unwrap_or(usize::MAX);
            if encoded_len > MAX_SYNC_DATA_BYTES {
                state.skipped.insert(record_key);
                continue;
            }
            state.values.insert(record_key, val);
        }
    }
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

    // 处理图片附件（单图片或附带图片），严格不超过 1 MiB
    if let Some(ref img) = content.image {
        let blob = load_clipboard_asset_ref(root, conn, &img.asset_id, "image")?;
        if blob.byte_size > MAX_SYNC_DATA_BYTES {
            return None;
        }
        total_bytes = total_bytes.saturating_add(blob.byte_size);
        if total_bytes > MAX_SYNC_DATA_BYTES {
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

    // 处理剪贴板文件快照（仅同步文件快照且单文件与总大小严格 <= 1 MiB）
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
            if blob.byte_size > MAX_SYNC_DATA_BYTES {
                return None;
            }
            total_bytes = total_bytes.saturating_add(blob.byte_size);
            if total_bytes > MAX_SYNC_DATA_BYTES {
                return None;
            }
            file_blobs_json.push(json!({
                "sha256": blob.sha256,
                "mimeType": blob.mime_type,
                "byteSize": blob.byte_size,
            }));
            sanitized_paths.push(StoredPath {
                // 不向云端上传本机绝对路径，保留文件名用于跨设备恢复物化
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
    if serialized_len > MAX_SYNC_DATA_BYTES {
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
    if byte_size <= 0 || byte_size as usize > MAX_SYNC_DATA_BYTES {
        return None;
    }
    let file_path = root.join("assets").join(&relative_path);
    let actual_size = std::fs::metadata(&file_path).ok()?.len();
    if actual_size == 0 || actual_size as usize > MAX_SYNC_DATA_BYTES {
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
    fn entries_skip_kv_and_files_over_1_mib() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let conn = crate::usage::try_open(&root.join("sol.db")).unwrap();

        let small_json = serde_json::to_string(&json!("hello")).unwrap();
        let huge_text = "x".repeat(MAX_SYNC_DATA_BYTES + 10);
        let huge_json = serde_json::to_string(&json!(huge_text)).unwrap();
        conn.execute(
            "INSERT INTO plugin_storage (plugin_id, key, value_json) VALUES (?1, ?2, ?3)",
            params!["com.sol.demo", "small", small_json],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO plugin_storage (plugin_id, key, value_json) VALUES (?1, ?2, ?3)",
            params!["com.sol.demo", "huge", huge_json],
        )
        .unwrap();
        drop(conn);

        let files_dir = crate::paths::plugin_data_dir(root).join("com.sol.demo");
        std::fs::create_dir_all(&files_dir).unwrap();
        std::fs::write(files_dir.join("note.txt"), "small note").unwrap();
        std::fs::write(
            files_dir.join("big.txt"),
            "y".repeat(MAX_SYNC_DATA_BYTES + 1),
        )
        .unwrap();

        let state = read_local_area(root, Area::Entries, false).unwrap();
        assert!(state.values.contains_key("kv/com.sol.demo/small"));
        assert!(!state.values.contains_key("kv/com.sol.demo/huge"));
        assert!(state.skipped.contains("kv/com.sol.demo/huge"));
        assert!(state.values.contains_key("file/com.sol.demo/note.txt"));
        assert!(!state.values.contains_key("file/com.sol.demo/big.txt"));
        assert!(state.skipped.contains("file/com.sol.demo/big.txt"));
    }

    #[test]
    fn clipboard_skips_text_images_and_files_over_1_mib_and_respects_files_toggle() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let conn = crate::usage::try_open(&root.join("sol.db")).unwrap();
        std::fs::create_dir_all(root.join("assets")).unwrap();

        // 1) 小文本 -> 同步
        let small_text = serde_json::to_string(&Content {
            text: Some("hello world".into()),
            ..Content::default()
        })
        .unwrap();
        conn.execute(
            "INSERT INTO clipboard_item (id, primary_kind, payload_json, preview, content_hash, snapshot_state, created_at, pinned)
             VALUES ('clipboard-small-text', 'text', ?1, 'hello', 'h1', 'ready', 100, 0)",
            params![small_text],
        )
        .unwrap();

        // 2) >1 MiB 文本 -> 不同步
        let huge_text = serde_json::to_string(&Content {
            text: Some("a".repeat(MAX_SYNC_DATA_BYTES + 10)),
            ..Content::default()
        })
        .unwrap();
        conn.execute(
            "INSERT INTO clipboard_item (id, primary_kind, payload_json, preview, content_hash, snapshot_state, created_at, pinned)
             VALUES ('clipboard-huge-text', 'text', ?1, 'huge', 'h2', 'ready', 101, 0)",
            params![huge_text],
        )
        .unwrap();

        // 3) 小文件（<=1 MiB）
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
             VALUES ('clipboard-small-file', 'paths', ?1, 'small.txt', 'h3', 'ready', 102, 0)",
            params![small_file_content],
        )
        .unwrap();

        // 4) 大文件（>1 MiB）
        let big_bytes = vec![7u8; MAX_SYNC_DATA_BYTES + 1];
        let big_sha = crate::util::sha256_hex(&big_bytes);
        std::fs::write(root.join("assets").join("asset-big"), &big_bytes).unwrap();
        conn.execute(
            "INSERT INTO asset (id, relative_path, mime_type, byte_size, content_hash, created_at)
             VALUES ('asset-big', 'asset-big', 'application/octet-stream', ?1, ?2, 103)",
            params![big_bytes.len() as i64, big_sha],
        )
        .unwrap();
        let big_file_content = serde_json::to_string(&Content {
            paths: vec![StoredPath {
                path: "/tmp/big.bin".into(),
                name: "big.bin".into(),
                kind: "file".into(),
                availability: "available".into(),
                snapshot_asset_id: Some("asset-big".into()),
                error: None,
                byte_size: Some(big_bytes.len() as u64),
                modified_at: None,
            }],
            ..Content::default()
        })
        .unwrap();
        conn.execute(
            "INSERT INTO clipboard_item (id, primary_kind, payload_json, preview, content_hash, snapshot_state, created_at, pinned)
             VALUES ('clipboard-big-file', 'paths', ?1, 'big.bin', 'h4', 'ready', 103, 0)",
            params![big_file_content],
        )
        .unwrap();
        drop(conn);

        // 未开启剪贴板文件时，仅同步小文本
        let no_files = read_local_area(root, Area::Clipboard, false).unwrap();
        assert!(no_files.values.contains_key("clipboard-small-text"));
        assert!(!no_files.values.contains_key("clipboard-huge-text"));
        assert!(!no_files.values.contains_key("clipboard-small-file"));
        assert!(no_files.skipped.contains("clipboard-small-file"));

        // 开启剪贴板文件时，同步小文本 + 小文件（且脱敏本机路径），跳过大文本 + 大文件
        let with_files = read_local_area(root, Area::Clipboard, true).unwrap();
        assert!(with_files.values.contains_key("clipboard-small-text"));
        assert!(!with_files.values.contains_key("clipboard-huge-text"));
        assert!(with_files.values.contains_key("clipboard-small-file"));
        assert!(!with_files.values.contains_key("clipboard-big-file"));
        assert!(with_files.skipped.contains("clipboard-big-file"));
        assert_eq!(
            with_files.values["clipboard-small-file"]["content"]["paths"][0]["path"],
            "small.txt"
        );
    }

    #[test]
    fn sanitize_json_strips_nul_bytes_for_postgres_jsonb() {
        let mut val = json!({
            "text": "hello\0world\0",
            "nested": ["a\0b", { "k\0ey": "v\0al" }]
        });
        sanitize_json_for_postgres(&mut val);
        let serialized = serde_json::to_string(&val).unwrap();
        assert!(!serialized.contains("\\u0000"));
        assert_eq!(val["text"], "helloworld");
        assert_eq!(val["nested"][0], "ab");
        assert_eq!(val["nested"][1]["key"], "val");
    }

    #[test]
    fn installation_matches_same_version_across_different_zip_digests() {
        let local = json!({
            "version": "0.1.0",
            "enabled": true,
            "sourceId": "sol-official-market",
            "packageSha256": "fd58f47d128a67e267ca08f41d0c4ebb29470fb3afd222fe839ed2a258d2df47",
        });
        let remote = json!({
            "version": "0.1.0",
            "enabled": true,
            "sourceId": null,
            "packageSha256": "faa3327a4d011b684531454590e554723555131a32e5f9c3feeaa06c52758552",
        });
        let newer = json!({
            "version": "0.2.0",
            "enabled": true,
            "packageSha256": "faa3327a4d011b684531454590e554723555131a32e5f9c3feeaa06c52758552",
        });
        assert!(installation_matches(&local, &remote));
        assert!(!installation_matches(&local, &newer));
    }

    #[test]
    fn stable_device_id_is_deterministic_for_same_root() {
        let dir = tempfile::tempdir().unwrap();
        let a = super::super::store::stable_device_id(dir.path());
        let b = super::super::store::stable_device_id(dir.path());
        assert_eq!(a, b);
        assert_eq!(a.len(), 36);
        let other = tempfile::tempdir().unwrap();
        assert_ne!(a, super::super::store::stable_device_id(other.path()));
    }

    #[test]
    fn dev_plugin_skips_installation_package_but_syncs_data_and_options() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let conn = crate::usage::try_open(&root.join("sol.db")).unwrap();
        conn.execute(
            "INSERT INTO installed_plugin (id, version, enabled, installed_at, source_id, manifest_json)
             VALUES ('com.sol.markdown', '0.1.0', 1, 1, NULL, '{}')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO development_plugin (plugin_id, registration_json)
             VALUES ('com.sol.markdown', '{}')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO plugin_storage (plugin_id, key, value_json)
             VALUES ('com.sol.markdown', 'md:table-widths:a', '[[120,240]]')",
            [],
        )
        .unwrap();
        drop(conn);

        let settings_dir = crate::paths::plugin_settings_dir(root);
        std::fs::create_dir_all(&settings_dir).unwrap();
        std::fs::write(
            settings_dir.join("com.sol.markdown.json"),
            r#"{"revision":1,"values":{"autoSave":true}}"#,
        )
        .unwrap();

        let files_dir = crate::paths::plugin_data_dir(root)
            .join("com.sol.markdown")
            .join("notes");
        std::fs::create_dir_all(&files_dir).unwrap();
        std::fs::write(files_dir.join("hello.md"), "# 笔记").unwrap();

        // 1) 开发中插件包跳过同步（且标记在 skipped 中，避免误删云端或被云端覆盖）
        let installs = read_local_area(root, Area::Installations, false).unwrap();
        assert!(!installs.values.contains_key("com.sol.markdown"));
        assert!(installs.skipped.contains("com.sol.markdown"));

        // 2) 插件设置与插件数据（KV + 笔记文件）正常同步
        let options = read_local_area(root, Area::Options, false).unwrap();
        assert_eq!(options.values["com.sol.markdown"]["autoSave"], json!(true));

        let entries = read_local_area(root, Area::Entries, false).unwrap();
        assert!(
            entries
                .values
                .contains_key("kv/com.sol.markdown/md:table-widths:a")
        );
        assert!(
            entries
                .values
                .contains_key("file/com.sol.markdown/notes/hello.md")
        );
    }
}
