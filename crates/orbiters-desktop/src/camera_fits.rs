//! What is known of where VRChat's camera panel opens and how wide it is (batch 1129 J): the measured constants, the fits the overlay measures or
//! the person lines up per avatar, and their file. Below both the overlay (`overlay::orbit::camera_reckon`, which lays and follows the panel with
//! them) and the window's Settings (which says for which avatar, and can ask for a lining up or reset it): data only, no geometry.

/// From VRChat's left wrist (its OSC pose) to the panel's middle, in the wrist's frame (metres).
/// Fitted on 10 opens (camera4/m3): 2.4 to 9.8 mm, 23 mm with the head 30 cm back. VRChat's OSC poses are in SteamVR's standing space (its
/// head said (-0.05, 1.75, -0.05) where SteamVR had it), so nothing is registered between them.
pub const FROM_WRIST: [f32; 3] = [0.0424, -0.1735, -0.0884];

/// **The constants of where VRChat's panel is, measured in a real headset, in one place.** In the panel's own frame (metres: to its right, up
/// along it, towards the eyes): where VRChat's panel was against the place [`FROM_WRIST`] lays it, on Enzo's headset pictures (Quest Pro over
/// Virtual Desktop), read off VRChat's own glyphs (its X at the picture's top left, `camera_track::PANEL_X`, and the chevron over its row of buttons,
/// `camera_track::PANEL_CHEVRON`) against our corners around where we had its picture:
/// - 2026-11-20 (`request18/4-camera-align.png`, just opened, not held): VRChat's middle 9.3 units left of ours and 65.5 up (6.5 mm, 46.0 mm);
/// - 2026-11-29 (`batch-1129/img/camera-overlay-misaligned.png`, held tilted 6 degrees): 17.4 units left and 62 up (12.2 mm, 43.5 mm).
///
/// Their mean. Both at the same tilt as ours within 1.6 degrees and the same size within 3.5 %, so nothing else is corrected. The sandbox's
/// emulated controllers open it where [`FROM_WRIST`] says (10 opens within 10 mm): this is for a headset's, until a sighting or the person
/// measures the avatar worn.
pub const HEADSET_NUDGE_M: [f32; 3] = [-0.0094, 0.0448, 0.0];
/// The panel's width in the room, as both eyes measured it in the sandbox (0.2845 to 0.2885 m).
pub const PANEL_WIDTH_M: f32 = 0.288;

/// Where VRChat's panel opens from its left wrist, and how wide it is: the sandbox's ([`Fit::SANDBOX`]) or what the picture measured for the avatar worn.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Fit {
    /// From VRChat's left wrist to the panel's middle, in the wrist's frame (metres).
    pub from_wrist: [f32; 3],
    /// The panel's width in the room (metres).
    pub width_m: f32,
    /// Then moved this far in the panel's own frame (metres: right, up, towards the eyes): [`HEADSET_NUDGE_M`] for a headset's guess, nothing
    /// for a measure (which is all in `from_wrist`).
    #[serde(default)]
    pub nudge_m: [f32; 3],
    /// The person lined the tools up with VRChat's panel by hand: the picture does not overrule it.
    #[serde(default)]
    pub by_person: bool,
    /// The avatar's eye height when the person lined it up (metres, VRChat's `EyeHeightAsMeters`), when VRChat said it (batch 1227 D round 2):
    /// a lining up is kept per avatar and per its size, since a scaled avatar's panel opens elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_height_m: Option<f32>,
    /// Where the copy sat from VRChat's own pose of its panel, in the panel's frame (metres), once VRChat's poses were learnt with this
    /// lining up (batch 1227 D round 2): the next opening's first learnt poses are checked against it ([`Fits::check_offset`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub osc_offset_m: Option<[f32; 3]>,
    /// Then turned this much about its own middle (a rotation vector in its own frame, radians): what N4N0's marks measured of VRChat's panel
    /// where it opened, against facing the head with its long side level (batch 1227). Nothing for a guess or a picture's measure.
    #[serde(default)]
    pub turn_rad: [f32; 3],
}

