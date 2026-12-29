//! The avatar worn is read before Home is drawn for the first time: the window knows it as soon as it is linked, while its graphics
//! card still gets ready. Home takes over what is under way.
use super::elsewhere::{self, Parts};
use super::{channel, wanted, Errand, Link, Reader, Stop, Wake};
use crate::parts::public_avatars::wearer;
use crate::state::Snapshot;
use orbiters_character::clock;
use orbiters_core::locks::*;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Nobody took it over (another page was opened): it is let go of.
const WAITS: Duration = Duration::from_secs(10);

static SOON: Mutex<Option<Soon>> = Mutex::new(None);

/// One under way.
pub(super) struct Soon {
    pub avatar: String,
    pub heard: Option<Option<Parts>>,
    pub reader: Reader,
    pub link: Link,
    pub wake: Wake,
    pub stop: Stop,
    pub began: Instant,
}

/// What Home would read at once, if anything.
fn wants(snap: &Snapshot) -> Option<&str> {
    wanted(snap).filter(|_| !snap.steamvr.avatar_worn && (!snap.vrchat.running || snap.settings.home.force_show))
}

/// The window is linked.
pub fn begin(snap: &Snapshot) {
    let Some((soon, work)) = made(snap, Reader::default()) else { return };
    let began = soon.began;
    *SOON.locked() = Some(soon);
    clock::begin();
    let started = orbiters_core::threads::start("home-character", move || {
        work.run();
        std::thread::sleep(WAITS.saturating_sub(began.elapsed()));
        drop(SOON.locked().take());
    });
    if !started {
        drop(SOON.locked().take());
    }
}

pub(super) fn made(snap: &Snapshot, reader: Reader) -> Option<(Soon, Errand)> {
    let avatar = wants(snap)?.to_string();
    let (link, wake, cancel) = (channel(), Wake::default(), Arc::new(AtomicBool::new(false)));
    let heard = elsewhere::heard(snap, &avatar);
    let work = Errand {
        reader: reader.clone(),
        avatar: avatar.clone(),
        before: None,
        heard: heard.clone(),
        user: wearer(snap),
        choice: None,
        known: false,
        chosen: None,
        cancel: cancel.clone(),
        tx: link.0.clone(),
        wake: wake.clone(),
    };
    Some((Soon { avatar, heard, reader, link, wake, stop: Stop(cancel), began: Instant::now() }, work))
}

/// What is under way, for the first avatar Home reads; it ends where that is another one.
pub(super) fn taken() -> Option<Soon> {
    SOON.locked().take()
}
