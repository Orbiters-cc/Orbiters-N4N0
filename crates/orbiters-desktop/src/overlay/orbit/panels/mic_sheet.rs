//! The page of microphones, from the sheet of settings and from N4N0's conversation when it hears nothing: every microphone of the
//! computer and how much it hears, and which one is used for what: what N4N0 listens to, your voice in recordings, Windows' default.
//! The same settings and the same Windows default as the desktop's Settings and N4N0 pages (`pages::mic_grid`), so the two can never
//! disagree: only their drawing is its own.
//!
//! Every one is on the page, however many there are (batch 1235: nine were drawn of fourteen, and the one VRChat used was not among
//! them): the tiles get lower, then more to a row.

use super::*;
use orbiters_i18n::{tr, tr_ctx};

/// A microphone as it shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MicTile {
    pub id: String,
    pub name: String,
    /// What the bar shows, 0 to 1.
    pub level: f32,
    /// Its level can be read: another app may hold it for itself.
    pub can_hear: bool,
    /// Its driver has not answered yet.
    pub opening: bool,
    /// Windows' default, and the one VRChat listens to.
    pub default: bool,
    pub vrchat: bool,
}

/// What a press on a microphone chooses it for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MicUse {
    #[default]
    N4n0,
    Recordings,
    Windows,
}

pub const MIC_USES: [MicUse; 3] = [MicUse::N4n0, MicUse::Recordings, MicUse::Windows];

const X: f32 = 24.0;
const WIDE: f32 = 1024.0 - X * 2.0;
const USES_TOP: f32 = 12.0;
const USE_H: f32 = 52.0;
const SAID_TOP: f32 = USES_TOP + USE_H + 8.0;
const SAID_H: f32 = 44.0;
const GRID_TOP: f32 = SAID_TOP + SAID_H + 10.0;
const GRID_BOTTOM: f32 = 566.0;
const GAP: f32 = 8.0;
/// A tile at its best, and as low as its name and its bar go.
const TILE_MOST: f32 = 84.0;
const TILE_LEAST: f32 = 50.0;
/// From this height the words about it have a line of their own.
const TILE_WORDS: f32 = 74.0;

/// How the tiles lie, for `n` of them: to a row, and their height.
fn grid(n: usize) -> (usize, f32) {
    let room = GRID_BOTTOM - GRID_TOP;
    let high = |columns: usize| (room + GAP) / n.max(1).div_ceil(columns) as f32 - GAP;
    let columns = (3..=5).find(|c| high(*c) >= TILE_LEAST).unwrap_or(6);
    (columns, high(columns).min(TILE_MOST))
}

fn tile_rect(i: usize, n: usize) -> Rect {
    let (columns, high) = grid(n);
    let w = (WIDE - GAP * (columns - 1) as f32) / columns as f32;
    r(X + (i % columns) as f32 * (w + GAP), GRID_TOP + (i / columns) as f32 * (high + GAP), w, high)
}

/// Whether the use has a first tile that follows another choice: VRChat's microphone, or Windows' default.
fn follows(on: MicUse) -> bool {
    on != MicUse::Windows
}

pub(super) fn mic_items(facts: &Facts) -> Vec<Item> {
    let mut out = Vec::new();
    let w = (WIDE - 2.0 * GAP) / 3.0;
    for (n, on) in MIC_USES.into_iter().enumerate() {
        let (icon, label) = match on {
            MicUse::N4n0 => (icons::CHAT_TEARDROP_TEXT, tr("N4N0 listens to")),
            MicUse::Recordings => (icons::VIDEO_CAMERA, tr("Your recordings")),
            MicUse::Windows => (icons::MICROPHONE, tr("Windows' default")),
        };
        out.push(Item { action: Action::MicFor(on), rect: r(X + n as f32 * (w + GAP), USES_TOP, w, USE_H), look: Look::Choice { icon, label, on: facts.mic_use == on } });
    }
    if facts.mic_use == MicUse::Recordings {
        for (n, (on, icon, label)) in [(true, icons::MICROPHONE, tr_ctx("your voice", "Recorded")), (false, icons::X, tr_ctx("your voice", "Left out"))].into_iter().enumerate() {
            let rect = r(1024.0 - X - 2.0 * 220.0 - GAP + n as f32 * (220.0 + GAP), SAID_TOP, 220.0, SAID_H);
            out.push(Item { action: Action::Set(Pick::VoiceOn(on)), rect, look: Look::Choice { icon, label, on: facts.voice_on == on } });
        }
    }
    let first = follows(facts.mic_use) as usize;
    let n = facts.mics.len() + first;
    if facts.mics.is_empty() {
        return out;
    }
    if first == 1 {
        out.push(Item { action: Action::MicPick(None), rect: tile_rect(0, n), look: Look::MicTile(None) });
    }
    for i in 0..facts.mics.len() {
        out.push(Item { action: Action::MicPick(Some(i)), rect: tile_rect(i + first, n), look: Look::MicTile(Some(i)) });
    }
    out
}

