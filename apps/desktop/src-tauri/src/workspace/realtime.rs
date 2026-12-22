use super::client::SupabaseClient;
use super::store::{AccountPrefs, LocalStore, read_session, write_session};
use super::types::AuthSession;
use crate::state::AppState;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio_tungstenite::tungstenite::Message;

async fn load_session_and_prefs(root: PathBuf) -> Option<(AuthSession, AccountPrefs)> {
    tokio::task::spawn_blocking(move || {
        let session = read_session(&root, false).ok()??;
        let store = LocalStore::open(&root).ok()?;
        let prefs = store.get_or_create_prefs(&session.user.id).ok()?;
        Some((session, prefs))
    })
    .await
    .ok()
    .flatten()
}

async fn refresh_session(
    client: &SupabaseClient,
    root: PathBuf,
    session: AuthSession,
) -> crate::error::HostResult<AuthSession> {
    let fresh = client.ensure_fresh_session(session.clone()).await?;
    if fresh.access_token != session.access_token || fresh.refresh_token != session.refresh_token {
        let updated = fresh.clone();
        tokio::task::spawn_blocking(move || write_session(&root, &updated, false))
            .await
            .map_err(|e| {
                crate::error::HostError::with_detail("SYNC_AUTH", "保存同步会话失败", e)
            })??;
    }
    Ok(fresh)
}

async fn should_pull_remote_seq(root: PathBuf, user_id: String, remote_seq: i64) -> bool {
    tokio::task::spawn_blocking(move || {
        LocalStore::open(&root)
            .ok()
            .and_then(|s| s.get_or_create_prefs(&user_id).ok())
            .is_some_and(|p| p.enabled && p.auto && remote_seq > p.last_seq)
    })
    .await
    .unwrap_or(false)
}

pub fn spawn_realtime_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let (local_notify, disconnect_notify) = {
            let state = app.state::<AppState>();
            (
                state.workspace.local_notify.clone(),
                state.workspace.disconnect_notify.clone(),
            )
        };
        let mut backoff_secs = 2u64;
        loop {
            let Some(client) = SupabaseClient::configured() else {
                return;
            };

            let root = crate::paths::root();

            let Some((session, prefs)) = load_session_and_prefs(root.clone()).await else {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(600)) => {}
                    _ = local_notify.notified() => {}
                    _ = disconnect_notify.notified() => {}
                }
                continue;
            };

            if !prefs.enabled || !prefs.auto || prefs.scopes.is_empty() {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(600)) => {}
                    _ = local_notify.notified() => {}
                    _ = disconnect_notify.notified() => {}
                }
                continue;
            }

            let session = match refresh_session(&client, root.clone(), session).await {
                Ok(fresh) => fresh,
                Err(_) => {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                        _ = disconnect_notify.notified() => {}
                    }
                    backoff_secs = (backoff_secs * 2).min(60);
                    continue;
                }
            };

            // 开启自动同步后先跑一次同步，确保本地积压变更及时上云、云端最新变更及时落地。
            trigger_auto_sync(&app, &client).await;

            let Some(ws_url) = client.realtime_ws_url() else {
                tokio::time::sleep(Duration::from_secs(30)).await;
                continue;
            };

            match tokio::time::timeout(
                Duration::from_secs(15),
                tokio_tungstenite::connect_async(&ws_url),
            )
            .await
            {
                Ok(Ok((ws_stream, _))) => {
                    backoff_secs = 2;
                    let mut should_backoff = false;
                    let (mut write, mut read) = ws_stream.split();
                    let topic = format!("realtime:sol-sync-{}", session.user.id);
                    let mut ref_counter: u64 = 1;
                    let join_ref = ref_counter.to_string();
                    let join_msg = json!({
                        "topic": topic,
                        "event": "phx_join",
                        "payload": {
                            "config": {
                                "broadcast": { "ack": false, "self": false },
                                "presence": { "enabled": false },
                                "postgres_changes": [{
                                    "event": "*",
                                    "schema": "public",
                                    "table": "sync_cursors",
                                    "filter": format!("user_id=eq.{}", session.user.id),
                                }],
                                "private": false,
                            },
                            "access_token": session.access_token,
                        },
                        "ref": join_ref,
                        "join_ref": join_ref,
                    });

                    if write
                        .send(Message::Text(join_msg.to_string().into()))
                        .await
                        .is_err()
                    {
                        continue;
                    }

                    let mut heartbeat = tokio::time::interval(Duration::from_secs(25));
                    heartbeat.tick().await;
                    let mut periodic_sync = tokio::time::interval(Duration::from_secs(30));
                    periodic_sync.tick().await;

                    loop {
                        tokio::select! {
                            _ = disconnect_notify.notified() => {
                                let _ = write.send(Message::Close(None)).await;
                                break;
                            }
                            _ = local_notify.notified() => {
                                // 本机剪贴板/设置/插件发生变更：短暂防抖 400ms 后立即推送到云端
                                tokio::time::sleep(Duration::from_millis(400)).await;
                                let Some((cur_session, cur_prefs)) =
                                    load_session_and_prefs(root.clone()).await
                                else {
                                    break;
                                };
                                if !cur_prefs.enabled
                                    || !cur_prefs.auto
                                    || cur_prefs.scopes.is_empty()
                                    || cur_session.user.id != session.user.id
                                {
                                    break;
                                }
                                trigger_auto_sync(&app, &client).await;
                            }
                            _ = heartbeat.tick() => {
                                ref_counter += 1;
                                let hb = json!({
                                    "topic": "phoenix",
                                    "event": "heartbeat",
                                    "payload": {},
                                    "ref": ref_counter.to_string(),
                                });
                                if write.send(Message::Text(hb.to_string().into())).await.is_err() {
                                    break;
                                }
                            }
                            _ = periodic_sync.tick() => {
                                let Some((cur_session, cur_prefs)) =
                                    load_session_and_prefs(root.clone()).await
                                else {
                                    break;
                                };
                                if !cur_prefs.enabled
                                    || !cur_prefs.auto
                                    || cur_prefs.scopes.is_empty()
                                    || cur_session.user.id != session.user.id
                                {
                                    break;
                                }
                                // 刷新过期前的 token 并同步更新 Realtime 通道 token
                                if let Ok(fresh) =
                                    refresh_session(&client, root.clone(), cur_session.clone()).await
                                    && fresh.access_token != cur_session.access_token
                                {
                                    ref_counter += 1;
                                    let refresh_msg = json!({
                                        "topic": topic,
                                        "event": "access_token",
                                        "payload": { "access_token": fresh.access_token },
                                        "ref": ref_counter.to_string(),
                                        "join_ref": join_ref,
                                    });
                                    if write
                                        .send(Message::Text(refresh_msg.to_string().into()))
                                        .await
                                        .is_err()
                                    {
                                        break;
                                    }
                                }
                                trigger_auto_sync(&app, &client).await;
                            }
                            msg = read.next() => {
                                match msg {
                                    Some(Ok(Message::Text(text))) => {
                                        if let Ok(val) = serde_json::from_str::<Value>(&text) {
                                            let event = val.get("event").and_then(Value::as_str).unwrap_or("");
                                            if event == "postgres_changes" {
                                                let remote_seq = val
                                                    .pointer("/payload/data/record/seq")
                                                    .and_then(Value::as_i64)
                                                    .unwrap_or(i64::MAX);
                                                if should_pull_remote_seq(
                                                    root.clone(),
                                                    session.user.id.clone(),
                                                    remote_seq,
                                                )
                                                .await
                                                {
                                                    trigger_auto_sync(&app, &client).await;
                                                }
                                            } else if event == "phx_close" || event == "phx_error" {
                                                should_backoff = true;
                                                break;
                                            }
                                        }
                                    }
                                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                                        should_backoff = true;
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    if should_backoff {
                        tokio::select! {
                            _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                            _ = disconnect_notify.notified() => {}
                        }
                        backoff_secs = (backoff_secs * 2).min(60);
                    }
                }
                Ok(Err(_)) | Err(_) => {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                        _ = disconnect_notify.notified() => {}
                    }
                    backoff_secs = (backoff_secs * 2).min(60);
                }
            }
        }
    });
}

