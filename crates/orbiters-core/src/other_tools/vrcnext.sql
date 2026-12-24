-- VRCNext 2027.0.1, as a new installation makes them: Services/TimelineService.cs InitSchema and Services/SQLite/SQLite.cs InitSchema and
-- InitYearTracking (shinyflvre/VRCNext f8cc726), the columns added since in their place. The reference other_tools::layout compares with.
CREATE TABLE IF NOT EXISTS events (
    id           TEXT PRIMARY KEY,
    type         TEXT NOT NULL DEFAULT '',
    timestamp    TEXT NOT NULL DEFAULT '',
    world_id     TEXT DEFAULT '',
    world_name   TEXT DEFAULT '',
    world_thumb  TEXT DEFAULT '',
    location     TEXT DEFAULT '',
    photo_path   TEXT DEFAULT '',
    photo_url    TEXT DEFAULT '',
    user_id      TEXT DEFAULT '',
    user_name    TEXT DEFAULT '',
    user_image   TEXT DEFAULT '',
    notif_id     TEXT DEFAULT '',
    notif_type   TEXT DEFAULT '',
    sender_name  TEXT DEFAULT '',
    sender_id    TEXT DEFAULT '',
    sender_image TEXT DEFAULT '',
    message      TEXT DEFAULT '',
    notif_title  TEXT NOT NULL DEFAULT '',
    left_at      TEXT DEFAULT NULL,
    tracked      INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS event_players (
    event_id     TEXT NOT NULL,
    user_id      TEXT NOT NULL,
    display_name TEXT DEFAULT '',
    image        TEXT DEFAULT '',
    joined_at    TEXT DEFAULT '',
    left_at      TEXT DEFAULT '',
    PRIMARY KEY (event_id, user_id)
);
CREATE TABLE IF NOT EXISTS known_users (
    user_id TEXT PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS logged_notifs (
    notif_id TEXT PRIMARY KEY
);
CREATE INDEX IF NOT EXISTS idx_events_ts   ON events(timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_events_type ON events(type);
CREATE INDEX IF NOT EXISTS idx_ep_user     ON event_players(user_id);

CREATE TABLE IF NOT EXISTS friend_events (
    id           TEXT PRIMARY KEY,
    type         TEXT NOT NULL DEFAULT '',
    timestamp    TEXT NOT NULL DEFAULT '',
    friend_id    TEXT DEFAULT '',
    friend_name  TEXT DEFAULT '',
    friend_image TEXT DEFAULT '',
    world_id     TEXT DEFAULT '',
    world_name   TEXT DEFAULT '',
    world_thumb  TEXT DEFAULT '',
    location     TEXT DEFAULT '',
    old_value    TEXT DEFAULT '',
    new_value    TEXT DEFAULT '',
    left_at      TEXT DEFAULT NULL,
    tracked      INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_fe_ts     ON friend_events(timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_fe_type   ON friend_events(type);
CREATE INDEX IF NOT EXISTS idx_fe_friend ON friend_events(friend_id);
CREATE TABLE IF NOT EXISTS user_tracking (
    user_id TEXT PRIMARY KEY,
    total_seconds INTEGER NOT NULL DEFAULT 0,
    last_seen TEXT NOT NULL DEFAULT '',
    last_seen_location TEXT NOT NULL DEFAULT '',
    display_name TEXT NOT NULL DEFAULT '',
    image TEXT NOT NULL DEFAULT '',
    profile_status TEXT NOT NULL DEFAULT '',
    profile_status_desc TEXT NOT NULL DEFAULT '',
    profile_bio TEXT NOT NULL DEFAULT '',
    profile_location TEXT NOT NULL DEFAULT '',
    profile_is_friend INTEGER NOT NULL DEFAULT 0,
    profile_avatar_img TEXT NOT NULL DEFAULT '',
    profile_cached_at TEXT NOT NULL DEFAULT '',
    first_meet_date TEXT NOT NULL DEFAULT '',
    meet_again_count INTEGER NOT NULL DEFAULT 0,
    profile_last_login TEXT NOT NULL DEFAULT '',
    profile_last_activity TEXT NOT NULL DEFAULT '',
    profile_date_joined TEXT NOT NULL DEFAULT '',
    profile_world_name TEXT NOT NULL DEFAULT '',
    profile_world_thumb TEXT NOT NULL DEFAULT '',
    profile_instance_type TEXT NOT NULL DEFAULT '',
    profile_user_count INTEGER NOT NULL DEFAULT 0,
    profile_world_capacity INTEGER NOT NULL DEFAULT 0,
    profile_can_join INTEGER NOT NULL DEFAULT 0,
    profile_can_request_invite INTEGER NOT NULL DEFAULT 0,
    profile_can_invite INTEGER NOT NULL DEFAULT 0,
    profile_current_avatar_id TEXT NOT NULL DEFAULT '',
    profile_avatar_file_id TEXT NOT NULL DEFAULT '',
    profile_pic_override TEXT NOT NULL DEFAULT '',
    profile_banner_url TEXT NOT NULL DEFAULT '',
    profile_tags TEXT NOT NULL DEFAULT '[]',
    profile_note TEXT NOT NULL DEFAULT '',
    profile_friend_key TEXT NOT NULL DEFAULT '',
    profile_traveling_to TEXT NOT NULL DEFAULT '',
    profile_state TEXT NOT NULL DEFAULT '',
    profile_last_platform TEXT NOT NULL DEFAULT '',
    profile_platform TEXT NOT NULL DEFAULT '',
    profile_user_note TEXT NOT NULL DEFAULT '',
    profile_in_same_instance INTEGER NOT NULL DEFAULT 0,
    profile_pronouns TEXT NOT NULL DEFAULT '',
    profile_age_verification TEXT NOT NULL DEFAULT '',
    profile_age_verified INTEGER NOT NULL DEFAULT 0,
    profile_bio_links TEXT NOT NULL DEFAULT '[]',
    profile_is_favorited INTEGER NOT NULL DEFAULT 0,
    profile_fav_friend_id TEXT NOT NULL DEFAULT '',
    profile_badges TEXT NOT NULL DEFAULT '[]',
    profile_represented_group TEXT NOT NULL DEFAULT '',
    groups TEXT NOT NULL DEFAULT '',
    groups_cached_at TEXT NOT NULL DEFAULT '',
    content TEXT NOT NULL DEFAULT '',
    content_cached_at TEXT NOT NULL DEFAULT '',
    mutuals TEXT NOT NULL DEFAULT '',
    mutuals_cached_at TEXT NOT NULL DEFAULT '',
    mutual_groups TEXT NOT NULL DEFAULT '',
    mutual_groups_cached_at TEXT NOT NULL DEFAULT '',
    profile_current_avatar TEXT NOT NULL DEFAULT '',
    friend_alert INTEGER NOT NULL DEFAULT 0,
    last_status TEXT NOT NULL DEFAULT '',
    last_status_at TEXT NOT NULL DEFAULT '',
    profile_icon_frame TEXT NOT NULL DEFAULT '',
    profile_nameplate TEXT NOT NULL DEFAULT '',
    profile_effect TEXT NOT NULL DEFAULT '',
    profile_bg_type TEXT NOT NULL DEFAULT '',
    profile_bg_texture TEXT NOT NULL DEFAULT '',
    profile_bg_grad_top TEXT NOT NULL DEFAULT '',
    profile_bg_grad_bottom TEXT NOT NULL DEFAULT '',
    profile_theme_button TEXT NOT NULL DEFAULT '',
    profile_theme_icon TEXT NOT NULL DEFAULT '',
    profile_theme_subtext TEXT NOT NULL DEFAULT '',
    profile_economy_creator INTEGER NOT NULL DEFAULT 0,
    profile_banner_type TEXT NOT NULL DEFAULT '',
    profile_banner_color TEXT NOT NULL DEFAULT '',
    profile TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS world_tracking (
    world_id TEXT PRIMARY KEY,
    total_seconds INTEGER NOT NULL DEFAULT 0,
    visit_count INTEGER NOT NULL DEFAULT 0,
    last_visited TEXT NOT NULL DEFAULT '',
    world_name TEXT NOT NULL DEFAULT '',
    world_thumb TEXT NOT NULL DEFAULT '',
    world_description TEXT NOT NULL DEFAULT '',
    world_image_url TEXT NOT NULL DEFAULT '',
    world_author_name TEXT NOT NULL DEFAULT '',
    world_author_id TEXT NOT NULL DEFAULT '',
    world_published TEXT NOT NULL DEFAULT '',
    world_updated TEXT NOT NULL DEFAULT '',
    world_capacity INTEGER NOT NULL DEFAULT 0,
    world_recommended_capacity INTEGER NOT NULL DEFAULT 0,
    world_tags TEXT NOT NULL DEFAULT '',
    world_favorites INTEGER NOT NULL DEFAULT 0,
    world_visits INTEGER NOT NULL DEFAULT 0,
    world_pc_size INTEGER NOT NULL DEFAULT 0,
    world_android_size INTEGER NOT NULL DEFAULT 0,
    world_ios_size INTEGER NOT NULL DEFAULT 0,
    world_heat INTEGER NOT NULL DEFAULT 0,
    world_popularity INTEGER NOT NULL DEFAULT 0,
    world_public_occupants INTEGER NOT NULL DEFAULT 0,
    world_private_occupants INTEGER NOT NULL DEFAULT 0,
    world_version INTEGER NOT NULL DEFAULT 0,
    detail_cached_at TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_ut_lastseen ON user_tracking(last_seen DESC);
CREATE INDEX IF NOT EXISTS idx_ut_seconds ON user_tracking(total_seconds DESC);
CREATE INDEX IF NOT EXISTS idx_wt_seconds ON world_tracking(total_seconds DESC);
CREATE TABLE IF NOT EXISTS user_year_tracking (
    user_id       TEXT    NOT NULL,
    year          INTEGER NOT NULL,
    total_seconds INTEGER NOT NULL DEFAULT 0,
    meets         INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, year)
);