/// What the choice above is about, and what stands where the tiles will be.
pub(super) fn draw_mics(p: &Painter, facts: &Facts) {
    let (said, room) = match facts.mic_use {
        MicUse::N4n0 => (tr("For N4N0 and your calls. Speak: the bar that moves is the one hearing you."), WIDE),
        MicUse::Recordings => (tr("Your voice in recordings"), WIDE - 2.0 * 220.0 - 3.0 * GAP),
        MicUse::Windows => (tr("What every program uses, unless told otherwise. Speak: the bar that moves is the one hearing you."), WIDE),
    };
    let (words, font) = fitted(p, said, 17.0, weight::MEDIUM, room, 13.0);
    p.text(pos2(X + 2.0, SAID_TOP + SAID_H / 2.0), Align2::LEFT_CENTER, words, font, look::label());
    if facts.mics.is_empty() {
        let font = look::font(17.0, weight::MEDIUM);
        let said = if facts.mics_read { tr("No microphone is plugged in or turned on.") } else { tr("Looking for microphones…") };
        p.text(pos2(X + 2.0, GRID_TOP + 24.0), Align2::LEFT_CENTER, said, font, look::muted());
    }
}

/// Whether tile `which` is what the use has chosen.
fn chosen(facts: &Facts, which: Option<usize>) -> bool {
    let kept = match facts.mic_use {
        MicUse::N4n0 => &facts.n4n0_mic,
        MicUse::Recordings => &facts.voice_mic,
        MicUse::Windows => return which.and_then(|i| facts.mics.get(i)).is_some_and(|m| m.default),
    };
    match which.and_then(|i| facts.mics.get(i)) {
        Some(mic) => *kept == mic.id,
        // One chosen before and not plugged in now: what is used meanwhile is what this tile says.
        None => kept.is_empty() || !facts.mics.iter().any(|m| m.id == *kept),
    }
}

/// A microphone's tile; `None`: the one that follows VRChat's, or Windows' default.
pub(super) fn draw_tile(p: &Painter, rect: Rect, facts: &Facts, which: Option<usize>, hovered: bool, pressed: bool) {
    let mic = match which {
        Some(i) => facts.mics.get(i),
        None => facts.mics.iter().find(|m| if facts.mic_use == MicUse::N4n0 { m.vrchat } else { m.default }),
    };
    if which.is_some() && mic.is_none() {
        return;
    }
    let radius = look::radius(14.0);
    let on = chosen(facts, which);
    let rest = if pressed { look::tile_down() } else if hovered { look::tile_hover() } else { look::tile() };
    p.tile_filled(rect, radius, if on { theme::mix(rest, look::accent(), 0.14) } else { rest });
    if on {
        p.tile_stroke(rect.shrink(1.0), radius, Stroke::new(2.5, look::accent()), egui::StrokeKind::Inside);
    }
    let left = rect.left() + 14.0;
    let mut right = rect.right() - 14.0;
    if on {
        widgets::icon(p, pos2(right - 9.0, rect.top() + 21.0), icons::CHECK_CIRCLE, 20.0, look::accent());
        right -= 26.0;
    }
    let (name, words) = match (which, mic) {
        (None, mic) => {
            let name = if facts.mic_use == MicUse::N4n0 { tr("Same as VRChat") } else { tr("Same as Windows") };
            (name.to_string(), mic.map(|m| m.name.clone()).unwrap_or_default())
        }
        (_, Some(mic)) => {
            let mut words: Vec<&str> = Vec::new();
            if mic.vrchat {
                words.push(tr("VRChat uses this one"));
            }
            if mic.default {
                words.push(tr("Windows' default"));
            }
            (mic.name.clone(), words.join(" · "))
        }
        _ => return,
    };
    let tall = rect.height() >= TILE_WORDS;
    // Lower tiles keep their words beside the name.
    let y = rect.top() + if tall { 21.0 } else { 18.0 };
    let small = look::font(13.0, weight::SEMIBOLD);
    if !tall && !words.is_empty() {
        let wide = p.layout_no_wrap(words.clone(), small.clone(), look::accent()).size().x.min((right - left) * 0.45);
        p.text(pos2(right, y), Align2::RIGHT_CENTER, fit(p, &words, &small, wide + 1.0), small.clone(), look::muted());
        right -= wide + 10.0;
    }
    let (name, font) = fitted(p, &name, 17.0, weight::SEMIBOLD, right - left, 14.0);
    p.text(pos2(left, y), Align2::LEFT_CENTER, name, font, look::label());
    if tall && !words.is_empty() {
        p.text(pos2(left, rect.top() + 42.0), Align2::LEFT_CENTER, fit(p, &words, &small, rect.width() - 28.0), small, look::muted());
    }
    let Some(mic) = mic else { return };
    let track = Rect::from_min_max(pos2(left, rect.bottom() - if tall { 21.0 } else { 17.0 }), pos2(rect.right() - 14.0, rect.bottom() - if tall { 11.0 } else { 9.0 }));
    if mic.can_hear {
        let r = track.height() / 2.0;
        p.tile_filled(track, look::radius(r), Color32::from_white_alpha(28));
        if mic.level > 0.0 {
            let lit = Rect::from_min_size(track.min, vec2((track.width() * mic.level).max(track.height()), track.height()));
            p.tile_filled(lit, look::radius(r), if mic.level > 0.45 { look::accent() } else { theme::alpha(look::accent(), 0.55) });
        }
    } else {
        let font = look::font(12.5, weight::MEDIUM);
        p.text(track.left_center(), Align2::LEFT_CENTER, fit(p, if mic.opening { tr("Opening the microphone") } else { tr("Its level cannot be read now") }, &font, track.width()), font, look::muted());
    }
}

