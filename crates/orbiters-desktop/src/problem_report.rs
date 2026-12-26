//! "Report a problem", from the bug at the top of every page of the menus (batch 1235: "Add a bug button at the top of the overlay menu"): what went
//! wrong as one press, a few words if the person wants, a small picture of the moment, and the last lines this program wrote about itself, sent to
//! Orbiters the way its own problems already are ([`orbiters_core::diagnostics`]: the same place, masked the same way). Nothing goes before Send.
//!
//! The picture is of what showed when the bug was pressed: the process that draws the menus takes it in the same turn ([`Board::wanted`]), before the page
//! covers it. It is as small as the beta's menu reports' ([`crate::mismatch::Picture`]): names in the world cannot be read in it.
use crate::mismatch::Picture;
use orbiters_core::locks::*;
use orbiters_i18n::mark;
use std::sync::{Arc, Mutex};

/// What went wrong, as the page offers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    HearsNot,
    Menu,
    Missing,
    Slow,
    Closed,
    Other,
}

impl What {
    pub const ALL: [What; 6] = [What::HearsNot, What::Menu, What::Missing, What::Slow, What::Closed, What::Other];

    pub fn words(self) -> &'static str {
        match self {
            What::HearsNot => mark("N4N0 doesn't hear me"),
            What::Menu => mark("A menu is wrong"),
            What::Missing => mark("Something doesn't show"),
            What::Slow => mark("It's slow or stutters"),
            What::Closed => mark("It closed or froze"),
            What::Other => mark("Something else"),
        }
    }

    /// Its name in the report, for who reads it.
    pub fn key(self) -> &'static str {
        match self {
            What::HearsNot => "does not hear", // i18n: not shown (the report's words, for who reads it)
            What::Menu => "a menu is wrong", // i18n: not shown (the report's words, for who reads it)
            What::Missing => "something does not show", // i18n: not shown (the report's words, for who reads it)
            What::Slow => "slow or stutters", // i18n: not shown (the report's words, for who reads it)
            What::Closed => "closed or froze", // i18n: not shown (the report's words, for who reads it)
            What::Other => "something else", // i18n: not shown (the report's words, for who reads it)
        }
    }
}

/// The most a person can write.
pub const WORDS_MOST: usize = 400;

/// The picture of the moment: to show on the page, and as it is sent.
#[derive(Clone)]
pub struct Shot {
    /// Another for each picture taken: the page's key for it.
    pub id: u64,
    pub image: Arc<egui::ColorImage>,
    pub png: Arc<Vec<u8>>,
}

/// Where a report is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sending {
    /// Being written.
    #[default]
    Not,
    Sending,
    /// Orbiters has it; and the picture, when one was sent with it.
    Sent { picture: Option<bool> },
    /// Orbiters was not reached.
    Unreached,
    /// Orbiters did not take it.
    Refused,
}

#[derive(Default)]
struct Inner {
    wanted: bool,
    taken: u64,
    shot: Option<Shot>,
    sending: Sending,
}

/// What the page and the loop that takes the picture share.
#[derive(Default)]
pub struct Board(Mutex<Inner>);

impl Board {
    /// The bug was pressed: a new report, whose picture is taken this very turn.
    pub fn begin(&self) {
        let mut b = self.0.locked();
        // One still on its way is not begun again over: its answer would be taken for this one's.
        if b.sending == Sending::Sending {
            return;
        }
        (b.wanted, b.shot, b.sending) = (true, None, Sending::Not);
    }

    /// Whether a picture is asked for: once.
    pub fn wanted(&self) -> bool {
        std::mem::take(&mut self.0.locked().wanted)
    }

    pub fn taken(&self, picture: Option<Picture>) {
        let shot = picture.and_then(|p| {
            let image = Arc::new(egui::ColorImage::from_rgba_unmultiplied([p.width as usize, p.height as usize], &p.rgba));
            Some((image, Arc::new(png_of(&p)?)))
        });
        let mut b = self.0.locked();
        b.taken += 1;
        let id = b.taken;
        b.shot = shot.map(|(image, png)| Shot { id, image, png });
    }

