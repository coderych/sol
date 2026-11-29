use super::{
    Area, Edit, Key, Row,
    checkpoint::{Checkpoint, Tracked},
    clipboard, digest, invalid,
    local::{self, Applied},
    remote::{Cloud, Session},
};
use crate::{
    clipboard::history,
    error::{HostError, HostResult},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use tauri::AppHandle;

const PAGE: usize = 24;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Choice {
    Device,
    Cloud,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Decision {
    pub(super) area: Area,
    key: Key,
    revision: i64,
    device_stamp: String,
    choice: Choice,
}

#[derive(Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Conflict,
    ReviewPlugin,
    CannotApply,
    ClipboardQuota,
    AttachmentTooLarge,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    area: Area,
    key: Key,
    kind: Kind,
    revision: i64,
    device_stamp: String,
    device_summary: String,
    cloud_summary: String,
    has_package: bool,
}

#[derive(Default)]
pub struct Notes {
    pub issues: Vec<Issue>,
    pub counts: BTreeMap<Area, usize>,
    pub pending: BTreeSet<Area>,
    deferred_plugins: BTreeSet<String>,
    installations_checked: bool,
}

impl Notes {
    fn retry(&mut self, area: Area, key: &Key) {
        self.pending.insert(area);
        if area == Area::Installations {
            self.deferred_plugins.insert(key[0].clone());
        }
    }

    pub fn retain(&mut self, scopes: &BTreeSet<Area>) {
        self.issues.retain(|issue| scopes.contains(&issue.area));
        self.counts.retain(|area, _| scopes.contains(area));
        self.pending.retain(|area| scopes.contains(area));
    }

    fn add(&mut self, issue: Issue) {
        if issue.area == Area::Installations {
            self.deferred_plugins.insert(issue.key[0].clone());
        }
        *self.counts.entry(issue.area).or_default() += 1;
        if self.issues.len() < 100 {
            self.issues.push(issue);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Idle,
    Settle,
    Push,
    Pull,
    Conflict,
}

fn stamp(value: Option<&Value>) -> String {
    value.map_or_else(
        || "absent".into(),
        |value| digest(value.to_string().as_bytes()),
    )
}

fn choose(
    local: Option<&Value>,
    current_stamp: &str,
    tracked: Option<&Tracked>,
    explicit_delete: bool,
    clipboard: bool,
) -> Action {
    let Some(tracked) = tracked else {
        return if local.is_some() {
            Action::Push
        } else {
            Action::Idle
        };
    };
    // A quota eviction retires only the cloud copy. Do not delete or re-upload the device snapshot.
    if clipboard && tracked.cloud.as_ref().is_some_and(|v| v["evicted"] == true) {
        return Action::Settle;
    }
    if local == tracked.cloud.as_ref() {
        return Action::Settle;
    }
    let Some((revision, device_stamp)) = &tracked.base else {
        return if local.is_none() && !explicit_delete {
            Action::Pull
        } else {
            Action::Conflict
        };
    };
    // Local clipboard retention is not an instruction to delete a copy on every device.
    let changed_here = current_stamp != device_stamp
        && !(clipboard && local.is_none() && !explicit_delete)
        || explicit_delete && tracked.cloud.is_some();
    match (changed_here, *revision != tracked.revision) {
        (false, false) => Action::Idle,
        (true, false) => Action::Push,
        (false, true) => Action::Pull,
        (true, true) => Action::Conflict,
    }
}

struct Exchange<'a> {
    clipboard_files: bool,
    app: &'a AppHandle,
    cloud: &'a Cloud,
    session: &'a Session,
    db: &'a Checkpoint,
}

pub async fn exchange(
    app: &AppHandle,
    cloud: &Cloud,
    session: &Session,
    db: &Checkpoint,
    home: &super::checkpoint::Home,
    decision: Option<&Decision>,
    notes: &mut Notes,
) -> HostResult<()> {
    *notes = Notes::default();
    if decision.is_some_and(|decision| !decision.area.valid_key(&decision.key)) {
        return Err(invalid("conflict decision"));
    }
    let scopes = &home.scopes;
    let engine = Exchange {
        clipboard_files: home.clipboard_files,
        app,
        cloud,
        session,
        db,
    };
    let mut matched = decision.is_none();
    // The ordered selection reconciles packages before their settings/data when both are selected.
    for &area in scopes {
        if matches!(area, Area::Options | Area::Entries)
            && scopes.contains(&Area::Installations)
            && !notes.installations_checked
        {
            continue;
        }
        matched |= engine
            .reconcile(
                area,
                decision.filter(|decision| decision.area == area),
                notes,
            )
            .await?;
    }
    if scopes.contains(&Area::Clipboard) {
        cloud.clean_retired(session).await?;
    }
    if matched { Ok(()) } else { Err(stale()) }
}

fn stale() -> HostError {
    HostError::new(
        "WORKSPACE_STALE",
        "同步冲突已改变，请重新检查两边数据后再选择",
    )
}

fn summary(area: Area, value: Option<&Value>) -> String {
    let Some(value) = value else {
        return String::new();
    };
    match area {
        Area::Preferences => value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned),
        Area::Installations => value["version"].as_str().unwrap_or_default().to_owned(),
        // Defer private content to the ordinary plugin/history views; the status event has no payloads.
        _ => String::new(),
    }
}

impl Exchange<'_> {
    async fn reconcile(
        &self,
        area: Area,
        decision: Option<&Decision>,
        notes: &mut Notes,
    ) -> HostResult<bool> {
        let mut cursor = self.db.cursor(area)?;
        let mut caught_up = false;
        for _ in 0..48 {
            let rows = self.cloud.page(self.session, area, cursor).await?;
            if rows.len() > PAGE {
                return Err(invalid("workspace page length"));
            }
            cursor = self.db.ingest(area, cursor, &rows)?;
            if rows.len() < PAGE {
                caught_up = true;
                break;
            }
        }
        if !caught_up {
            notes.pending.insert(area);
            return Ok(false);
        }
        let remote = self.db.rows(area)?;
        let device = match local::read(self.app, area) {
            Err(error) if error.code == "WORKSPACE_RETRY" => {
                notes.pending.insert(area);
                return Ok(false);
            }
            result => result?,
        };
        let keys: BTreeSet<&Key> = remote
            .keys()
            .chain(device.values.keys())
            .chain(&device.unavailable)
            .collect();
        if area == Area::Installations {
            notes.installations_checked = true;
        }
        let mut matched = false;
        let mut edits = Vec::new();
        let mut budget = 0;
        let mut batches = 0;
        let mut clipboard_changed = false;
        let mut attachment_items = 0;
        let mut keys: Vec<_> = keys.into_iter().collect();
        if area == Area::Clipboard {
            // Send known pin/deletion changes first; backfill new attachments newest first.
            keys.sort_by_key(|key| {
                (
                    device.clip_sources.contains_key(*key) && !remote.contains_key(*key),
                    std::cmp::Reverse(device.values.get(*key).and_then(|v| v["copiedAt"].as_u64())),
                )
            });
        }
        'keys: for key in keys {
            if !area.valid_key(key)
                || device.ignored.contains(key)
                || matches!(area, Area::Entries | Area::Options)
                    && (!device.plugins.contains(&key[0])
                        || notes.deferred_plugins.contains(&key[0]))
            {
                continue;
            }
            let local = device.values.get(key);
            let tracked = remote.get(key);
            let revision = tracked.map_or(0, |record| record.revision);
            let cloud = tracked.and_then(|record| record.cloud.as_ref());
            if area == Area::Clipboard
                && !self.clipboard_files
                && [local, cloud]
                    .into_iter()
                    .flatten()
                    .any(|v| v.get("files").is_some())
            {
                continue;
            }
            let local_stamp = stamp(local);
            let removed = device.removed.contains(key);
            let mut action = choose(
                local,
                &local_stamp,
                tracked,
                removed,
                area == Area::Clipboard,
            );
            let mut explicit = false;
            if action == Action::Conflict
                && let Some(decision) = decision.filter(|decision| &decision.key == key)
            {
                if decision.revision != revision || decision.device_stamp != local_stamp {
                    return Err(stale());
                }
                explicit = true;
                matched = true;
                action = match decision.choice {
                    Choice::Cloud => Action::Pull,
                    Choice::Device => Action::Push,
                };
            }
            let issue = |kind| Issue {
                area,
                key: key.clone(),
                kind,
                revision,
                device_stamp: local_stamp.clone(),
                device_summary: summary(area, local),
                cloud_summary: summary(area, cloud),
                has_package: area == Area::Installations
                    && cloud
                        .and_then(|v| v["sha256"].as_str())
                        .is_some_and(super::is_digest),
            };
            if device.unavailable.contains(key) {
                notes.add(issue(Kind::CannotApply));
                continue;
            }
            match action {
                Action::Idle => (),
                Action::Settle => self.db.settle(area, key, revision, &local_stamp)?,
                Action::Conflict => notes.add(issue(Kind::Conflict)),
                Action::Pull => {
                    let keep_cloud_clip = explicit && area == Area::Clipboard;
                    let staging = if area == Area::Clipboard
                        && let Some(value) = cloud
                        && (local.is_none()
                            || keep_cloud_clip
                                && local.is_some_and(|old| !same_clip_content(old, value)))
                    {
                        let Ok(clip) = clipboard::Clip::decode(value) else {
                            notes.add(issue(Kind::CannotApply));
                            continue;
                        };
                        if !explicit && local::too_old(self.app, &clip) {
                            self.db.settle(area, key, revision, &local_stamp)?;
                            continue;
                        }
                        if clip.blobs().next().is_some() {
                            if attachment_items >= 24 && !explicit {
                                notes.pending.insert(area);
                                continue;
                            }
                            attachment_items += 1;
                            let stage = tempfile::tempdir().map_err(history::io)?;
                            for blob in clip.blobs() {
                                let path =
                                    format!("{}/{}/{}", self.session.user.id, key[0], blob.key);
                                match self.cloud.download(self.session, &path, blob.bytes).await {
                                    Ok(bytes) => {
                                        std::fs::write(stage.path().join(&blob.key), bytes)
                                            .map_err(history::io)?
                                    }
                                    Err(e)
                                        if matches!(
                                            e.code.as_str(),
                                            "WORKSPACE_NETWORK" | "WORKSPACE_SESSION"
                                        ) =>
                                    {
                                        return Err(e);
                                    }
                                    Err(_) => {
                                        notes.add(issue(Kind::CannotApply));
                                        continue 'keys;
                                    }
                                }
                            }
                            Some(stage)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    match local::write(
                        self.app,
                        area,
                        key,
                        (local, keep_cloud_clip),
                        cloud,
                        staging.as_ref().map(|dir| dir.path()),
                    )
                    .await
                    {
                        Ok(Applied::Yes) => {
                            self.db.settle(area, key, revision, &stamp(cloud))?;
                            clipboard_changed |= area == Area::Clipboard;
                        }
                        Ok(Applied::Retry) => notes.retry(area, key),
                        Ok(Applied::ReviewPlugin) => notes.add(issue(Kind::ReviewPlugin)),
                        Err(error)
                            if error.code == "WORKSPACE_RETRY" || error.code == "CONFLICT" =>
                        {
                            notes.retry(area, key);
                        }
                        Err(_) => notes.add(issue(Kind::CannotApply)),
                    }
                }
                Action::Push => {
                    if area == Area::Installations
                        && let Some(body) = local
                        && cloud.and_then(|v| v.get("sha256")) != body.get("sha256")
                    {
                        let path = device
                            .files
                            .get(key)
                            .ok_or_else(|| invalid("missing local archive"))?;
                        match self
                            .cloud
                            .publish_package(self.session, &key[0], revision, body, path)
                            .await
                        {
                            Ok(Some(revision)) => self.db.acknowledge(
                                area,
                                &[(
                                    Row {
                                        key: key.clone(),
                                        revision,
                                        body: Some(body.clone()),
                                    },
                                    local_stamp.clone(),
                                )],
                            )?,
                            Ok(None) => notes.retry(area, key),
                            Err(e)
                                if matches!(
                                    e.code.as_str(),
                                    "WORKSPACE_NETWORK" | "WORKSPACE_SESSION"
                                ) =>
                            {
                                return Err(e);
                            }
                            Err(_) => notes.add(issue(Kind::CannotApply)),
                        }
                        continue;
                    }
                    if area == Area::Clipboard
                        && tracked.is_some()
                        && let Some(value) = local
                        && cloud.is_none_or(|previous| !same_clip_content(previous, value))
                    {
                        if explicit {
                            let new = history::with_store(self.app, |store| {
                                clipboard::fork_item(
                                    &mut store
                                        .connection
                                        .lock()
                                        .unwrap_or_else(|error| error.into_inner()),
                                    &history::asset_root(),
                                    &key[0],
                                    value,
                                )
                            })?;
                            if new.is_some() {
                                clipboard_changed = true;
                                if cloud.is_none() {
                                    self.db.settle(area, key, revision, &stamp(None))?;
                                }
                            }
                            notes.pending.insert(area);
                        } else {
                            notes.add(issue(Kind::Conflict));
                        }
                        continue;
                    }
                    if batches >= 16 && !explicit {
                        notes.retry(area, key);
                        continue;
                    }
                    if area == Area::Clipboard
                        && revision == 0
                        && let Some(body) = local
                        && let Some(sources) = device.clip_sources.get(key)
                    {
                        if attachment_items >= 24 && !explicit {
                            notes.pending.insert(area);
                            continue;
                        }
                        self.flush(area, &mut edits, notes).await?;
                        use super::remote::ClipAdmission::*;
                        match self.cloud.prepare_clip(self.session, &key[0], body).await? {
                            Quota => {
                                notes.add(issue(Kind::ClipboardQuota));
                                continue;
                            }
                            TooLarge => {
                                notes.add(issue(Kind::AttachmentTooLarge));
                                continue;
                            }
                            Stale | Busy => {
                                notes.retry(area, key);
                                continue;
                            }
                            Ready => (),
                        }
                        let clip = clipboard::Clip::decode(body)?;
                        if clip.blobs().count() != sources.len() {
                            return Err(invalid("clipboard snapshot paths"));
                        }
                        for (blob, source) in clip.blobs().zip(sources) {
                            let Ok(bytes) = blob.read_file(source) else {
                                notes.add(issue(Kind::CannotApply));
                                continue 'keys;
                            };
                            let path = format!("{}/{}/{}", self.session.user.id, key[0], blob.key);
                            if let Err(e) = self
                                .cloud
                                .upload(self.session, &path, blob.mime, bytes)
                                .await
                            {
                                if e.code == "WORKSPACE_ATTACHMENT_SIZE" {
                                    notes.add(issue(Kind::AttachmentTooLarge));
                                    continue 'keys;
                                }
                                return Err(e);
                            }
                        }
                        attachment_items += 1;
                        // Recheck admission at commit: another device may have just pinned an item.
                        let edit = Edit {
                            key: key.clone(),
                            expected: revision,
                            body: Some(body.clone()),
                        };
                        match self
                            .cloud
                            .commit(self.session, area, std::slice::from_ref(&edit))
                            .await?
                            .as_slice()
                        {
                            [Some(-1)] => notes.add(issue(Kind::ClipboardQuota)),
                            [Some(r)] if *r > 0 => self.db.acknowledge(
                                area,
                                &[(
                                    Row {
                                        key: key.clone(),
                                        revision: *r,
                                        body: Some(body.clone()),
                                    },
                                    local_stamp,
                                )],
                            )?,
                            [None] => notes.retry(area, key),
                            _ => return Err(invalid("clipboard receipt")),
                        }
                        continue;
                    }
                    let edit_bytes = local.map_or(0, |value| value.to_string().len()) + 512;
                    if !edits.is_empty() && (edits.len() == PAGE || budget + edit_bytes > 1_600_000)
                    {
                        self.flush(area, &mut edits, notes).await?;
                        budget = 0;
                        batches += 1;
                    }
                    budget += edit_bytes;
                    edits.push(Edit {
                        key: key.clone(),
                        expected: revision,
                        body: local.cloned(),
                    });
                }
            }
        }
        self.flush(area, &mut edits, notes).await?;
        if clipboard_changed {
            history::changed(self.app);
            history::maintain(self.app)?;
        }
        Ok(matched)
    }

    async fn flush(&self, area: Area, edits: &mut Vec<Edit>, notes: &mut Notes) -> HostResult<()> {
        if edits.is_empty() {
            return Ok(());
        }
        let revisions = self.cloud.commit(self.session, area, edits).await?;
        if revisions.len() != edits.len() {
            return Err(invalid("workspace receipt"));
        }
        let mut written = Vec::new();
        for (edit, revision) in edits.drain(..).zip(revisions) {
            if let Some(revision) = revision {
                if revision < edit.expected {
                    return Err(invalid("workspace receipt revision"));
                }
                let stamp = stamp(edit.body.as_ref());
                written.push((
                    Row {
                        key: edit.key,
                        revision,
                        body: edit.body,
                    },
                    stamp,
                ));
            } else {
                notes.retry(area, &edit.key);
            }
        }
        self.db.acknowledge(area, &written)
    }
}

fn same_clip_content(left: &Value, right: &Value) -> bool {
    ["copiedAt", "text", "image", "files"]
        .iter()
        .all(|field| left[*field] == right[*field])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn initial_collisions_and_concurrent_changes_are_not_silently_overwritten() {
        let local = json!("local");
        let cloud = json!("cloud");
        let mut tracked = Tracked {
            revision: 7,
            cloud: Some(cloud.clone()),
            base: None,
        };
        assert_eq!(
            choose(
                Some(&local),
                &stamp(Some(&local)),
                Some(&tracked),
                false,
                false
            ),
            Action::Conflict
        );
        assert_eq!(
            choose(None, &stamp(None), Some(&tracked), false, false),
            Action::Pull
        );
        tracked.base = Some((6, stamp(Some(&json!("before")))));
        assert_eq!(
            choose(
                Some(&local),
                &stamp(Some(&local)),
                Some(&tracked),
                false,
                false
            ),
            Action::Conflict
        );
        assert_eq!(
            choose(
                Some(&cloud),
                &stamp(Some(&cloud)),
                Some(&tracked),
                false,
                false
            ),
            Action::Settle
        );
        tracked.base = Some((7, stamp(Some(&cloud))));
        assert_eq!(
            choose(
                Some(&local),
                &stamp(Some(&local)),
                Some(&tracked),
                false,
                false
            ),
            Action::Push
        );
    }

    #[test]
    fn quota_eviction_keeps_the_device_copy_and_never_pushes_it_back() {
        let tracked = Tracked {
            revision: 7,
            cloud: Some(json!({"evicted":true})),
            base: Some((6, "previous".into())),
        };
        assert_eq!(
            choose(
                Some(&json!({"pinned":true})),
                "local",
                Some(&tracked),
                false,
                true
            ),
            Action::Settle
        );
        assert_eq!(
            choose(None, "absent", Some(&tracked), false, true),
            Action::Settle
        );
    }

    #[test]
    fn clipboard_retention_stays_local_but_explicit_removals_are_pushed() {
        let body = json!("clip");
        let tracked = Tracked {
            revision: 3,
            cloud: Some(body.clone()),
            base: Some((3, stamp(Some(&body)))),
        };
        assert_eq!(
            choose(None, &stamp(None), Some(&tracked), false, true),
            Action::Idle
        );
        assert_eq!(
            choose(None, &stamp(None), Some(&tracked), true, true),
            Action::Push
        );
    }
}