/// Two sightings agree when they give offsets this near (metres) and widths within this share.
pub const FIT_AGREE_M: f32 = 0.012;
pub const FIT_AGREE_WIDTH: f32 = 0.04;
/// A measure further than this from the sandbox's, or a width outside these, is a misreading, not the panel.
pub const FIT_MOST_OFF_M: f32 = 0.25;
/// A nudge the picture measured further than this (metres) is a misreading too (batch 1207). The sandbox opens VRChat's panel within 10 mm
/// of [`FROM_WRIST`], yet the picture once kept a nudge of 17.6 cm there, which laid the camera cluster over VRChat's panel. Enzo's
/// measures go to 7.5 cm. A lining up by the person is theirs, made on purpose, and is kept however far (Astra's review of 9671e28c).
pub const FIT_MOST_NUDGE_M: f32 = 0.10;
pub const FIT_WIDTHS_M: [f32; 2] = [0.15, 0.5];
/// A turn the marks measured further than this (radians, ~17°) is a misreading: VRChat lays its panel facing the head, long side level.
pub const FIT_MOST_TURN_RAD: f32 = 0.3;

impl Fit {
    pub const SANDBOX: Fit = Fit { from_wrist: FROM_WRIST, width_m: PANEL_WIDTH_M, nudge_m: [0.0; 3], by_person: false, eye_height_m: None, osc_offset_m: None, turn_rad: [0.0; 3] };
    /// A headset's guess before anything is measured for the avatar worn: the sandbox's, moved by what Enzo's pictures showed.
    pub const HEADSET: Fit = Fit { from_wrist: FROM_WRIST, width_m: PANEL_WIDTH_M, nudge_m: HEADSET_NUDGE_M, by_person: false, eye_height_m: None, osc_offset_m: None, turn_rad: [0.0; 3] };

    /// Whether it is one VRChat could have (a file edited by hand, or written by another version, may hold anything).
    pub(crate) fn sound(&self) -> bool {
        let off = sub(self.from_wrist, FROM_WRIST);
        self.from_wrist.iter().chain(&self.nudge_m).chain(&self.turn_rad).all(|v| v.is_finite())
            && dot(self.turn_rad, self.turn_rad).sqrt() <= FIT_MOST_TURN_RAD
            && dot(off, off).sqrt() <= FIT_MOST_OFF_M
            && (self.by_person || self.nudge_plausible())
            && (FIT_WIDTHS_M[0]..=FIT_WIDTHS_M[1]).contains(&self.width_m)
            && self.eye_height_m.is_none_or(|h| h.is_finite() && h > 0.05)
            && self.osc_offset_m.is_none_or(|o| o.iter().all(|v| v.is_finite()))
    }

    /// A nudge measured by the picture is one VRChat's panel could have: within [`FIT_MOST_NUDGE_M`] of where the sandbox opens it and of where a
    /// headset does ([`HEADSET_NUDGE_M`]). The first alone let one of 98 mm *down* through, 14 cm below every headset's opening: the tools opened
    /// spread over the owner's panel (batch 1235, row 31).
    fn nudge_plausible(&self) -> bool {
        let off = sub(self.nudge_m, HEADSET_NUDGE_M);
        dot(self.nudge_m, self.nudge_m).sqrt() <= FIT_MOST_NUDGE_M && dot(off, off).sqrt() <= FIT_MOST_NUDGE_M
    }

    /// Made at the avatar's size `eye` (metres): within [`SAME_SIZE`] of it, or either not said.
    pub fn at_size(&self, eye: Option<f32>) -> bool {
        match (self.eye_height_m, eye) {
            (Some(was), Some(now)) => (now / was - 1.0).abs() <= SAME_SIZE,
            _ => true,
        }
    }
}

