//! What the Automation page's list and its editor draw alike: a flow's tiles, the glyph of what starts it and of what it does.

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect};
use orbiters_core::launcher::Status;
use orbiters_i18n::tr;
use orbiters_n4n0_core::automations::{self, Condition};
use orbiters_n4n0_core::flows::{Check, Clock, More, Music, Start, Step};
use orbiters_n4n0_core::watches::When;
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;

/// A tile's side, and the line between a flow's two.
pub const TILE: f32 = 36.0;
const LINE: f32 = 14.0;
/// The room a flow's pair of tiles takes.
pub const PAIR_W: f32 = TILE * 2.0 + LINE;

pub fn start_glyph(start: &Start) -> &'static str {
    match start {
        Start::Later(_) => icons::LOCK_SIMPLE,
        Start::Friend { when, contains, .. } => friend_glyph(*when, contains.is_some()),
        Start::InviteRequest { .. } => icons::USER_PLUS,
        Start::At { minute, .. } if !(6 * 60..20 * 60).contains(minute) => icons::MOON,
        Start::At { .. } => icons::CLOCK,
        Start::Every { .. } => icons::TIMER,
        Start::World | Start::Into { .. } => icons::GLOBE_HEMISPHERE_WEST,
        Start::Someone { comes: true, .. } => icons::DOOR_OPEN,
        Start::Someone { comes: false, .. } => icons::USER_MINUS,
        Start::MyStatus { .. } => icons::PERSON,
        Start::Invited { .. } => icons::ENVELOPE_SIMPLE,
        Start::Press => icons::PLAY,
        Start::Parameter { .. } => icons::SLIDERS_HORIZONTAL,
        Start::Asked { .. } => icons::CHAT_TEARDROP_TEXT,
        Start::Midi { .. } => icons::DOTS_NINE,
        Start::Osc { .. } => super::osc_fields::HEARS,
        Start::Frames(_) => icons::GAUGE,
        Start::Ping(_) => icons::CHART_LINE,
        Start::Freeze { .. } => icons::WARNING_CIRCLE,
        Start::Silent { .. } => icons::GLOBE,
        Start::Dropped => icons::SIGN_OUT,
        Start::Pose { .. } => icons::PERSON_ARMS_SPREAD,
        Start::Said { .. } => icons::MICROPHONE,
    }
}

pub fn friend_glyph(when: When, words: bool) -> &'static str {
    match when {
        When::Online => icons::USERS,
        When::Offline => icons::SIGN_OUT,
        When::InWorld | When::Public => icons::GLOBE,
        When::WithMe => icons::DOOR_OPEN,
        When::Any if words => icons::CHAT_CENTERED_TEXT,
        When::JoinMe | When::Active | When::AskMe | When::Busy | When::Any => icons::EYE,
    }
}

pub fn check_glyph(check: &Check) -> &'static str {
    match check {
        Check::Later(_) => icons::LOCK_SIMPLE,
        Check::There(Condition::MyStatus { .. }) => icons::PERSON,
        Check::There(Condition::MoreThan { .. } | Condition::FewerThan { .. }) => icons::USERS,
        Check::There(Condition::Present { .. }) => icons::USER_PLUS,
        Check::There(Condition::Absent { .. }) => icons::USER_MINUS,
        Check::Clock(Clock::Between { .. }) => icons::CLOCK,
        Check::Clock(Clock::Days { .. } | Clock::Date { .. }) => icons::CALENDAR_DOTS,
        Check::Clock(Clock::Playing) => icons::GAME_CONTROLLER,
        Check::More(More::Friend { .. }) => icons::USER,
        Check::More(More::Favourite { .. }) => icons::STAR,
        Check::More(More::Theirs { .. }) => icons::EYE,
        Check::More(More::TheirText { .. } | More::MyText { .. }) => icons::CHAT_CENTERED_TEXT,
        Check::More(More::WithMe { .. }) => icons::USERS_THREE,
        Check::More(More::World { .. }) => icons::GLOBE_HEMISPHERE_WEST,
        Check::More(More::Avatar { .. }) => icons::PERSON_ARMS_SPREAD,
        Check::More(More::Access { .. }) => icons::KEY,
        Check::More(More::Switch { .. }) => icons::POWER,
        Check::More(More::Osc { .. }) => super::osc_fields::HEARS,
        Check::More(More::Frames(_)) => icons::GAUGE,
        Check::More(More::Ping(_)) => icons::CHART_LINE,
        Check::More(More::Silent { .. }) => icons::GLOBE,
        Check::More(More::Pose { .. }) => icons::PERSON_ARMS_SPREAD,
        Check::Or { or } => check_glyph(or),
    }
}

