//! The computer that has the avatar.
use crate::wire::{answer, asked, Answer, Ask, Of, Version, PIECE};
use crate::{Exchange, Service};
use orbiters_character::packed::{is_avatar, List};
use orbiters_core::locks::*;
use orbiters_link::{wire::AVATAR, Handlers};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Pieces on their way at once, to all computers.
const AT_ONCE: usize = 4;
/// While a game runs here: one piece at a time, small, and no more than this many bytes a second.
const GENTLE_PIECE: u32 = 256 << 10;
const GENTLE: f64 = (4 << 20) as f64;
/// Versions told of and avatars to look at after a game: more is somebody asking for the sake of it.
const REMEMBERED: usize = 16;

/// One of the pieces on their way.
struct Sending<'a>(&'a Service);
impl Drop for Sending<'_> {
    fn drop(&mut self) {
        self.0.sending.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Exchange {
    pub fn handlers(&self, h: Handlers) -> Handlers {
        let (ex, guard) = (self.clone(), self.clone());
        h.on_request(AVATAR, move |from, body| {
            let s = ex.service();
            async move {
                tokio::task::spawn_blocking(move || {
                    let s = s.filter(|s| s.valid(from))?;
                    let said = match asked(&body) {
                        Some(ask) => s.serve(ask)?,
                        // (The answer's own number says which of the two is older.)
                        None => Answer::Nothing,
                    };
                    s.valid(from).then(|| answer(said))
                })
                .await
                .ok()
                .flatten()
                .map(Into::into)
                .ok_or_else(|| "unavailable".to_owned())
            }
        })
        .guard(AVATAR, move || guard.service().is_some_and(|s| s.active()))
    }
}

impl Service {
    fn serve(&self, ask: Ask) -> Option<Answer> {
        match ask {
            Ask::Look { avatar, have } => is_avatar(&avatar).then(|| self.tell(&avatar, have)),
            Ask::Bytes { version, section, offset, len } => self.bytes(version, section, offset, len),
        }
    }

    fn tell(&self, avatar: &str, have: Option<Version>) -> Answer {
        let playing = (self.host.playing)();
        if playing {
            let mut after = self.after.locked();
            if after.len() < REMEMBERED {
                after.insert(avatar.into());
            }
        }
        let Some(found) = self.host.shelf.find(avatar, playing) else { return Answer::Nothing };
        let packed = found.packed.and_then(|p| Some((List::of_file(&mut File::open(&p).ok()?).ok().filter(|l| l.avatar == avatar)?, p)));
        let old = !playing && (packed.is_none() || !found.current);
        let making = old && self.host.shelf.make(avatar);
        let of = Of { chosen: found.chosen, saved: found.saved, making };
        match packed {
            Some((list, path)) => {
                let version = list.version();
                let mut told = self.told.locked();
                if told.len() >= REMEMBERED && !told.contains_key(&version) {
                    told.pop_first();
                }
                told.insert(version, path);
                match list.bytes() {
                    _ if have == Some(version) => Answer::Same(of),
                    Ok(list) => Answer::List(of, list),
                    Err(_) => Answer::Failed,
                }
            }
            None if playing => Answer::Playing,
            None if making => Answer::Making,
            None => Answer::Failed,
        }
    }

    /// `None`: asked for what cannot be.
    fn bytes(&self, version: Version, section: u16, offset: u32, len: u32) -> Option<Answer> {
        if len == 0 || len > PIECE {
            return None;
        }
        let Some(path) = self.told.locked().get(&version).cloned() else { return Some(Answer::Gone) };
        let playing = (self.host.playing)();
        let before = self.sending.fetch_add(1, Ordering::AcqRel);
        let _sending = Sending(self);
        if before >= if playing { 1 } else { AT_ONCE } || playing && (self.host.busy)() {
            return Some(Answer::Later);
        }
        // Opened for each piece: a newer one may take its place at any time, and is not held up by this.
        let Ok(mut file) = File::open(path) else { return Some(Answer::Gone) };
        let Some(list) = List::of_file(&mut file).ok().filter(|l| l.version() == version) else { return Some(Answer::Gone) };
        let s = list.sections.get(usize::from(section))?;
        let left = s.len.checked_sub(offset).filter(|n| *n > 0)?;
        let n = len.min(left).min(if playing { GENTLE_PIECE } else { PIECE });
        #[cfg(test)]
        self.line.wait(n);
        if playing {
            self.gently(n);
        }
        let mut out = vec![0; n as usize];
        file.seek(SeekFrom::Start(list.at(usize::from(section))? + u64::from(offset))).ok()?;
        let read = file.read_exact(&mut out).is_ok();
        #[cfg(test)]
        self.line.spoil(&mut out);
        Some(if read { Answer::Bytes(out) } else { Answer::Gone })
    }

    /// Waits until these bytes may leave beside the game.
    fn gently(&self, n: u32) {
        let wait = {
            let mut next = self.pace.locked();
            let at = (*next).max(Instant::now());
            *next = at + Duration::from_secs_f64(f64::from(n) / GENTLE);
            at.saturating_duration_since(Instant::now())
        };
        std::thread::sleep(wait);
    }

    /// The avatar worn is packed before the other computer asks: once it is worn, and when its project was saved since. `last`: what was
    /// looked at, and when. Not in a game, and not while no other computer is there.
    pub(crate) fn ahead(&self, last: &mut Option<(String, Instant)>, every: Duration) {
        if !self.active() || (self.host.playing)() || !self.peers.locked().clone().into_iter().any(|d| self.direct(d)) {
            return;
        }
        let Some(worn) = (self.host.worn)().filter(|a| is_avatar(a)) else { return };
        if last.as_ref().is_some_and(|(a, at)| *a == worn && at.elapsed() < every) {
            return;
        }
        if self.host.shelf.find(&worn, false).is_some_and(|f| !f.current) {
            self.host.shelf.make(&worn);
        }
        *last = Some((worn, Instant::now()));
    }

    /// The game is over: what was asked for meanwhile is packed, if it is not or no longer as it was.
    pub(crate) fn after_the_game(&self) {
        if self.after.locked().is_empty() || !self.active() || (self.host.playing)() {
            return;
        }
        let asked = std::mem::take(&mut *self.after.locked());
        for avatar in asked {
            if self.host.shelf.find(&avatar, false).is_some_and(|f| !f.current) {
                self.host.shelf.make(&avatar);
            }
        }
    }
}
