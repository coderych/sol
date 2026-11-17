CREATE TABLE config_write_journal (
    item_key TEXT PRIMARY KEY NOT NULL,
    config_json TEXT NOT NULL CHECK (json_valid(config_json)),
    sync_effect_json TEXT NOT NULL CHECK (json_valid(sync_effect_json))
);
