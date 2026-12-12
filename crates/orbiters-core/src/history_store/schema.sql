CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, val TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY,
    vrc_id TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL DEFAULT '',
    note TEXT NOT NULL DEFAULT '',
    bio TEXT NOT NULL DEFAULT '',
    last_online_at INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS sessions (
    user_idx INTEGER NOT NULL, source INTEGER NOT NULL, start_at INTEGER NOT NULL, end_at INTEGER NOT NULL,
    PRIMARY KEY (user_idx, source, start_at)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS observed (
    source INTEGER NOT NULL, kind INTEGER NOT NULL, start_at INTEGER NOT NULL, end_at INTEGER NOT NULL,
    PRIMARY KEY (source, kind, start_at)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS members (
    user_idx INTEGER NOT NULL, source INTEGER NOT NULL, start_at INTEGER NOT NULL, end_at INTEGER NOT NULL,
    PRIMARY KEY (user_idx, source, start_at)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS unknown (
    user_idx INTEGER NOT NULL, source INTEGER NOT NULL, start_at INTEGER NOT NULL, end_at INTEGER NOT NULL,
    PRIMARY KEY (user_idx, source, start_at)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS worlds (
    id INTEGER PRIMARY KEY,
    vrc_id TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL DEFAULT '',
    author TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS feed (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    user_idx INTEGER NOT NULL,
    kind INTEGER NOT NULL,
    world_idx INTEGER,
    text TEXT,
    source_mask INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS feed_user_at ON feed (user_idx, at);
CREATE TABLE IF NOT EXISTS visits (
    id INTEGER PRIMARY KEY,
    entered_at INTEGER NOT NULL,
    left_at INTEGER NOT NULL,
    world_idx INTEGER NOT NULL,
    instance TEXT NOT NULL DEFAULT '',
    source_mask INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX IF NOT EXISTS visits_at ON visits (entered_at);
CREATE TABLE IF NOT EXISTS encounters (
    visit_id INTEGER NOT NULL, user_idx INTEGER NOT NULL, joined_at INTEGER NOT NULL, left_at INTEGER NOT NULL,
    PRIMARY KEY (visit_id, user_idx, joined_at)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS encounters_user ON encounters (user_idx, joined_at);
CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5 (
    kind UNINDEXED, ref UNINDEXED, at UNINDEXED, title, body,
    tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3'
);
