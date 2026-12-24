//! The computers' photos and videos as the phone apps see them: the shared phone core's `devices::media`, flat and in words.
//! A list of thousands never crosses at once: the app asks for the rows it shows.

use orbiters_n4n0_mobile::devices::media as core;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MediaKinds {
    All,
    Photos,
    Videos,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MediaPlace {
    Anywhere,
    /// Kept on this phone.
    Kept,
    Computer { id: String },
}

/// What the list shows.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MediaFilter {
    pub kinds: MediaKinds,
    pub place: MediaPlace,
}

impl From<MediaFilter> for core::Filter {
    fn from(f: MediaFilter) -> Self {
        core::Filter {
            kinds: match f.kinds {
                MediaKinds::All => core::Kinds::All,
                MediaKinds::Photos => core::Kinds::Photos,
                MediaKinds::Videos => core::Kinds::Videos,
            },
            from: match f.place {
                MediaPlace::Anywhere => core::From::Anywhere,
                MediaPlace::Kept => core::From::Kept,
                MediaPlace::Computer { id } => core::From::Computer(id),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MediaState {
    /// On a computer.
    There,
    /// To ask before it is fetched ("It is large: 340 MB. Fetch it?").
    Question { text: String },
    /// How much came, out of a hundred.
    Fetching { percent: u8, line: String },
    /// It goes on by itself; why it waits.
    Waiting { percent: u8, why: String },
    Failed { why: String },
    /// Whole on this phone. `kept`: in the person's folder; else the phone may let it go.
    Here { path: String, kept: bool },
}

/// A photo or a video.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MediaItem {
    pub id: String,
    pub video: bool,
    pub name: String,
    pub world: String,
    /// When it was taken, Unix seconds: the phone writes it as its owner reads dates.
    pub taken: i64,
    /// "2.4 MB".
    pub size: String,
    /// A video's length ("1:05"), when known.
    pub length: Option<String>,
    /// Pixels; 0 when not known.
    pub width: u32,
    pub height: u32,
    /// The computers that have it ("Studio PC, Laptop").
    pub computers: String,
    /// One of them is connected now.
    pub reachable: bool,
    /// The thumbnail's file, once here.
    pub thumb: Option<String>,
    pub state: MediaState,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MediaComputer {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// "Connected, on your network", or why not.
    pub line: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MediaView {
    /// Another number when rows came, went or moved.
    pub list: u64,
    /// Another number when something on a row changed.
    pub tick: u64,
    pub photos: u32,
    pub videos: u32,
    pub kept: u32,
    pub computers: Vec<MediaComputer>,
    /// Why there is nothing at all to show.
    pub empty: Option<String>,
    /// One sentence under the list.
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct MediaStorage {
    /// "38 MB".
    pub thumbs: String,
    pub opened: String,
    /// "3 items, 120 MB".
    pub kept: String,
    /// Something can be freed.
    pub clearable: bool,
}

pub fn size_words(bytes: u64) -> String {
    match bytes {
        0..=999 => format!("{bytes} B"),
        1_000..=999_999 => format!("{} KB", bytes / 1000),
        1_000_000..=99_999_999 => format!("{:.1} MB", bytes as f64 / 1e6),
        100_000_000..=999_999_999 => format!("{} MB", bytes / 1_000_000),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

/// "1:05", "1:02:09".
fn length(seconds: u32) -> Option<String> {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (seconds, h) {
        (0, _) => None,
        (_, 0) => Some(format!("{m}:{s:02}")),
        _ => Some(format!("{h}:{m:02}:{s:02}")),
    }
}

fn percent(done: u64, total: u64) -> u8 {
    (done.saturating_mul(100)).checked_div(total).unwrap_or(0).min(100) as u8
}

pub fn item(i: core::Item) -> MediaItem {
    let (width, height) = i.size.unwrap_or((0, 0));
    MediaItem {
        id: i.id,
        video: i.video,
        name: i.name,
        world: i.world,
        taken: i.taken.min(i64::MAX as u64) as i64,
        size: size_words(i.bytes),
        length: length(i.seconds),
        width,
        height,
        computers: i.computers.join(", "),
        reachable: i.reachable,
        thumb: i.thumb,
        state: match i.state {
            core::ItemState::There => MediaState::There,
            core::ItemState::Question(text) => MediaState::Question { text },
            core::ItemState::Fetching { done, total } => MediaState::Fetching { percent: percent(done, total), line: format!("{} of {}", size_words(done), size_words(total)) },
            core::ItemState::Waiting { done, total, why } => MediaState::Waiting { percent: percent(done, total), why },
            core::ItemState::Failed(why) => MediaState::Failed { why },
            core::ItemState::Here { path, kept } => MediaState::Here { path, kept },
        },
    }
}

pub fn view(s: &core::Summary) -> MediaView {
    let empty = (s.photos + s.videos == 0).then(|| {
        if s.reading {
            "Reading the list…"
        } else if s.computers.is_empty() {
            "Sign in to Orbiters in N4N0 on your computer too: its photos and videos show here."
        } else if s.computers.iter().any(|c| c.connected) {
            "No photos or videos on your computers yet."
        } else {
            "Your photos and videos show here once a computer is connected."
        }
        .to_string()
    });
    MediaView {
        list: s.list,
        tick: s.tick,
        photos: s.photos as u32,
        videos: s.videos as u32,
        kept: s.kept as u32,
        computers: s.computers.iter().map(|c| MediaComputer { id: c.id.clone(), name: c.name.clone(), connected: c.connected, line: c.line.clone() }).collect(),
        empty,
        note: if s.truncated { "One of your computers has more than this phone can list." } else { "They come straight from your computers, never through Orbiters." }.into(),
    }
}

pub fn storage(s: &core::Storage) -> MediaStorage {
    let items = if s.kept_count == 1 { "1 item".to_string() } else { format!("{} items", s.kept_count) };
    MediaStorage { thumbs: size_words(s.thumbs), opened: size_words(s.opened), kept: if s.kept_count == 0 { "Nothing yet".into() } else { format!("{items}, {}", size_words(s.kept)) }, clearable: s.thumbs + s.opened > 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_lengths_in_words() {
        assert_eq!((size_words(512), size_words(48_000), size_words(2_440_000)), ("512 B".into(), "48 KB".into(), "2.4 MB".into()));
        assert_eq!((size_words(340_400_000), size_words(1_260_000_000)), ("340 MB".into(), "1.3 GB".into()));
        assert_eq!((length(0), length(5), length(65), length(3729)), (None, Some("0:05".into()), Some("1:05".into()), Some("1:02:09".into())));
        assert_eq!((percent(1, 4), percent(5, 0), percent(9, 4)), (25, 0, 100));
    }

    #[test]
    fn an_empty_list_says_why() {
        let pc = |connected| core::Computer { id: "a".into(), name: "Desk".into(), connected, line: String::new() };
        let says = |s: core::Summary| view(&s).empty.unwrap_or_default();
        assert!(says(core::Summary::default()).contains("on your computer too"));
        assert!(says(core::Summary { computers: vec![pc(false)], ..Default::default() }).contains("once a computer is connected"));
        assert!(says(core::Summary { computers: vec![pc(true)], ..Default::default() }).starts_with("No photos or videos"));
        assert!(says(core::Summary { computers: vec![pc(true)], reading: true, ..Default::default() }).starts_with("Reading"));
        assert_eq!(view(&core::Summary { photos: 1, ..Default::default() }).empty, None);
    }

    #[test]
    fn an_item_in_words() {
        let i = item(core::Item { id: "ab".into(), video: true, bytes: 12_000_000, seconds: 65, size: Some((1920, 1080)), computers: vec!["Desk".into(), "Laptop".into()], state: core::ItemState::Fetching { done: 3_000_000, total: 12_000_000 }, ..Default::default() });
        assert_eq!((i.size.as_str(), i.length.as_deref(), i.width, i.computers.as_str()), ("12.0 MB", Some("1:05"), 1920, "Desk, Laptop"));
        assert_eq!(i.state, MediaState::Fetching { percent: 25, line: "3.0 MB of 12.0 MB".into() });
        assert_eq!(storage(&core::Storage { kept: 5_000_000, kept_count: 2, ..Default::default() }).kept, "2 items, 5.0 MB");
    }
}
