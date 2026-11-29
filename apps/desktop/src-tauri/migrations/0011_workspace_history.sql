-- Recover pending configuration documents, not packets for a retired protocol.
ALTER TABLE config_write_journal DROP COLUMN sync_effect_json;
DROP TABLE IF EXISTS sync_pending;
DROP TABLE IF EXISTS sync_asset_upload;
DROP TABLE IF EXISTS sync_conflict;
DROP TABLE IF EXISTS sync_outbox;
DROP TABLE IF EXISTS sync_baseline;
DROP TABLE IF EXISTS sync_state;

CREATE TABLE workspace_clipboard_removal (
    clip_id TEXT PRIMARY KEY NOT NULL
);
