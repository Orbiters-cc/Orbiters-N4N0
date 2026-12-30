//! Which animations are liked, for the beta's usage statistics (`crate::usage`, under its switch): the one somebody picks, and once
//! a day and session the one that is on while the avatar stands on Home. By the animations' own fixed names
//! (`orbiters_character::ANIMATIONS`) and nothing else: no avatar, no model in the hat, no drawing. Nothing at all before the
//! notice that says what is counted was closed.
use crate::state::Snapshot;
use crate::usage;

/// `id` was picked in the gallery.
pub fn picked(snap: &Snapshot, id: &'static str) {
    if snap.settings.usage.told_all() {
        usage::press(&format!("HomeAnimation.Picked.{id}")); // i18n: not shown (a name in the statistics)
    }
}

/// The avatar stands on Home, once a frame, and `playing` is on: chosen by somebody, another each time, or the one it starts with,
/// which nobody touched.
pub fn stands(snap: &Snapshot, playing: &str) {
    if !snap.settings.usage.told_all() {
        return;
    }
    let Some(on) = orbiters_character::ANIMATIONS.iter().find(|a| a.id == playing) else { return };
    let home = &snap.settings.home;
    usage::daily(|| {
        let how = match () {
            _ if home.different_each_time => "EachTime", // i18n: not shown (a name in the statistics)
            // (One chosen before that was kept: it is another than the first.)
            _ if home.animation_chosen || on.id != orbiters_core::settings::HomeSettings::default().animation => "Chosen", // i18n: not shown (a name in the statistics)
            _ => "Untouched", // i18n: not shown (a name in the statistics)
        };
        format!("HomeAnimation.On.{how}.{}", on.id) // i18n: not shown (a name in the statistics)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told() -> Snapshot {
        let mut s = Snapshot::default();
        (s.settings.usage.told, s.settings.usage.told_perf, s.settings.usage.told_account) = (true, true, true);
        s
    }

    fn controls() -> Vec<String> {
        usage::take().into_iter().filter_map(|s| s.control).collect()
    }

    #[test]
    fn a_pick_counts_each_time_and_what_is_on_once_a_day() {
        usage::reset();
        usage::set_enabled(true);
        let mut s = told();
        for _ in 0..3 {
            stands(&s, "headphones-on");
        }
        assert_eq!(controls(), ["HomeAnimation.On.Untouched.headphones-on"]);
        picked(&s, "fresh-bread");
        picked(&s, "red-dot");
        assert_eq!(controls(), ["HomeAnimation.Picked.fresh-bread", "HomeAnimation.Picked.red-dot"]);
        // (Another day, or another session.)
        let mut next = |s: &Snapshot, playing: &str| {
            usage::reset();
            stands(s, playing);
            controls()
        };
        assert_eq!(next(&s, "red-dot"), ["HomeAnimation.On.Chosen.red-dot"], "chosen before that was kept");
        s.settings.home.animation_chosen = true;
        assert_eq!(next(&s, "headphones-on"), ["HomeAnimation.On.Chosen.headphones-on"]);
        s.settings.home.different_each_time = true;
        assert_eq!(next(&s, "red-dot"), ["HomeAnimation.On.EachTime.red-dot"]);
        assert!(next(&s, "somebody's own").is_empty(), "no name but ours");
        usage::set_enabled(false);
        usage::reset();
    }

    #[test]
    fn nothing_counts_before_the_notice_is_answered_or_while_it_is_off() {
        usage::reset();
        usage::set_enabled(true);
        let mut s = told();
        s.settings.usage.told_account = false;
        picked(&s, "red-dot");
        stands(&s, "red-dot");
        assert!(controls().is_empty());
        usage::set_enabled(false);
        picked(&told(), "red-dot");
        stands(&told(), "red-dot");
        assert!(controls().is_empty());
        // On again: that day was not used up.
        usage::set_enabled(true);
        stands(&told(), "red-dot");
        assert_eq!(controls().len(), 1);
        usage::set_enabled(false);
        usage::reset();
    }

    #[test]
    fn every_animation_s_name_passes_the_last_guard() {
        for a in orbiters_character::ANIMATIONS {
            assert!(usage::clean(&format!("HomeAnimation.On.Untouched.{}", a.id)).is_some(), "{}", a.id);
        }
    }
}
