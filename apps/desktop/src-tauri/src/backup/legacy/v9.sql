-- Legacy archive schema only; never applied to the active database.
CREATE TABLE sync_state (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);

CREATE TABLE sync_baseline (
    item_key TEXT PRIMARY KEY NOT NULL,
    domain TEXT NOT NULL,
    change_id TEXT NOT NULL,
    rev INTEGER NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1)),
    payload_json TEXT,
    synced_at INTEGER NOT NULL
);

CREATE TABLE sync_outbox (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_key TEXT NOT NULL,
    domain TEXT NOT NULL,
    change_id TEXT NOT NULL UNIQUE,
    base_change_id TEXT,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1)),
    payload_json TEXT,
    schema_version INTEGER NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'inflight')),
    created_at INTEGER NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT
);
CREATE INDEX idx_sync_outbox_item ON sync_outbox (item_key);
CREATE INDEX idx_sync_outbox_state ON sync_outbox (state, id);

CREATE TABLE sync_conflict (
    item_key TEXT PRIMARY KEY NOT NULL,
    domain TEXT NOT NULL,
    base_json TEXT,
    local_json TEXT,
    server_json TEXT,
    server_change_id TEXT NOT NULL,
    error TEXT,
    detected_at INTEGER NOT NULL
);

CREATE TABLE sync_asset_upload (
    asset_id TEXT PRIMARY KEY NOT NULL,
    mime_type TEXT NOT NULL,
    byte_size INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending', 'uploading', 'uploaded', 'failed')),
    remote_path TEXT,
    last_error TEXT,
    updated_at INTEGER NOT NULL
);

-- 插件尚未安装时到达的配置/KV 先进入待应用队列，安装后再落盘。
CREATE TABLE sync_pending (
    item_key TEXT PRIMARY KEY NOT NULL,
    domain TEXT NOT NULL,
    change_id TEXT NOT NULL,
    rev INTEGER NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1)),
    payload_json TEXT,
    created_at INTEGER NOT NULL
);