/// Two eye heights within this share are the same size of the avatar: VRChat's own rounding, and none a person sets apart.
pub const SAME_SIZE: f32 = 0.02;
/// VRChat's first learnt poses further than this (metres) from where they put the copy when the person lined it up: the lining up no
/// longer holds (the avatar's panel moved with an update of it, or VRChat's), and the tools say so.
pub const OFFSET_MOVED_M: f32 = 0.015;

/// The first learnt poses of an opening against what the person's lining up kept of them ([`Fits::check_offset`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OffsetCheck {
    /// No lining up for the avatar at its size, or nothing learnt to check against.
    Nothing,
    /// Nothing kept yet: this one is kept now.
    Kept,
    /// Within [`OFFSET_MOVED_M`] of what was kept.
    Holds,
    /// Further, by so many metres.
    Moved(f32),
}

/// What was measured of VRChat's panel, per avatar (its id, as VRChat's OSC says it): where it opens from the wrist and how wide it is depend on
/// the avatar worn against its person (Request 18), so a measure is kept for the avatar it was made with; the latest serves an avatar with none
/// yet, as a better guess than the sandbox's. In `camera-panel-fit.json`; a file from before (one fit) is read as that latest.
///
/// Batch 1129 J round 2: what the person lined up by hand is kept apart from what the picture measured ([`Fits::people`]): it wins over the
/// picture until the person resets it ([`Fits::forget_person`]), which goes back to the picture's measure (or the guess). The window's Settings
/// asks the overlay for a lining-up through the same file ([`Fits::line_up_asked`]): both processes read and write it, the overlay looks at it
/// once a second while the camera's tools show ([`Fits::changed_since`]).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Fits {
    /// [`FITS_VERSION`] when written by this layout of the camera's tools; a file without it (or older) is from before and dropped once.
    #[serde(default)]
    pub version: u32,
    /// Measured by the picture, per avatar.
    #[serde(default)]
    pub avatars: std::collections::BTreeMap<String, Fit>,
    /// Lined up by the person, per avatar.
    #[serde(default)]
    pub people: std::collections::BTreeMap<String, Fit>,
    /// The latest the picture measured, of any avatar. Never used to lay another avatar's panel (batch 1207: a measure for one avatar
    /// laid the tools of every avatar not yet measured, 17.6 cm off once); only what Settings says of the file.
    #[serde(default)]
    pub latest: Option<Fit>,
    /// Openings at which the picture saw VRChat's panel away from what the person lined up, per avatar: said in Settings, never acted on.
    #[serde(default)]
    pub disagreements: std::collections::BTreeMap<String, Disagreement>,
    /// The window's Settings asked for a lining-up: the overlay begins one where the camera's tools show next, and clears this.
    #[serde(default)]
    pub line_up_asked: bool,
    /// Lined up by the person, per avatar and its size (`avatar@eye height in cm`, [`size_key`]), when VRChat said the size: [`Fits::people`]
    /// holds the latest of any size, used only at the size it was made at.
    #[serde(default)]
    pub people_sized: std::collections::BTreeMap<String, Fit>,
    /// Where the person dragged the camera's tools ("Grab to drag", batch 1235), per avatar and by where they float (over the camera, above
    /// either hand).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub tools: std::collections::BTreeMap<String, std::collections::BTreeMap<String, ToolsAside>>,
}

/// The camera's tools as dragged by hand: their plane in the frame of where they would stand (metres). `settled`: made while VRChat's panel's
/// place was measured or said, not only guessed.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ToolsAside {
    pub at: [[f32; 4]; 3],
    pub settled: bool,
}

impl ToolsAside {
    /// A place a hand could have put them: a turn with no scale in it, within a metre.
    fn sound(&self) -> bool {
        let axis = |c: usize| [self.at[0][c], self.at[1][c], self.at[2][c]];
        let unit = |c: usize| (dot(axis(c), axis(c)) - 1.0).abs() < 0.01;
        self.at.iter().flatten().all(|v| v.is_finite()) && (0..3).all(unit) && dot(axis(0), axis(1)).abs() < 0.01 && dot(axis(3), axis(3)) <= 1.0
    }
}

