//! Settings › Voice & assistant › Sounds (batch 1201 C round 8, Enzo: "add new sounds to improve the feedbacks for the
//! user"): the notification sounds' master switch, their volume, and each sound's own switch with a Play to hear it. The
//! sounds play on Windows' default output, which follows the headset while SteamVR runs (Settings › Overlay & VR's sound
//! devices): no output to choose here. The overlay's own sounds (Orbiters appearing in SteamVR, a press) are not these and
//! stay as they are.

use super::{section, Cx};
use crate::controller::notify_sounds::{self, Cue};
use orbiters_core::settings::Settings;
use orbiters_i18n::{mark, tr};
use orbiters_ui::icons;
use orbiters_ui::widgets::{self, Button, Size, Variant};

pub const QUIET: &str = mark("Not while Windows' Do not disturb is on or your VRChat status is Do not disturb, and not for the conversation you have open.");

pub const SENT: &str = mark("Request or invite sent");
pub const SENT_ABOUT: &str = mark("When VRChat takes a request or an invite you sent (a boop makes none).");
pub const MESSAGE: &str = mark("Message received");
pub const MESSAGE_ABOUT: &str = mark("For Orbiters' messages, when they come.");
pub const BOOP: &str = mark("Boop received");
pub const BOOP_ABOUT: &str = mark("When a friend boops you.");
pub const OTHER: &str = mark("Other notifications");
pub const OTHER_ABOUT: &str = mark("Invites, invite requests, and the friend alerts you set with “Notify when…”.");
pub const GROUP_PHOTO: &str = mark("Group photo announcement");
pub const GROUP_PHOTO_ABOUT: &str = mark("When a group posts a group photo announcement.");
pub const WANT_TO_PLAY: &str = mark("Want to play with you");
pub const WANT_TO_PLAY_ABOUT: &str = mark("When a friend lets you know they want to play with you.");

/// Each sound: its row's name, what it is for, its switch's and its Play's keys (as the registry names them).
pub fn rows() -> [(Cue, &'static str, &'static str, &'static str, &'static str); 6] {
    [
        (Cue::Sent, SENT, SENT_ABOUT, "sounds-sent", "sounds-play-sent"),
        (Cue::Message, MESSAGE, MESSAGE_ABOUT, "sounds-message", "sounds-play-message"),
        (Cue::Boop, BOOP, BOOP_ABOUT, "sounds-boop", "sounds-play-boop"),
        (Cue::GroupPhoto, GROUP_PHOTO, GROUP_PHOTO_ABOUT, "sounds-group-photo", "sounds-play-group-photo"),
        (Cue::WantToPlay, WANT_TO_PLAY, WANT_TO_PLAY_ABOUT, "sounds-want-to-play", "sounds-play-want-to-play"),
        (Cue::Other, OTHER, OTHER_ABOUT, "sounds-other", "sounds-play-other"),
    ]
}

fn switch(draft: &mut Settings, cue: Cue) -> &mut bool {
    let s = &mut draft.sounds;
    match cue {
        Cue::Sent => &mut s.sent,
        Cue::Message => &mut s.message,
        Cue::Boop => &mut s.boop,
        Cue::Other => &mut s.other,
        Cue::GroupPhoto => &mut s.group_photo,
        Cue::WantToPlay => &mut s.want_to_play,
    }
}

pub fn card(ui: &mut egui::Ui, cx: &Cx, index: usize, draft: &mut Settings) -> bool {
    let mut apply = false;
    section(ui, cx, index, icons::SPEAKER_HIGH, tr("Sounds"), Some(tr("A short sound when something comes in for you")), |ui| {
        if !orbiters_core::here::HERE.sound {
            widgets::field(ui, tr("Notification sounds"), Some(tr("Orbiters - N4N0 plays no sound on Linux yet.")), 0.0, |_| {});
            return;
        }
        widgets::field(ui, tr("Notification sounds"), Some(tr(QUIET)), 48.0, |ui| {
            apply |= widgets::toggle(ui, "sounds-on", &mut draft.sounds.on);
        });
        if !draft.sounds.on {
            return;
        }
        widgets::separator(ui);
        let mut percent = draft.sounds.volume * 100.0;
        widgets::field(ui, tr("Volume"), None, 284.0, |ui| {
            if widgets::slider(ui, "sounds-volume", &mut percent, 0.0..=100.0, 1.0, |v| format!("{v:.0} %")) {
                draft.sounds.volume = (percent / 100.0).clamp(0.0, 1.0);
                apply = true;
            }
        });
        let volume = draft.sounds.volume;
        for (cue, title, about, switch_key, play_key) in rows() {
            widgets::separator(ui);
            let play = Button::new(tr("Play")).icon(icons::PLAY).variant(Variant::Ghost).size(Size::Sm).id_salt(play_key);
            let play_w = play.desired_width(ui);
            widgets::field(ui, tr(title), Some(tr(about)), play_w + 8.0 + 48.0, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    // Heard here, on this computer, at the volume set, whatever the rules for a real one.
                    if play.show(ui).clicked() {
                        notify_sounds::play(cue, volume.max(0.05));
                        cx.ctl.preview_notify_card(cue);
                    }
                    apply |= widgets::toggle(ui, switch_key, switch(draft, cue));
                });
            });
        }
    });
    apply
}