pub fn step_glyph(step: &Step) -> &'static str {
    match step {
        Step::Later(_) => icons::LOCK_SIMPLE,
        // A Mac has no headset: it is told by a notification.
        Step::Tell { .. } if cfg!(target_os = "macos") => icons::BELL,
        Step::Tell { .. } => icons::VIRTUAL_REALITY,
        Step::Sound { .. } | Step::SoundFile { .. } => icons::SPEAKER_HIGH,
        Step::Status { .. } | Step::StatusAsked => icons::PERSON,
        Step::Invite => icons::DOOR_OPEN,
        Step::Wait { .. } => icons::HOURGLASS_MEDIUM,
        Step::State { .. } => icons::BOOKMARK_SIMPLE,
        Step::Avatar { .. } => icons::PERSON_ARMS_SPREAD,
        Step::Picture => icons::CAMERA,
        Step::Music { music: Music::Pause } => icons::PAUSE,
        Step::Music { music: Music::Play } => icons::MUSIC_NOTES,
        Step::Music { music: Music::Next } => icons::SKIP_FORWARD,
        Step::Music { music: Music::Previous } => icons::SKIP_BACK,
        Step::Parameter { .. } => icons::SLIDERS_HORIZONTAL,
        Step::Switch { .. } => icons::POWER,
        Step::Event { .. } => icons::CALENDAR_BLANK,
        Step::Idea { .. } => icons::LIGHTBULB,
        Step::Update { .. } => icons::PAPER_PLANE_TILT,
        Step::Home { .. } => icons::HOUSE,
        Step::StatusText { .. } => icons::CHAT_CENTERED_TEXT,
        Step::Bio { .. } => icons::TEXT_T,
        Step::AskInvite { .. } => icons::HAND_WAVING,
        Step::Answer { .. } => icons::ARROW_U_UP_LEFT,
        Step::Bring { .. } => icons::USER_PLUS,
        Step::Discord { .. } => icons::DISCORD_LOGO,
        Step::Close => icons::X_CIRCLE,
        Step::Until { .. } => icons::HOURGLASS_MEDIUM,
        Step::Loop { .. } => icons::REPEAT,
        Step::If { .. } => icons::GIT_BRANCH,
        Step::Stop => icons::STOP,
        Step::Group { .. } => icons::STACK,
        Step::Osc { .. } => super::osc_fields::SENDS,
    }
}

/// VRChat's names of the four statuses, in its order, with their colours.
pub fn statuses() -> [(Status, &'static str, Color32); 4] {
    automations::STATUSES.map(|s| (s, automations::status_name(s), crate::shared_marks::status_color(s)))
}

/// How a tile is tinted.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    /// What starts a flow, what it does in the editor.
    Accent,
    Plain,
    Failed,
    Off,
    /// The playground's quiet tints: what repeats, what decides, what waits.
    Loop,
    If,
    Wait,
    /// A block of the person's own.
    Mine,
}

/// The playground's tint of a step.
pub fn step_tint(step: &Step) -> Tint {
    match step {
        Step::Loop { .. } | Step::Stop => Tint::Loop,
        Step::If { .. } => Tint::If,
        Step::Group { .. } => Tint::Mine,
        Step::Wait { .. } | Step::Until { .. } => Tint::Wait,
        _ => Tint::Plain,
    }
}

/// A colour of its own in the theme's light: no louder than the words beside it.
const LOOP: Color32 = Color32::from_rgb(0xa9, 0x9c, 0xf5);
const IF: Color32 = Color32::from_rgb(0xe9, 0xb8, 0x72);
const WAIT: Color32 = Color32::from_rgb(0x7f, 0xb6, 0xe8);
const MINE: Color32 = Color32::from_rgb(0x7c, 0xcf, 0xb0);

pub fn tile(p: &Painter, at: Rect, glyph: &str, tint: Tint) {
    let (fill, ink) = match tint {
        Tint::Accent => (theme::alpha(theme::accent(), 0.13), theme::accent()),
        Tint::Plain => (theme::white(0.07), theme::fg()),
        Tint::Failed => (theme::alpha(theme::DANGER, 0.2), theme::DANGER),
        Tint::Off => (theme::white(0.05), theme::fg_3()),
        Tint::Loop => (theme::alpha(LOOP, 0.13), LOOP),
        Tint::If => (theme::alpha(IF, 0.12), IF),
        Tint::Wait => (theme::alpha(WAIT, 0.13), WAIT),
        Tint::Mine => (theme::alpha(MINE, 0.13), MINE),
    };
    p.rect_filled(at, theme::radius(at.height() * 0.31), fill);
    widgets::icon(p, at.center(), glyph, at.height() * 0.47, ink);
}

/// A flow in two tiles joined by a line, from `at` (its middle left): what starts it (drawn by `start` when that is people), and
/// what it does.
pub fn pair(p: &Painter, at: Pos2, start: impl FnOnce(Rect) -> bool, start_glyph: &str, step: &str, tints: [Tint; 2]) {
    let first = Rect::from_min_size(pos2(at.x, at.y - TILE * 0.5), vec2(TILE, TILE));
    let second = first.translate(vec2(TILE + LINE, 0.0));
    p.rect_filled(Rect::from_min_max(pos2(first.right(), at.y - 1.0), pos2(second.left(), at.y + 1.0)), 0.0, theme::white(0.16));
    if !start(first) {
        tile(p, first, start_glyph, tints[0]);
    }
    tile(p, second, step, tints[1]);
}

/// A block that says one thing in two lines, its tile first.
pub fn block(p: &Painter, at: Rect, glyph: &str, title: &str, sub: &str, tint: Tint) {
    let first = Rect::from_center_size(pos2(at.left() + 14.0 + TILE * 0.5, at.center().y), vec2(TILE, TILE));
    tile(p, first, glyph, tint);
    let (x, room) = (first.right() + 14.0, at.right() - first.right() - 24.0);
    let ink = if tint == Tint::Off { theme::fg_3() } else { theme::fg() };
    // Alone, the title stands in the middle.
    let up = if sub.is_empty() { 0.0 } else { 10.0 };
    widgets::text_truncated(p, pos2(x, at.center().y - up), egui::Align2::LEFT_CENTER, &Txt::new(title, 14.0).weight(weight::SEMIBOLD).color(ink), room);
    widgets::text_truncated(p, pos2(x, at.center().y + 11.0), egui::Align2::LEFT_CENTER, &Txt::new(sub, 12.5).color(theme::fg_3()), room);
}

/// "Tell me in VR"; a Mac tells by a notification.
pub fn tell_name() -> &'static str {
    if cfg!(target_os = "macos") { tr("Tell me") } else { tr("Tell me in VR") }
}