/// The key of `avatar` at eye height `eye`, to the centimetre.
pub fn size_key(avatar: &str, eye: f32) -> String {
    format!("{avatar}@{}", (eye * 100.0).round() as i64)
}

/// The picture against the person's lining up, for one avatar: at how many openings it measured VRChat's panel more than [`DISAGREE_M`] away
/// from it, and how far the last time (millimetres).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Disagreement {
    pub openings: u32,
    pub last_mm: f32,
}

/// Further than this from what the person lined up, a measure of the picture is a disagreement (metres): over the picture's own noise
/// ([`CORRECTION_DEADBAND_M`]) and what a hand lines up by eye.
pub const DISAGREE_M: f32 = 0.006;
/// From this many openings in disagreement, Settings says so (and still changes nothing: the person's lining up wins until reset).
pub const DISAGREEMENTS_SAID: u32 = 3;

/// The file's version (batch 1207): the camera's tools became one cluster over VRChat's panel, and every measure kept before it is dropped
/// once, logged ([`Fits::load`]): among them one the sandbox wrote into the person's own file, 17.6 cm off, which laid the cluster over the
/// panel for any avatar not yet measured.
pub const FITS_VERSION: u32 = 2;

impl Default for Fits {
    fn default() -> Fits {
        Fits { version: FITS_VERSION, avatars: Default::default(), people: Default::default(), latest: None, disagreements: Default::default(), line_up_asked: false, people_sized: Default::default(), tools: Default::default() }
    }
}

/// Where a fit comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitFrom {
    /// The person lined up the avatar worn.
    Person,
    /// The picture measured the avatar worn.
    Picture,
    /// The picture measured another avatar last (no longer used to lay the panel, see [`Fits::for_avatar`]).
    Latest,
}

/// How many avatars' measures are kept: the latest ones.
pub const FITS_KEPT: usize = 64;

impl Fits {
    /// The file. An app the VR sandbox started keeps its own (batch 1207: the sandbox runs the app with the person's own folders, and its
    /// measures of the test avatars went into the person's file, the latest of them used for every avatar the person had not measured).
    pub fn file() -> std::path::PathBuf {
        let name = if crate::steamvr_start::sandbox_test_app() { "camera-panel-fit-vr-sandbox.json" } else { "camera-panel-fit.json" };
        orbiters_core::paths::local_data_root().join(name)
    }

    /// What earlier openings measured. Read at each opening: small, and the person may have asked for it to be forgotten meanwhile. A file
    /// from before [`FITS_VERSION`] is written back without its measures, once, and that is logged.
    pub fn load() -> Fits {
        let Some(text) = std::fs::read_to_string(Self::file()).ok() else { return Fits::default() };
        let (fits, dropped) = Self::parse_counted(&text);
        if dropped > 0 {
            log_info!("{}: {dropped} camera panel measures from before the camera cluster (file version {FITS_VERSION}) dropped once", Self::file().display(), dropped = dropped, FITS_VERSION = FITS_VERSION); // i18n: not shown (a log's line)
            fits.save();
        }
        fits
    }

    /// When the file was last written, to read it again only when it changed.
    pub fn changed_since() -> Option<std::time::SystemTime> {
        std::fs::metadata(Self::file()).and_then(|m| m.modified()).ok()
    }

    /// The text of the file, as any of its shapes; what is not sound is left out. A fit of round 1 the person made (in `avatars`, `by_person`)
    /// goes to `people`.
    pub fn parse(text: &str) -> Fits {
        Self::parse_counted(text).0
    }