    pub fn shot(&self) -> Option<Shot> {
        self.0.locked().shot.clone()
    }

    pub fn sending(&self) -> Sending {
        self.0.locked().sending
    }

    fn set(&self, sending: Sending) {
        self.0.locked().sending = sending;
    }

    /// Sends it, on a thread of its own. A test sends nothing.
    pub fn send(self: &Arc<Self>, what: What, words: &str, surface: &'static str, picture: bool) {
        if self.sending() == Sending::Sending {
            return;
        }
        let png = self.shot().filter(|_| picture).map(|s| s.png);
        self.set(Sending::Sending);
        let said = message(what, words, surface);
        if cfg!(test) {
            return;
        }
        let board = self.clone();
        let started = std::thread::Builder::new().name("problem-report".into()).spawn(move || {
            use orbiters_core::diagnostics::{self, send::Problem};
            let report = diagnostics::problem(said);
            board.set(match diagnostics::send::problem(&report, png.as_deref().map(Vec::as_slice)) {
                Problem::Taken { picture } => Sending::Sent { picture: png.is_some().then_some(picture) },
                Problem::Refused(_) => Sending::Refused,
                Problem::Unreached => Sending::Unreached,
            });
        });
        if started.is_err() {
            self.set(Sending::Unreached);
        }
    }

    #[cfg(test)]
    pub fn answer(&self, sending: Sending) {
        self.set(sending);
    }
}

/// The report's words, in English around what the person wrote.
pub fn message(what: What, words: &str, surface: &str) -> String {
    let words = words.trim();
    let head = format!("Problem report ({surface}): {}", what.key()); // i18n: not shown (a report's text, for who reads it)
    if words.is_empty() { head } else { format!("{head}. {words}") }
}

fn png_of(p: &Picture) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, p.width, p.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().ok()?.write_image_data(&p.rgba).ok()?;
    Some(out)
}

/// The one of this process: its panels and its loop. A test's panels each have their own.
pub fn board() -> Arc<Board> {
    if cfg!(test) {
        return Arc::default();
    }
    static BOARD: std::sync::OnceLock<Arc<Board>> = std::sync::OnceLock::new();
    BOARD.get_or_init(Arc::default).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_says_what_and_the_words() {
        assert_eq!(message(What::HearsNot, "  since the update ", "vr"), "Problem report (vr): does not hear. since the update");
        assert_eq!(message(What::Other, " ", "desktop"), "Problem report (desktop): something else");
    }

    /// The picture is asked for once a press, and is another press's no more; a report on its way is not written over.
    #[test]
    fn each_press_takes_one_picture_and_never_disturbs_one_being_sent() {
        let board = Arc::new(Board::default());
        assert!(!board.wanted());
        board.begin();
        assert!(board.wanted() && !board.wanted(), "asked once");
        board.taken(Some(Picture { width: 2, height: 1, rgba: vec![255; 8] }));
        let first = board.shot().expect("the picture");
        assert_eq!(first.image.size, [2, 1]);
        assert_eq!(&first.png[1..4], b"PNG");
        board.begin();
        assert!(board.shot().is_none(), "a new report has none of the one before");
        board.taken(Some(Picture { width: 2, height: 1, rgba: vec![0; 8] }));
        assert_ne!(board.shot().unwrap().id, first.id);
        board.send(What::Menu, "", "vr", true);
        assert_eq!(board.sending(), Sending::Sending);
        board.begin();
        assert_eq!(board.sending(), Sending::Sending, "its answer is still awaited");
        board.answer(Sending::Sent { picture: Some(true) });
        board.begin();
        assert_eq!(board.sending(), Sending::Not);
    }
}
