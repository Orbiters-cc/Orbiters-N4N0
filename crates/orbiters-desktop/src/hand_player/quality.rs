//! The size of video a person chooses in the player's own controls (batch 1230, owner 2026-12-20: "a quality picker in the
//! player UI that would only be local"). It is theirs alone: what they see changes, nobody else's, and nothing of it is
//! said to anyone. Kept on this computer for their next videos.

use orbiters_i18n::tr;

/// What a person asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// The player chooses, as it always did: 720 lines for one's own video in every mode, 360 for someone near's.
    #[default]
    Auto,
    /// At most this many lines.
    Lines(u32),
}

impl Quality {
    /// How it is kept (and logged): `auto` or the lines.
    pub fn word(self) -> String {
        match self {
            Quality::Auto => "auto".into(),
            Quality::Lines(lines) => lines.to_string(),
        }
    }

    pub fn from_word(word: &str) -> Self {
        match word.trim().parse::<u32>() {
            Ok(lines) if (64..=4320).contains(&lines) => Quality::Lines(lines),
            _ => Quality::Auto,
        }
    }

    /// Its name in the picker's list: "Auto" or "720p".
    pub fn name(self) -> String {
        match self {
            Quality::Auto => tr("Auto").into(),
            Quality::Lines(lines) => format!("{lines}p"),
        }
    }
}

/// What the picker's button says: the size playing, with "Auto" in front when the player chooses ("Auto · 720p").
pub fn label(quality: Quality, playing: Option<u32>) -> String {
    match (quality, playing) {
        (Quality::Auto, Some(lines)) => orbiters_i18n::tr!("Auto · {lines}p", lines = lines),
        (Quality::Auto, None) => tr("Auto").into(),
        (Quality::Lines(_), Some(lines)) => format!("{lines}p"),
        (q, None) => q.name(),
    }
}

/// The choices the picker lists: Auto, then each size the video offers, tallest first.
pub fn choices(offered: &[u32]) -> Vec<Quality> {
    std::iter::once(Quality::Auto).chain(offered.iter().map(|l| Quality::Lines(*l))).collect()
}

fn file() -> std::path::PathBuf {
    orbiters_core::paths::local_data_root().join("hand-player-quality.txt")
}

/// The person's choice, kept on this computer (Auto when none was made).
pub fn load() -> Quality {
    if cfg!(test) {
        return Quality::Auto;
    }
    std::fs::read_to_string(file()).map_or(Quality::Auto, |w| Quality::from_word(&w))
}

pub fn save(quality: Quality) {
    if cfg!(test) {
        return;
    }
    let path = file();
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::write(path, quality.word());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_kept_as_a_word_and_read_back() {
        for q in [Quality::Auto, Quality::Lines(144), Quality::Lines(720), Quality::Lines(1080)] {
            assert_eq!(Quality::from_word(&q.word()), q);
        }
        assert_eq!(Quality::from_word("nonsense"), Quality::Auto);
        assert_eq!(Quality::from_word("5"), Quality::Auto);
    }

    #[test]
    fn the_button_says_the_size_playing_and_whether_the_player_chose_it() {
        assert_eq!(label(Quality::Lines(480), Some(480)), "480p");
        assert!(label(Quality::Auto, Some(720)).contains("720p"));
        assert_eq!(choices(&[1080, 720, 360]), [Quality::Auto, Quality::Lines(1080), Quality::Lines(720), Quality::Lines(360)]);
    }
}