    /// [`Fits::parse`], and how many measures it dropped for being from before [`FITS_VERSION`].
    pub fn parse_counted(text: &str) -> (Fits, usize) {
        let mut fits = serde_json::from_str::<Fits>(text).unwrap_or_default();
        if fits.avatars.is_empty() && fits.people.is_empty() && fits.latest.is_none() {
            fits.latest = serde_json::from_str::<Fit>(text).ok().filter(|fit| !fit.by_person);
        }
        if fits.version < FITS_VERSION {
            let dropped = fits.avatars.len() + fits.people.len() + usize::from(fits.latest.is_some());
            return (Fits { line_up_asked: fits.line_up_asked, ..Fits::default() }, dropped);
        }
        let made: Vec<(String, Fit)> = fits.avatars.iter().filter(|(_, fit)| fit.by_person).map(|(id, fit)| (id.clone(), *fit)).collect();
        for (id, fit) in made {
            fits.avatars.remove(&id);
            fits.people.entry(id).or_insert(fit);
        }
        fits.avatars.retain(|_, fit| fit.sound());
        fits.people.retain(|_, fit| fit.sound());
        fits.people_sized.retain(|_, fit| fit.sound());
        for places in fits.tools.values_mut() {
            places.retain(|_, place| place.sound());
        }
        for fit in fits.people.values_mut().chain(fits.people_sized.values_mut()) {
            fit.by_person = true;
        }
        fits.latest = fits.latest.filter(|fit| fit.sound() && !fit.by_person);
        (fits, 0)
    }

    /// The fit for `avatar`, and where it comes from: the person's lining up, else the picture's measure of that avatar. Another avatar's
    /// measure is never used: an avatar not measured gets the built-in guess (batch 1207, Astra's review of 9671e28c).
    pub fn for_avatar(&self, avatar: Option<&str>) -> Option<(Fit, FitFrom)> {
        self.for_avatar_at(avatar, None)
    }

    /// [`Fits::for_avatar`] at the avatar's eye height `eye`, when VRChat said it: the person's lining up made at that size (batch 1227 D
    /// round 2); one made at another size is not used, the picture's measure or the guess is.
    pub fn for_avatar_at(&self, avatar: Option<&str>, eye: Option<f32>) -> Option<(Fit, FitFrom)> {
        let own = |map: &std::collections::BTreeMap<String, Fit>| avatar.and_then(|id| map.get(id)).copied();
        let sized = avatar.zip(eye).and_then(|(id, eye)| self.people_sized.get(&size_key(id, eye)).copied());
        let person = sized.or_else(|| own(&self.people).filter(|fit| fit.at_size(eye)));
        person.map(|fit| (fit, FitFrom::Person)).or_else(|| own(&self.avatars).map(|fit| (fit, FitFrom::Picture)))
    }

    /// The first learnt `offset` of VRChat's poses for `avatar` at size `eye`, against what its lining up kept: kept when nothing was (and
    /// the file then needs saving), else whether it still holds.
    pub fn check_offset(&mut self, avatar: Option<&str>, eye: Option<f32>, offset: [f32; 3]) -> OffsetCheck {
        let Some(id) = avatar else { return OffsetCheck::Nothing };
        let Some((fit, FitFrom::Person)) = self.for_avatar_at(Some(id), eye) else { return OffsetCheck::Nothing };
        if !offset.iter().all(|v| v.is_finite()) {
            return OffsetCheck::Nothing;
        }
        match fit.osc_offset_m {
            Some(kept) => {
                let by = sub(offset, kept);
                let by = dot(by, by).sqrt();
                if by <= OFFSET_MOVED_M { OffsetCheck::Holds } else { OffsetCheck::Moved(by) }
            }
            None => {
                let kept = Fit { osc_offset_m: Some(offset), ..fit };
                let key = eye.map(|eye| size_key(id, eye));
                if let Some(key) = key.filter(|k| self.people_sized.contains_key(k)) {
                    self.people_sized.insert(key, kept);
                }
                if self.people.get(id).is_some_and(|f| f.at_size(eye)) {
                    self.people.insert(id.to_string(), kept);
                }
                OffsetCheck::Kept
            }
        }
    }

