-- Legacy archive schema only; never applied to the active database.
CREATE TABLE sync_conflict_v10 (
    item_key TEXT PRIMARY KEY NOT NULL,
    domain TEXT NOT NULL,
    base_json TEXT,
    local_json TEXT,
    server_json TEXT,
    server_change_id TEXT NOT NULL,
    detected_at INTEGER NOT NULL,
    error TEXT
);
INSERT INTO sync_conflict_v10 (
    item_key, domain, base_json, local_json, server_json,
    server_change_id, detected_at, error
)
SELECT item_key, domain, base_json, local_json, server_json,
       server_change_id, detected_at, NULL
  FROM sync_conflict;
DROP TABLE sync_conflict;
ALTER TABLE sync_conflict_v10 RENAME TO sync_conflict;
