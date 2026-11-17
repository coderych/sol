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
