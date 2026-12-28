//! What a block takes of the person's own beside what is offered (batch 1260): a sound from a file, a time to wait, an avatar by
//! its ID.

use super::editor::{chips_row, writes};
use crate::own_sounds;
use crate::pages::{auto_accept, Job};
use egui::{vec2, Ui};
use orbiters_i18n::{tr, tr_ctx};
use orbiters_n4n0_core::automations::Person;
use orbiters_n4n0_core::flows::{self, Sound, Step};
use orbiters_ui::widgets::{self, Button, Chip, SegOption, Variant};
use orbiters_ui::{icons, theme};
use std::collections::HashMap;

/// A file being chosen for the block it is for, and what was wrong with the last one.
#[derive(Default)]
pub(super) struct Choosing {
    of: u64,
    job: Job<Option<Result<Person, String>>>,
    wrong: Option<String>,
}

/// N4N0's sounds, or a file of the person's own.
pub(super) fn sounds(ui: &mut Ui, choosing: &mut Choosing, key: u64, step: &mut Step) {
    if choosing.of == key {
        match choosing.job.take() {
            Some(Some(Ok(sound))) => (*step, choosing.wrong) = (Step::SoundFile { sound }, None),
            Some(Some(Err(why))) => choosing.wrong = Some(why),
            _ => {}
        }
    }
    let own = match &*step { Step::SoundFile { sound } if !sound.id.is_empty() => Some(sound.clone()), _ => None };
    let mut chips: Vec<Chip<'_>> = Sound::ALL.iter().map(|s| Chip::new(s.name()).icon(icons::SPEAKER_HIGH).selected(matches!(step, Step::Sound { sound } if sound == s)).id_salt(("flow-sound", s.name()))).collect();
    if let Some(own) = &own {
        chips.push(Chip::new(&own.name).icon(icons::MUSIC_NOTES).selected(true).id_salt("flow-sound-own"));
    }
    if let Some(sound) = chips_row(ui, chips).and_then(|at| Sound::ALL.get(at)) {
        (*step, choosing.wrong) = (Step::Sound { sound: *sound }, None);
    }
    ui.add_space(10.0);
    let busy = choosing.job.running();
    let label = if own.is_some() { tr("Choose another file…") } else { tr("Choose a file…") };
    if widgets::activated(&Button::new(label).icon(icons::FOLDER_OPEN).variant(Variant::Secondary).enabled(!busy).id_salt("flow-sound-file").show(ui)) {
        (choosing.of, choosing.wrong) = (key, None);
        choosing.job = Job::spawn(ui.ctx(), || {
            let path = rfd::FileDialog::new().set_title(tr("Choose a sound")).add_filter(tr("Sounds"), &own_sounds::KINDS).pick_file()?;
            Some(own_sounds::keep(&path))
        });
    }
    ui.add_space(8.0);
    if let Some(why) = choosing.wrong.as_ref().filter(|_| choosing.of == key) {
        auto_accept::para(ui, why, 12.5, theme::WARN);
    } else if own.as_ref().is_some_and(|o| flows::own_sound_ok(&o.id) && own_sounds::path_of(&o.id).is_none()) {
        auto_accept::para(ui, tr("That sound is not on this computer. Choose it again."), 12.5, theme::WARN);
    } else if own.is_some() {
        auto_accept::para(ui, tr("Kept on this computer. When you share this automation, the sound is not included: whoever adds it chooses their own."), 12.5, theme::fg_3());
    } else {
        auto_accept::para(ui, tr("MP3, WAV, OGG or M4A, up to its first minute."), 12.5, theme::fg_3());
    }
}

const WAITS: [u32; 10] = [5, 10, 30, 60, 120, 300, 600, 900, 1_800, 3_600];