    /// What `avatar` goes back to when the person resets: the picture's measure of it, or none (the guess).
    pub fn measured_for(&self, avatar: Option<&str>) -> Option<(Fit, FitFrom)> {
        Fits { people: Default::default(), people_sized: Default::default(), ..self.clone() }.for_avatar(avatar)
    }

    /// `fit` for `avatar`: the person's lining up (`by_person`), or the picture's measure (also the latest then).
    pub fn keep(&mut self, avatar: Option<&str>, fit: Fit) {
        if fit.by_person {
            if let Some(id) = avatar {
                self.people.insert(id.to_string(), fit);
                self.disagreements.remove(id);
                trim(&mut self.people, id);
                if let Some(eye) = fit.eye_height_m {
                    let key = size_key(id, eye);
                    self.people_sized.insert(key.clone(), fit);
                    trim(&mut self.people_sized, &key);
                }
            }
            return;
        }
        if let Some(id) = avatar {
            self.avatars.insert(id.to_string(), fit);
            trim(&mut self.avatars, id);
        }
        self.latest = Some(fit);
    }

    /// Where the person dragged `avatar`'s tools, floating at `place`.
    pub fn tools_aside(&self, avatar: &str, place: &str) -> Option<ToolsAside> {
        self.tools.get(avatar)?.get(place).copied()
    }

    /// It kept, or forgotten (`None`).
    pub fn keep_tools_aside(&mut self, avatar: &str, place: &str, aside: Option<ToolsAside>) {
        match aside {
            Some(aside) => {
                self.tools.entry(avatar.to_string()).or_default().insert(place.to_string(), aside);
                trim(&mut self.tools, avatar);
            }
            None => {
                if let Some(places) = self.tools.get_mut(avatar) {
                    places.remove(place);
                }
                self.tools.retain(|_, places| !places.is_empty());
            }
        }
    }

    /// The person's lining up of `avatar` forgotten: it goes back to what was measured. Whether there was one.
    pub fn forget_person(&mut self, avatar: Option<&str>) -> bool {
        let Some(id) = avatar else { return false };
        self.disagreements.remove(id);
        let prefix = format!("{id}@");
        let sized = self.people_sized.len();
        self.people_sized.retain(|k, _| !k.starts_with(&prefix));
        self.people.remove(id).is_some() || self.people_sized.len() != sized
    }

    /// One more opening at which the picture measured VRChat's panel `by` metres from the person's lining up of `avatar`.
    pub fn disagreed(&mut self, avatar: Option<&str>, by: f32) {
        let Some(id) = avatar.filter(|id| self.people.contains_key(*id)) else { return };
        let d = self.disagreements.entry(id.to_string()).or_default();
        d.openings += 1;
        d.last_mm = by * 1000.0;
    }

    /// Written for the next openings, and for the other process: whole, then put in place, so a reader never sees half of it.
    pub fn save(&self) -> bool {
        let file = Self::file();
        let written = serde_json::to_string_pretty(&Fits { version: FITS_VERSION, ..self.clone() }).map_err(|e| e.to_string()).and_then(|text| {
            let part = file.with_extension("json.part");
            std::fs::write(&part, text).and_then(|_| std::fs::rename(&part, &file)).map_err(|e| e.to_string())
        });
        if let Err(e) = written {
            log_warn!("{}: {e}", file.display(), e = e);
            return false;
        }
        true
    }
}

/// The latest `FITS_KEPT` of a map, `keep` among them.
fn trim<T>(map: &mut std::collections::BTreeMap<String, T>, keep: &str) {
    while map.len() > FITS_KEPT {
        let Some(first) = map.keys().find(|k| k.as_str() != keep).cloned() else { break };
        map.remove(&first);
    }
}


fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
