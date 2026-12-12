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
-- Placeholders of the first store (nightly.53), never written: gone.
DROP TABLE IF EXISTS encounters;
DROP TABLE IF EXISTS visits;
DROP TABLE IF EXISTS feed;
DROP TABLE IF EXISTS worlds;
-- What Home's import brings from a recorder (history_import.rs), each row with the bits of the recorders that had it.
CREATE TABLE IF NOT EXISTS stays (
    world TEXT NOT NULL, start_at INTEGER NOT NULL, seconds INTEGER NOT NULL, name TEXT NOT NULL DEFAULT '', source_mask INTEGER NOT NULL,
    PRIMARY KEY (start_at, world, seconds)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS met (
    user_idx INTEGER NOT NULL, start_at INTEGER NOT NULL, seconds INTEGER NOT NULL, name TEXT NOT NULL DEFAULT '', source_mask INTEGER NOT NULL,
    PRIMARY KEY (user_idx, start_at, seconds)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS watched (
    at INTEGER NOT NULL, url TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', world TEXT NOT NULL DEFAULT '', source_mask INTEGER NOT NULL,
    PRIMARY KEY (at, url)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS worn (
    avatar TEXT NOT NULL, at INTEGER NOT NULL, seconds INTEGER NOT NULL, name TEXT NOT NULL DEFAULT '', source_mask INTEGER NOT NULL,
    PRIMARY KEY (avatar, at)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS favorites (
    world TEXT NOT NULL, list TEXT NOT NULL, name TEXT NOT NULL DEFAULT '', source_mask INTEGER NOT NULL,
    PRIMARY KEY (world, list)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS places (
    user_idx INTEGER NOT NULL, at INTEGER NOT NULL, together INTEGER NOT NULL, location TEXT NOT NULL, world_name TEXT NOT NULL DEFAULT '',
    source_mask INTEGER NOT NULL,
    PRIMARY KEY (user_idx, at, together, location)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS avatars (
    id TEXT NOT NULL, source INTEGER NOT NULL, kind INTEGER NOT NULL, at INTEGER NOT NULL, data TEXT NOT NULL,
    PRIMARY KEY (id, source, kind)
) WITHOUT ROWID;
CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5 (
    kind UNINDEXED, ref UNINDEXED, at UNINDEXED, title, body,
    tokenize = 'unicode61 remove_diacritics 2', prefix = '2 3'
);