async fn trigger_auto_sync(app: &AppHandle, client: &SupabaseClient) {
    let state = app.state::<AppState>();
    let root = crate::paths::root();

    // 先占用运行标记再读取会话与偏好，登出会等待本次同步结束，避免登出后残留旧账号同步。
    let Some(running_guard) = state.workspace.try_acquire_running() else {
        return;
    };
    let Some((session, mut prefs)) = load_session_and_prefs(root.clone()).await else {
        return;
    };
    if !prefs.enabled || !prefs.auto || prefs.scopes.is_empty() {
        return;
    }

    let result = async {
        let fresh = refresh_session(client, root.clone(), session).await?;
        let root_for_store = root.clone();
        let store = tokio::task::spawn_blocking(move || LocalStore::open(&root_for_store))
            .await
            .map_err(|e| {
                crate::error::HostError::with_detail("SYNC_DB", "打开同步状态失败", e)
            })??;
        super::sync_engine::run_sync(app, &root, client, &fresh, &mut prefs, &store).await
    }
    .await;

    drop(running_guard);
    match result {
        Ok(outcome) => {
            if let Ok(mut err) = state.workspace.last_error.lock() {
                *err = None;
            }
            if outcome.clipboard_updated {
                crate::clipboard::history::changed(app);
                let _ = app.emit("clipboard:changed", crate::clipboard::latest(app));
            }
        }
        Err(error) => {
            log::warn!(
                "自动同步失败（{}）：{}{}",
                error.code,
                error.message,
                error
                    .detail
                    .as_deref()
                    .map(|d| format!(" | {d}"))
                    .unwrap_or_default()
            );
            if let Ok(mut err) = state.workspace.last_error.lock() {
                *err = Some(error);
            }
        }
    }

    if let Ok(session) = read_session(&root, false)
        && let Ok(status) = super::status_for_session(&root, &state.workspace, session)
    {
        let _ = app.emit("workspace:status", status);
    }
}
