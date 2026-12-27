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
-- What Home's import brings from a recorder (history_import.rs): each recorder's record of a thing is its own row
-- (`source`, history_store::Source), keyed by what it is for that recorder, so a later read of the same recorder corrects
-- its row and never touches another recorder's. The same thing seen by several recorders is put together when read
-- (my_history::merge, the near-duplicate rule). Store version 3; version 2 kept one row with a bit mask of recorders.
CREATE TABLE IF NOT EXISTS stays (
    start_at INTEGER NOT NULL, world TEXT NOT NULL, source INTEGER NOT NULL, seconds INTEGER NOT NULL, name TEXT NOT NULL DEFAULT '',
    instance TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (start_at, world, source)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS met (
    user_idx INTEGER NOT NULL, start_at INTEGER NOT NULL, source INTEGER NOT NULL, seconds INTEGER NOT NULL, name TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (user_idx, start_at, source)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS watched (
    at INTEGER NOT NULL, url TEXT NOT NULL, source INTEGER NOT NULL, title TEXT NOT NULL DEFAULT '', world TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (at, url, source)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS worn (
    avatar TEXT NOT NULL, at INTEGER NOT NULL, source INTEGER NOT NULL, seconds INTEGER NOT NULL, name TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (avatar, at, source)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS favorites (
    world TEXT NOT NULL, list TEXT NOT NULL, source INTEGER NOT NULL, name TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (world, list, source)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS places (
    user_idx INTEGER NOT NULL, at INTEGER NOT NULL, together INTEGER NOT NULL, location TEXT NOT NULL, source INTEGER NOT NULL,
    world_name TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (user_idx, at, together, location, source)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS avatars (
    id TEXT NOT NULL, source INTEGER NOT NULL, kind INTEGER NOT NULL, at INTEGER NOT NULL, data TEXT NOT NULL,
    PRIMARY KEY (id, source, kind)
) WITHOUT ROWID;
-- Store version 5 (b1215/optim-db): a recorder's rows read by time, its avatars newest first and the memberships still
-- open come from an index, not a scan of the whole table. `met` has none on purpose: on a long history it doubled an
-- import's time and grew the file by a third, for a read only the assistant makes.
CREATE INDEX IF NOT EXISTS worn_source_at ON worn (source, at);
CREATE INDEX IF NOT EXISTS avatars_source_kind_at ON avatars (source, kind, at);
CREATE INDEX IF NOT EXISTS members_open ON members (source) WHERE end_at = 9223372036854775807;
-- Worlds in 3D: the worlds whose details the person looked at for 2 s or more, one row per world (store version 6,
-- b1215/misc). Ids in lower case.
CREATE TABLE IF NOT EXISTS seen_worlds (
    world TEXT PRIMARY KEY, first_at INTEGER NOT NULL, last_at INTEGER NOT NULL, looks INTEGER NOT NULL DEFAULT 1
) WITHOUT ROWID;
-- Store version 7 (b1215/auto): the account's automations (orbiters_n4n0_core::automations::Rule as JSON, by its number) and
-- what they did with each request (one row a VRChat notification: a request is answered once).
CREATE TABLE IF NOT EXISTS automations (id INTEGER PRIMARY KEY, rule TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS automation_log (
    request TEXT PRIMARY KEY, at INTEGER NOT NULL, rule INTEGER NOT NULL, entry TEXT NOT NULL
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS automation_log_at ON automation_log (at);
-- Store version 8 (b1235/databases): what VRChat itself told N4N0 of the friends while the account was signed in here (friend_journal):
-- `at` in Unix milliseconds, `kind` is friend_journal::Kind. Never a row read from another tool's database, which `sessions` and `places` may
-- hold as N4N0's own (their list can come from one). `seq` is this computer's order of arrival, also for what device sync brings later: what
-- other_tools has dealt with is one number. Kept 30 days.
CREATE TABLE IF NOT EXISTS friend_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT, user_idx INTEGER NOT NULL, at INTEGER NOT NULL, kind INTEGER NOT NULL,
    seconds INTEGER NOT NULL DEFAULT 0, name TEXT NOT NULL DEFAULT '', a TEXT NOT NULL DEFAULT '', b TEXT NOT NULL DEFAULT '',
    was_a TEXT NOT NULL DEFAULT '', was_b TEXT NOT NULL DEFAULT '', more TEXT NOT NULL DEFAULT '',
    UNIQUE (user_idx, at, kind)
);
-- The visits other_tools has dealt with, for each tool (`what` is the visit's start and world): one the person deletes there does not come back.
CREATE TABLE IF NOT EXISTS other_tools_done (
    tool INTEGER NOT NULL, what TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (tool, what)
) WITHOUT ROWID;
-- Store version 9 (b1237/automation): the account's flows (orbiters_n4n0_core::flows::Flow as JSON, by its number) and what each run did
-- (one row a run; `key` is the invite request it answered, or the run's own). The rules of version 7 stay in their own tables, so a program
-- of before opens this store, runs the rules as it did and leaves the flows where they are.
CREATE TABLE IF NOT EXISTS flows (id INTEGER PRIMARY KEY, flow TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS flow_log (
    key TEXT PRIMARY KEY, at INTEGER NOT NULL, flow INTEGER NOT NULL, entry TEXT NOT NULL
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS flow_log_at ON flow_log (at);
-- Store version 10 (b1241/presence-writes): N4N0's own `sessions` that are still open, one row each, written when somebody comes on and taken
-- away when they go off. They all end where the row (0, 0) says: the one row that a save moves, in place of the end of every session. What
-- `sessions` itself says of an open one is up to history_store::CARRY_EVERY_SECS old. This computer's own: device sync does not send it.
CREATE TABLE IF NOT EXISTS open_now (
    user_idx INTEGER NOT NULL, start_at INTEGER NOT NULL, seen_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_idx, start_at)
) WITHOUT ROWID;