/// What a press on tile `which` keeps for the use: its id, or nothing for the one that follows.
pub fn picked(mics: &[MicTile], which: Option<usize>) -> Option<String> {
    match which {
        None => Some(String::new()),
        Some(i) => mics.get(i).map(|m| m.id.clone()),
    }
}

/// A line that carries what the computer itself plays, or a program's mix: sound on it says nothing of a voice.
pub fn loops_back(name: &str) -> bool {
    let name = name.to_lowercase();
    ["mix", "cable", "loopback", "what u hear", "voicemeeter"].iter().any(|w| name.contains(w)) // i18n: not shown (matched against a device's name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn many(n: usize) -> Facts {
        let mics = (0..n).map(|i| MicTile { id: format!("m{i}"), name: format!("Microphone {i}"), can_hear: true, default: i == 10, vrchat: i == 10, ..Default::default() }).collect();
        Facts { mics, mics_read: true, ..Facts::default() }
    }

    /// Enzo, 2026-12-23: Windows listed 14 microphones, the page drew 9, and the one VRChat used was the 11th. However many there are,
    /// for whatever they are chosen, each has its tile on the page, apart from the others and of a laser's size.
    #[test]
    fn every_microphone_is_on_the_page() {
        for n in [1, 5, 9, 14, 20, 27, 35] {
            for on in MIC_USES {
                let facts = Facts { mic_use: on, ..many(n) };
                let items = mic_items(&facts);
                let tiles: Vec<&Item> = items.iter().filter(|i| matches!(i.action, Action::MicPick(_))).collect();
                for i in 0..n {
                    assert!(tiles.iter().any(|t| t.action == Action::MicPick(Some(i))), "{n} microphones, {on:?}: number {i} is missing");
                }
                assert_eq!(tiles.len(), n + (on != MicUse::Windows) as usize);
                for (a, item) in items.iter().enumerate() {
                    assert!(item.rect.left() >= 0.0 && item.rect.right() <= 1024.0 && item.rect.top() >= 0.0 && item.rect.bottom() <= 576.0, "{:?}", item.rect);
                    assert!(item.rect.height() >= 43.9, "{:?}", item.rect);
                    assert!(items[a + 1..].iter().all(|b| !b.rect.shrink(0.5).intersects(item.rect.shrink(0.5))), "{:?}", item.action);
                }
            }
        }
    }

    /// One chosen is lit, alone; one that is not plugged in any more leaves "Same as VRChat" lit, which is what is used.
    #[test]
    fn one_tile_is_lit() {
        let lit = |facts: &Facts| -> Vec<Option<usize>> { (0..facts.mics.len()).map(Some).chain([None]).filter(|w| chosen(facts, *w)).collect() };
        assert_eq!(lit(&many(14)), [None]);
        assert_eq!(lit(&Facts { n4n0_mic: "m3".into(), ..many(14) }), [Some(3)]);
        assert_eq!(lit(&Facts { n4n0_mic: "gone".into(), ..many(14) }), [None]);
        assert_eq!(lit(&Facts { n4n0_mic: "m3".into(), mic_use: MicUse::Recordings, voice_mic: "m4".into(), ..many(14) }), [Some(4)]);
        assert_eq!(lit(&Facts { mic_use: MicUse::Windows, ..many(14) }), [Some(10)]);
        assert_eq!(picked(&many(2).mics, Some(1)).as_deref(), Some("m1"));
        assert_eq!(picked(&many(2).mics, None).as_deref(), Some(""));
        assert_eq!(picked(&many(2).mics, Some(7)), None, "gone since it was drawn");
    }
}