/// How long it waits: one of the usual, or a time of the person's own. Whether one of the usual was pressed.
pub(super) fn wait(ui: &mut Ui, texts: &mut HashMap<(u64, u8), String>, key: u64, seconds: &mut u32) -> bool {
    const NUMBER: u8 = 3;
    const UNIT: u8 = 4;
    let names: Vec<String> = WAITS.iter().map(|s| flows::lasts(*s)).collect();
    let chips = WAITS.iter().zip(&names).map(|(s, n)| Chip::new(n).selected(s == seconds).id_salt(("flow-wait", *s))).collect();
    if let Some(at) = chips_row(ui, chips) {
        *seconds = WAITS[at];
        texts.remove(&(key, NUMBER));
        texts.remove(&(key, UNIT));
        return true;
    }
    ui.add_space(12.0);
    let mut minutes = texts.get(&(key, UNIT)).map_or(*seconds >= 60 && *seconds % 30 == 0, |u| u == "m"); // i18n: not shown (a mark of ours)
    let shown = |seconds: u32, minutes: bool| flows::number(i64::from(seconds) * flows::ONE / if minutes { 60 } else { 1 });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let text = texts.entry((key, NUMBER)).or_insert_with(|| shown(*seconds, minutes));
        let resp = writes(ui, |ui| widgets::text_field(ui, "flow-wait-own", text, "", 84.0, false));
        ui.add_space(8.0);
        let was = minutes;
        widgets::segmented(ui, "flow-wait-unit", &mut minutes, &[SegOption::new(false, tr_ctx("time", "Seconds")), SegOption::new(true, tr_ctx("time", "Minutes"))], false);
        // The number written stays, in the other unit.
        if resp.changed() || was != minutes {
            if let Some(n) = own_time(text, minutes) {
                *seconds = n;
            }
        }
        if resp.lost_focus() || was != minutes {
            *text = shown(*seconds, minutes);
        }
    });
    texts.insert((key, UNIT), if minutes { "m" } else { "s" }.into()); // i18n: not shown (a mark of ours)
    ui.add_space(8.0);
    auto_accept::para(ui, tr("From 1 second to 1 hour"), 12.5, theme::fg_3());
    false
}

/// A time as a person writes one, in seconds, within what a flow waits; none: no number.
fn own_time(text: &str, minutes: bool) -> Option<u32> {
    let n: f64 = text.trim().replace(',', ".").parse().ok()?;
    let seconds = n * if minutes { 60.0 } else { 1.0 };
    (n.is_finite() && n > 0.0).then(|| seconds.round().clamp(1.0, f64::from(flows::WAIT_MOST)) as u32)
}

/// The avatar's ID in what was pasted: the ID alone, or a link to its page.
pub(super) fn avatar_in(words: &str) -> Option<&str> {
    let from = &words[words.find("avtr_")?..];
    let id = &from[..from.find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_').unwrap_or(from.len())];
    // The whole of one: 36 characters after `avtr_`.
    (id.len() == 41 && orbiters_core::vrchat_log::is_vrchat_id(id, "avtr_")).then_some(id)
}

pub(super) fn find_avatar() -> &'static str {
    tr("Find one of your avatars, or paste its ID")
}

/// What is said when nothing of the list goes by what was written.
pub(super) fn no_avatar(search: &str) -> &'static str {
    if search.contains("avtr_") { tr("That is not a whole avatar ID") } else { tr("Neither worn now nor in your favourites") }
}

/// What an avatar goes by while VRChat has not said its name: the start of its ID (the whole is 41 characters, in every sentence).
pub(super) fn by_id(id: &str) -> String {
    format!("{}…", id.get(..13).unwrap_or(id))
}

/// No name of its own yet.
pub(super) fn nameless(p: &Person) -> bool {
    !p.id.is_empty() && (p.name.is_empty() || p.name == p.id || p.name == by_id(&p.id))
}

/// One chosen by its ID goes by its name once that is known.
pub(super) fn named(chosen: &mut [Person], all: &[Person]) {
    for p in chosen.iter_mut().filter(|p| nameless(p)) {
        if let Some(known) = all.iter().find(|a| a.id == p.id) {
            p.name.clone_from(&known.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOX: &str = "avtr_00000000-0000-4000-8000-000000000002";

    #[test]
    fn a_time_of_ones_own_is_read_as_written() {
        assert_eq!((own_time("45", false), own_time("1,5", true), own_time(" 12 ", true)), (Some(45), Some(90), Some(720)));
        assert_eq!((own_time("0.2", false), own_time("90", true)), (Some(1), Some(flows::WAIT_MOST)), "within what a flow waits");
        assert_eq!((own_time("", false), own_time("soon", true), own_time("0", true), own_time("-3", false)), (None, None, None, None));
    }

    #[test]
    fn an_avatar_is_found_by_its_whole_id() {
        for words in [FOX.to_string(), format!("  {FOX}\n"), format!("https://vrchat.com/home/avatar/{FOX}?x=1")] {
            assert_eq!(avatar_in(&words), Some(FOX), "{words}");
        }
        assert_eq!((avatar_in("fox"), avatar_in("avtr_00000000"), avatar_in(&format!("{FOX}0"))), (None, None, None));
        assert_ne!(no_avatar("avtr_0000"), no_avatar("fox"));
        let mut chosen = [Person::new(FOX, FOX), Person::new("avtr_1", "Own name")];
        named(&mut chosen, &[Person::new(FOX, &by_id(FOX))]);
        assert_eq!((chosen[0].name.chars().count(), nameless(&chosen[0])), (14, true), "short until its name is known");
        named(&mut chosen, &[Person::new(FOX, "Fox"), Person::new("avtr_1", "Other")]);
        assert_eq!((chosen[0].name.as_str(), chosen[1].name.as_str()), ("Fox", "Own name"));
    }
}
