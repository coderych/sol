CREATE TABLE usage_records (
    key TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    target TEXT NOT NULL,
    use_count INTEGER NOT NULL DEFAULT 1,
    last_used_at INTEGER NOT NULL
);
CREATE INDEX usage_recent ON usage_records(last_used_at DESC);

CREATE TABLE installed_plugin (
    id TEXT PRIMARY KEY NOT NULL,
    version TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    installed_at INTEGER NOT NULL,
    source_id TEXT,
    manifest_json TEXT NOT NULL CHECK (json_valid(manifest_json))
);
CREATE TABLE plugin_grant (
    plugin_id TEXT NOT NULL REFERENCES installed_plugin(id) ON DELETE CASCADE,
    permission TEXT NOT NULL,
    scope_json TEXT NOT NULL CHECK (json_valid(scope_json)),
    granted_at INTEGER NOT NULL,
    PRIMARY KEY (plugin_id, permission)
);
CREATE TABLE plugin_storage (
    plugin_id TEXT NOT NULL,
    key TEXT NOT NULL,
    scope TEXT NOT NULL DEFAULT 'global' CHECK (scope IN ('global', 'device', 'local')),
    value_json TEXT NOT NULL CHECK (json_valid(value_json)),
    updated_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (plugin_id, key)
);

CREATE TABLE pinned_records (
    key TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    target TEXT NOT NULL,
    args TEXT NOT NULL,
    position INTEGER NOT NULL
);

CREATE TABLE asset (
    id TEXT PRIMARY KEY NOT NULL,
    owner_plugin_id TEXT,
    relative_path TEXT NOT NULL UNIQUE,
    mime_type TEXT NOT NULL,
    byte_size INTEGER NOT NULL CHECK (byte_size >= 0),
    content_hash TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    width INTEGER,
    height INTEGER
);

CREATE TABLE config_write_journal (
    item_key TEXT PRIMARY KEY NOT NULL,
    config_json TEXT NOT NULL CHECK (json_valid(config_json))
);

CREATE TABLE clipboard_item (
    id TEXT PRIMARY KEY NOT NULL,
    primary_kind TEXT NOT NULL CHECK (primary_kind IN ('text','image','paths')),
    payload_json TEXT NOT NULL CHECK (json_valid(payload_json)),
    preview TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    snapshot_state TEXT NOT NULL CHECK (snapshot_state IN ('ready','saving','partial','failed')),
    snapshot_error TEXT CHECK (snapshot_error IS NULL OR json_valid(snapshot_error)),
    created_at INTEGER NOT NULL,
    last_used_at INTEGER,
    pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0,1))
);
CREATE INDEX clipboard_page ON clipboard_item(pinned DESC,created_at DESC,id DESC);
CREATE INDEX clipboard_recent ON clipboard_item(created_at DESC,id DESC);
CREATE TABLE clipboard_asset (
    item_id TEXT NOT NULL REFERENCES clipboard_item(id) ON DELETE CASCADE,
    asset_id TEXT NOT NULL REFERENCES asset(id) ON DELETE RESTRICT,
    role TEXT NOT NULL CHECK (role IN ('image','file-snapshot')),
    PRIMARY KEY(item_id,asset_id)
);
CREATE INDEX clipboard_asset_asset_idx ON clipboard_asset(asset_id);

CREATE TABLE recording_task (
    id TEXT PRIMARY KEY NOT NULL,
    owner_plugin_id TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('starting','recording','paused','finalizing','completed','failed','cancelled')),
    saved INTEGER NOT NULL DEFAULT 0 CHECK (saved IN (0,1)),
    asset_id TEXT REFERENCES asset(id),
    snapshot_json TEXT NOT NULL CHECK (json_valid(snapshot_json)),
    created_at INTEGER NOT NULL,
    CHECK (json_extract(snapshot_json,'$.taskId') = id),
    CHECK (json_extract(snapshot_json,'$.state') = state),
    CHECK ((state = 'completed') = (asset_id IS NOT NULL)),
    CHECK (json_extract(snapshot_json,'$.resultAssetId') IS asset_id)
);
CREATE UNIQUE INDEX recording_current ON recording_task(owner_plugin_id)
    WHERE saved = 0 AND state IN ('starting','recording','paused','finalizing','completed');

CREATE TABLE workspace_clipboard_removal (
    clip_id TEXT PRIMARY KEY NOT NULL
);

CREATE TABLE development_plugin (
    plugin_id TEXT PRIMARY KEY NOT NULL REFERENCES installed_plugin(id) ON DELETE CASCADE,
    registration_json TEXT NOT NULL CHECK (json_valid(registration_json))
);
