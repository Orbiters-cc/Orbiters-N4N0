//! One firework: a file of WGSL with a few lines at its head that say what it is (AUTHORING.md).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// What a menu in the headset closes with.
    Closing,
    /// What lies behind the window: endless.
    Background,
    /// A thanks message: fireworks whose sparks become a word, then the lines.
    Thanks,
}

/// How a tile turns into light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Morph {
    Melt,
    Crumble,
    Burn,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub id: String,
    pub by: &'static str,
    pub kind: Kind,
    pub name: String,
    /// What it does, in a line.
    pub says: String,
    /// How long a closing takes, seconds: [`crate::LONGEST`] at most.
    pub secs: f32,
    /// How many seconds of its own clock (`T`) pass in one.
    pub pace: f32,
    /// Of a background: how many rockets there are at a time, and how long each has from one launch to its next.
    pub orbs: u32,
    pub every: f32,
    /// How many times `spark` and `puff` are asked.
    pub sparks: u32,
    pub puffs: u32,
    /// Sparks that fall off each orb on its way, and grains of each tile.
    pub trail: u32,
    pub dust: u32,
    pub morph: Morph,
    /// Of a thanks message: sparks besides those the text is made of.
    pub extra: u32,
    /// From when until when its word can be read, and its lines: seconds.
    pub word: [f32; 2],
    pub lines: [f32; 2],
    /// How far light spills round what is bright.
    pub spill: f32,
    /// Sparks keep their order: for things that hide each other.
    pub solid: bool,
    pub text: String,
}

impl Variant {
    /// Reads one. What is wrong with it is said with its name.
    pub fn read(id: &str, by: &'static str, kind: Kind, text: &str) -> Result<Self, String> {
        let mut v = Self {
            id: id.into(),
            by,
            kind,
            name: String::new(),
            says: String::new(),
            secs: crate::LONGEST,
            pace: 1.0,
            orbs: 8,
            every: 8.0,
            sparks: 0,
            puffs: 0,
            trail: if kind == Kind::Closing { 40 } else { 60 },
            dust: 60,
            morph: Morph::Melt,
            extra: 0,
            word: [0.0; 2],
            lines: [0.0; 2],
            spill: if kind == Kind::Thanks { 0.15 } else { 0.42 },
            solid: false,
            text: text.into(),
        };
        for line in text.lines().map(str::trim).take_while(|l| l.starts_with("//!") || l.is_empty()) {
            let line = line.trim_start_matches("//!").trim();
            let (key, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.trim();
            let two = || {
                let all: Vec<f32> = value.split_whitespace().filter_map(|v| v.parse().ok()).collect();
                <[f32; 2]>::try_from(all).map_err(|_| format!("{id}: `{key}` is two times in seconds, not `{value}`"))
            };
            let number = || value.parse::<f32>().map_err(|_| format!("{id}: `{key}` is a number, not `{value}`"));
            match key {
                "" => {}
                "name" => v.name = value.into(),
                "says" => v.says = value.into(),
                "secs" => v.secs = number()?,
                "pace" => v.pace = number()?,
                "orbs" => v.orbs = number()? as u32,
                "every" => v.every = number()?,
                "sparks" => v.sparks = number()? as u32,
                "puffs" => v.puffs = number()? as u32,
                "trail" => v.trail = number()? as u32,
                "dust" => v.dust = number()? as u32,
                "extra" => v.extra = number()? as u32,
                "word" => v.word = two()?,
                "lines" => v.lines = two()?,
                "spill" => v.spill = number()?,
                "solid" => v.solid = true,
                "morph" => {
                    v.morph = match value {
                        "melt" => Morph::Melt,
                        "crumble" => Morph::Crumble,
                        "burn" => Morph::Burn,
                        _ => return Err(format!("{id}: no morph `{value}`")),
                    }
                }
                _ => return Err(format!("{id}: no `{key}` at a variant's head")),
            }
        }
        if v.name.is_empty() {
            return Err(format!("{id}: it has no name"));
        }
        if kind == Kind::Closing && v.secs > crate::LONGEST {
            return Err(format!("{id}: a closing takes {} seconds at most, not {}", crate::LONGEST, v.secs));
        }
        if kind == Kind::Background {
            // It lies over the background somebody chose, and leaves that as it is.
            if let Some(own) = ["sky", "front"].into_iter().find(|f| has(text, f)) {
                return Err(format!("{id}: a background is fireworks alone, without `{own}` of its own"));
            }
            v.dust = 0;
        }
        if kind == Kind::Thanks {
            if v.secs < crate::MESSAGE[0] || v.secs > crate::MESSAGE[1] {
                return Err(format!("{id}: a message takes {} to {} seconds, not {}", crate::MESSAGE[0], crate::MESSAGE[1], v.secs));
            }
            if v.word[1] <= v.word[0] || v.lines[0] < v.word[1] || v.lines[1] <= v.lines[0] || v.secs < v.lines[1] {
                return Err(format!("{id}: `word: from until` and then `lines: from until` say when they can be read, inside its `secs`"));
            }
            // Every spark has its place in both texts.
            v.sparks = crate::PLACES as u32;
            v.pace = 1.0;
            v.dust = 0;
        }
        v.orbs = v.orbs.clamp(1, crate::MAX_ORBS);
        Ok(v)
    }

    /// It has a function of that name of its own.
    pub(crate) fn has(&self, name: &str) -> bool {
        has(&self.text, name)
    }
}

pub(crate) fn has(text: &str, name: &str) -> bool {
    text.lines().any(|l| l.trim_start().strip_prefix("fn ").and_then(|l| l.trim_start().strip_prefix(name)).is_some_and(|l| l.trim_start().starts_with('(')))
}
