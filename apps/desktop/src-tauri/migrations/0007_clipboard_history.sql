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
CREATE TABLE clipboard_asset (
    item_id TEXT NOT NULL REFERENCES clipboard_item(id) ON DELETE CASCADE,
    asset_id TEXT NOT NULL REFERENCES asset(id) ON DELETE RESTRICT,
    role TEXT NOT NULL CHECK (role IN ('image','file-snapshot')),
    PRIMARY KEY(item_id,asset_id)
);
