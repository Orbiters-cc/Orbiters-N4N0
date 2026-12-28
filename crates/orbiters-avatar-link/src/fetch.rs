//! The computer whose Home wants the avatar.
use crate::wire::{answered, ask, Answer, Ask, Of, Read, Version, PIECE};
use crate::{list_file, part_file, peer, Service, Snapshot, Stage, Why};
use orbiters_character::packed::List;
use orbiters_core::locks::*;
use orbiters_link::{wire::AVATAR, DeviceId, Link, Reply};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

/// How often the other computer is asked whether it is still the same.
const LOOKS: Duration = Duration::from_secs(30);
/// While it is packed there, or no other computer can be reached.
const SOON: Duration = Duration::from_millis(500);
const NOBODY: Duration = Duration::from_secs(5);
/// How often the avatar worn is looked at while Home here wants none, and whether its project was saved since.
const WORN: Duration = Duration::from_secs(10);
const SAVED: Duration = Duration::from_secs(300);
/// The most the whole of it may take, packing there and coming here each.
const PATIENCE: Duration = Duration::from_secs(180);
/// Nothing at all came for this long.
const STILL: Duration = Duration::from_secs(20);
/// Left on the disk after it.
const ROOM: u64 = 1 << 30;

/// Why it did not go on.
enum End {
    /// Another avatar, a game, sharing off, the end of the link: nothing to say.
    Called,
    /// The other computer has another version by now.
    Gone,
    Why(Why),
}
impl From<std::io::Error> for End {
    fn from(e: std::io::Error) -> Self {
        End::Why(if e.kind() == std::io::ErrorKind::StorageFull { Why::NoSpace } else { Why::Disk })
    }
}

/// What one computer said to a look, the better ones first.
enum Said {
    Has(Of, Option<List>),
    Not(Why),
    Nothing,
}

/// A range of a section still to come.
struct Piece {
    section: usize,
    offset: u32,
    len: u32,
}

struct Coming<'a> {
    list: &'a List,
    folder: &'a Path,
    todo: VecDeque<Piece>,
    /// Bytes missing of each section, and whether it came wrong once.
    left: Vec<(u32, bool)>,
    done: u64,
    moved: Instant,
}

impl Service {
    pub(crate) fn run(&self) {
        // (Parts of a run before this one: half of something, for a screen that is gone.)
        let _ = fs::remove_dir_all(&self.host.coming);
        let mut wanted: Option<String> = None;
        let mut next = Instant::now();
        let mut since = Instant::now();
        let mut ahead = None;
        while !self.stop.load(Ordering::Acquire) {
            let Some(shared) = self.shared.upgrade() else { return };
            let want = shared.wanted();
            drop(shared);
            if want != wanted {
                let _ = fs::remove_dir_all(&self.host.coming);
                *self.view.locked() = want.as_ref().map(|a| Snapshot {
                    avatar: a.clone(),
                    device: None,
                    stage: Stage::Looking,
                    why: None,
                    version: None,
                    folder: None,
                    done: 0,
                    total: 0,
                });
                wanted = want;
                (next, since) = (Instant::now(), Instant::now());
                (self.host.wake)();
            }
            if self.now.swap(false, Ordering::AcqRel) {
                (next, since) = (Instant::now(), Instant::now());
            }
            self.ahead(&mut ahead, SAVED);
            let Some(avatar) = &wanted else {
                thread::park_timeout(WORN);
                continue;
            };
            let wait = next.saturating_duration_since(Instant::now());
            // Nothing is asked while a game runs here.
            if !self.active() || (self.host.playing)() || !wait.is_zero() {
                thread::park_timeout(wait.clamp(Duration::from_millis(20), Duration::from_secs(1)));
                continue;
            }
            let (pause, making) = self.round(avatar);
            // Being packed there: asked often, but not for ever.
            if !making {
                since = Instant::now();
            } else if since.elapsed() > PATIENCE {
                self.show(|v| {
                    if v.why == Some(Why::Making) {
                        (v.stage, v.why) = (Stage::Not, Some(Why::Stopped));
                    }
                });
            }
            next = Instant::now() + if making && since.elapsed() <= PATIENCE { SOON } else { pause };
        }
        let _ = fs::remove_dir_all(&self.host.coming);
    }

    pub(crate) fn show(&self, change: impl FnOnce(&mut Snapshot)) {
        let mut view = self.view.locked();
        let Some(v) = view.as_mut() else { return };
        let before = v.clone();
        change(v);
        if *v != before {
            drop(view);
            (self.host.wake)();
        }
    }

    /// Whether to go on with this avatar from this computer.
    fn going(&self, avatar: &str, d: DeviceId) -> bool {
        self.valid(d) && !(self.host.playing)() && self.shared.upgrade().is_some_and(|s| s.wanted().as_deref() == Some(avatar))
    }

    /// What is kept of it: the file, and what is in it.
    fn kept(&self, avatar: &str) -> Option<(PathBuf, List)> {
        let path = self.host.shelf.kept(avatar)?;
        let list = List::of_file(&mut File::open(&path).ok()?).ok().filter(|l| l.avatar == avatar)?;
        Some((path, list))
    }

    /// Asks every computer that can be reached, and brings what is new. Answers when to look again, and whether it is being packed.
    fn round(&self, avatar: &str) -> (Duration, bool) {
        let peers: Vec<DeviceId> = self.peers.locked().iter().copied().filter(|d| self.direct(*d)).collect();
        let kept = self.kept(avatar);
        // All of it is here and waits to be looked at: that is what there is to compare with. (Unless somebody cleaned up.)
        let there = |v: &&Snapshot| v.folder.as_ref().zip(v.version.as_ref()).is_some_and(|(folder, version)| list_file(folder, version).is_file());
        let here = self.view.locked().as_ref().filter(|v| v.stage == Stage::All).filter(there).and_then(|v| v.version);
        let have = here.or(kept.as_ref().map(|k| k.1.version()));
        let mut best: Option<(DeviceId, Said)> = None;
        for d in &peers {
            let said = self.look(*d, avatar, have);
            if !self.going(avatar, *d) {
                continue;
            }
            let worth = |s: &Said| match s {
                Said::Has(of, _) => (3, of.chosen, of.saved),
                Said::Not(Why::Making) => (2, false, 0),
                Said::Not(_) => (1, false, 0),
                Said::Nothing => (0, false, 0),
            };
            if best.as_ref().is_none_or(|b| worth(&said) > worth(&b.1)) {
                best = Some((*d, said));
            }
        }
        let Some((d, said)) = best else {
            let stage = if have.is_some() { Stage::Kept } else { Stage::Nowhere };
            self.show(|v| {
                if v.stage != Stage::All {
                    (v.stage, v.why, v.device) = (stage, None, None);
                }
            });
            return (NOBODY, false);
        };
        let from = Some(peer(d));
        match said {
            Said::Has(of, None) => {
                self.show(|v| {
                    if v.stage != Stage::All {
                        (v.stage, v.why, v.device, v.version) = (Stage::Kept, None, from, have);
                    }
                });
                (LOOKS, of.making)
            }
            Said::Has(of, Some(list)) => {
                let version = list.version();
                if self.refused.locked().contains(&version) {
                    self.show(|v| (v.stage, v.why, v.device) = (Stage::Not, Some(Why::Broken), from));
                    return (LOOKS, of.making);
                }
                let end = self.bring(avatar, d, &list, kept.as_ref());
                match end {
                    Ok(()) => (LOOKS, of.making),
                    Err(End::Called) => (SOON, false),
                    Err(End::Gone) => (SOON, true),
                    Err(End::Why(why)) => {
                        if why == Why::Broken {
                            self.refuse(version);
                        }
                        // What can be drawn stays, soft as it is.
                        self.show(|v| {
                            v.why = Some(why);
                            if v.stage != Stage::Small {
                                v.stage = Stage::Not;
                            }
                        });
                        (if why == Why::Stopped { NOBODY } else { LOOKS }, false)
                    }
                }
            }
            Said::Not(why) => {
                // Something of it is here already: nothing to say.
                self.show(|v| {
                    if !matches!(v.stage, Stage::Small | Stage::All) {
                        let stage = if have.is_some() {
                            Stage::Kept
                        } else if why == Why::Making {
                            Stage::Looking
                        } else {
                            Stage::Not
                        };
                        (v.stage, v.why, v.device) = (stage, (stage != Stage::Kept).then_some(why), from);
                    }
                });
                (LOOKS, why == Why::Making)
            }
            Said::Nothing => {
                let stage = if have.is_some() { Stage::Kept } else { Stage::Nowhere };
                self.show(|v| {
                    if !matches!(v.stage, Stage::Small | Stage::All) {
                        (v.stage, v.why, v.device) = (stage, None, None);
                    }
                });
                (LOOKS, false)
            }
        }
    }

    fn look(&self, d: DeviceId, avatar: &str, have: Option<Version>) -> Said {
        let Some(bg) = self.bg.upgrade() else { return Said::Nothing };
        let said = bg.try_block_on(|link| self.while_going(avatar, d, call(link, d, Ask::Look { avatar: avatar.into(), have })));
        match said {
            Ok(Ok(Ok(Answer::Same(of)))) if have.is_some() => Said::Has(of, None),
            Ok(Ok(Ok(Answer::List(of, list)))) => match List::read(&list) {
                Ok(l) if l.avatar == avatar => Said::Has(of, Some(l)),
                _ => Said::Not(Why::Broken),
            },
            Ok(Ok(Ok(Answer::Making))) => Said::Not(Why::Making),
            Ok(Ok(Ok(Answer::Playing))) => Said::Not(Why::Playing),
            Ok(Ok(Ok(Answer::Failed))) => Said::Not(Why::Unreadable),
            Ok(Ok(Err(why))) if why != Why::Stopped => Said::Not(why),
            _ => Said::Nothing,
        }
    }

    /// `f`, or the end of it as soon as nobody wants it any more.
    async fn while_going<T>(&self, avatar: &str, d: DeviceId, f: impl std::future::Future<Output = T>) -> Result<T, End> {
        let stopped = async {
            while self.going(avatar, d) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::select! {
            biased;
            () = stopped => Err(if self.direct(d) { End::Called } else { End::Why(Why::Stopped) }),
            out = f => Ok(out),
        }
    }

    /// Everything of the list that is not here yet, in its order.
    fn bring(&self, avatar: &str, d: DeviceId, list: &List, kept: Option<&(PathBuf, List)>) -> Result<(), End> {
        let (version, began) = (list.version(), Instant::now());
        let folder = self.host.coming.join(&blake3::hash(avatar.as_bytes()).to_hex()[..32]);
        fs::create_dir_all(&folder)?;
        // Parts of a version before this one that are still good stay: they are called by what is in them.
        for e in fs::read_dir(&folder)?.flatten() {
            if !list.sections.iter().any(|s| part_file(&folder, &s.hash) == e.path()) {
                let _ = fs::remove_file(e.path());
            }
        }
        let mut c = Coming { list, folder: &folder, todo: VecDeque::new(), left: vec![], done: 0, moved: Instant::now() };
        let mut kept = kept.and_then(|(path, l)| Some((File::open(path).ok()?, l)));
        for (section, s) in list.sections.iter().enumerate() {
            let path = part_file(&folder, &s.hash);
            // One picture may be there twice: it comes once.
            let twice = list.sections[..section].iter().any(|b| b.hash == s.hash);
            if twice
                || path.exists()
                || s.len == 0 && s.holds(&[]) && fs::write(&path, []).is_ok()
                || kept.as_mut().is_some_and(|(f, l)| copied(f, l, s, &path))
            {
                c.left.push((0, false));
                c.done += u64::from(s.len);
                continue;
            }
            c.left.push((s.len, false));
            c.ask_for(section);
        }
        let missing = list.total() - c.done;
        if missing > 0 && (self.host.free)(&folder).is_none_or(|free| free < missing.saturating_add(ROOM)) {
            return Err(End::Why(Why::NoSpace));
        }
        fs::write(list_file(&folder, &version), list.bytes().map_err(|_| End::Why(Why::Broken))?)?;
        let (total, brought) = (list.total(), missing);
        let first = c.has_first();
        self.show(|v| {
            (v.device, v.version, v.folder, v.done, v.total, v.why) = (Some(peer(d)), Some(version), Some(folder.clone()), c.done, total, None);
            v.stage = if first { Stage::Small } else { Stage::Coming };
        });
        let drawable = Cell::new(first.then(|| began.elapsed()));
        if missing > 0 {
            let bg = self.bg.upgrade().ok_or(End::Called)?;
            let c = RefCell::new(c);
            bg.try_block_on(|link| async {
                // Two pieces on their way: the line does not wait while the next one is asked for.
                let both = async {
                    tokio::try_join!(self.pull(link, d, version, &c, began, &drawable), self.pull(link, d, version, &c, began, &drawable)).map(|_| ())
                };
                self.while_going(avatar, d, both).await?
            })
            .map_err(|_| End::Why(Why::Stopped))??;
        }
        self.show(|v| (v.stage, v.done) = (Stage::All, total));
        orbiters_core::log_info!(
            // i18n: not shown (the log)
            "avatar link: it can be drawn after {first} ms, all of it is here after {all} ms ({brought} of {total} bytes came)",
            first = drawable.get().unwrap_or_else(|| began.elapsed()).as_millis(),
            all = began.elapsed().as_millis(),
            brought = brought,
            total = total
        );
        Ok(())
    }

    /// Takes one piece after another, until none is left.
    async fn pull(
        &self,
        link: &Link,
        d: DeviceId,
        version: Version,
        c: &RefCell<Coming<'_>>,
        began: Instant,
        drawable: &Cell<Option<Duration>>,
    ) -> Result<(), End> {
        loop {
            let Some(mut p) = c.borrow_mut().todo.pop_front() else { return Ok(()) };
            while p.len > 0 {
                if began.elapsed() > PATIENCE || c.borrow().moved.elapsed() > STILL {
                    return Err(End::Why(Why::Stopped));
                }
                let bytes = match call(link, d, Ask::Bytes { version, section: p.section as u16, offset: p.offset, len: p.len }).await {
                    // (Fewer than asked for: a game runs there.)
                    Ok(Answer::Bytes(b)) if !b.is_empty() && b.len() <= p.len as usize => b,
                    Ok(Answer::Later) => {
                        // It is there and has other things to do: that is not standing still. Back in its place, so that it is the next
                        // one to go: the parts that are needed first stay first.
                        {
                            let mut c = c.borrow_mut();
                            c.moved = Instant::now();
                            c.todo.push_front(p);
                        }
                        tokio::time::sleep(Duration::from_millis(200)).await;
                        break;
                    }
                    Ok(Answer::Gone) => return Err(End::Gone),
                    Ok(_) => return Err(End::Why(Why::Broken)),
                    Err(why) => return Err(End::Why(why)),
                };
                let mut c = c.borrow_mut();
                c.write(p.section, p.offset, &bytes)?;
                (p.offset, p.len) = (p.offset + bytes.len() as u32, p.len - bytes.len() as u32);
                let whole = c.took(p.section, bytes.len() as u32)?;
                let (done, first) = (c.done, whole && p.section < 2 && c.has_first());
                drop(c);
                if whole {
                    self.show(|v| {
                        v.done = done;
                        if first {
                            v.stage = Stage::Small;
                        }
                    });
                }
                if first {
                    drawable.set(Some(began.elapsed()));
                }
            }
        }
    }

    fn refuse(&self, version: Version) {
        let mut refused = self.refused.locked();
        if refused.len() >= 64 {
            refused.pop_first();
        }
        refused.insert(version);
        let _ = fs::remove_dir_all(&self.host.coming);
    }

    pub(crate) fn checked(&self, version: &Version, good: bool) {
        let mine = self.view.locked().as_ref().is_some_and(|v| v.version.as_ref() == Some(version));
        if !good {
            self.refuse(*version);
        } else if mine {
            let _ = fs::remove_dir_all(&self.host.coming);
        }
        if mine {
            self.show(|v| {
                v.folder = None;
                (v.stage, v.why) = if good { (Stage::Kept, None) } else { (Stage::Not, Some(Why::Broken)) };
            });
        }
    }
}

impl Coming<'_> {
    fn ask_for(&mut self, section: usize) {
        let len = self.list.sections[section].len;
        self.todo.extend((0..len).step_by(PIECE as usize).map(|offset| Piece { section, offset, len: PIECE.min(len - offset) }));
    }
    fn has_first(&self) -> bool {
        self.left[..2].iter().all(|l| l.0 == 0)
    }
    fn half(&self, section: usize) -> PathBuf {
        self.folder.join(format!("{section}.half"))
    }
    fn write(&self, section: usize, offset: u32, bytes: &[u8]) -> Result<(), End> {
        let mut f = File::options().create(true).truncate(false).write(true).open(self.half(section))?;
        f.seek(SeekFrom::Start(offset.into()))?;
        Ok(f.write_all(bytes)?)
    }
    /// Whether that was the last of the section: then it is what it says, or it is asked for once more.
    fn took(&mut self, section: usize, n: u32) -> Result<bool, End> {
        self.moved = Instant::now();
        self.left[section].0 -= n;
        if self.left[section].0 > 0 {
            return Ok(false);
        }
        let (s, half) = (self.list.sections[section], self.half(section));
        let mut h = blake3::Hasher::new();
        h.update_reader(File::open(&half)?)?;
        if *h.finalize().as_bytes() != s.hash {
            if std::mem::replace(&mut self.left[section], (s.len, true)).1 {
                return Err(End::Why(Why::Broken));
            }
            fs::remove_file(&half)?;
            self.ask_for(section);
            return Ok(false);
        }
        fs::rename(half, part_file(self.folder, &s.hash))?;
        self.done += u64::from(s.len);
        Ok(true)
    }
}

/// A part that is in the kept file as well, taken from there.
fn copied(f: &mut File, l: &List, s: &orbiters_character::packed::Section, to: &Path) -> bool {
    use std::io::Read;
    let Some(at) = l.sections.iter().position(|x| x.hash == s.hash && x.len == s.len).and_then(|i| l.at(i)) else { return false };
    let mut bytes = vec![0; s.len as usize];
    let half = to.with_extension("half");
    f.seek(SeekFrom::Start(at)).is_ok()
        && f.read_exact(&mut bytes).is_ok()
        && s.holds(&bytes)
        && fs::write(&half, bytes).is_ok()
        && fs::rename(half, to).is_ok()
}

async fn call(link: &Link, d: DeviceId, a: Ask) -> Result<Answer, Why> {
    match link.call(d, AVATAR, &ask(&a)).await {
        Ok(Reply::Ok(b)) => match answered(&b) {
            Read::Of(a) => Ok(a),
            Read::Format(n) if n < orbiters_character::packed::FORMAT => Err(Why::UpdateThere),
            Read::Format(_) => Err(Why::UpdateHere),
            Read::Broken => Err(Why::Broken),
        },
        Ok(Reply::Ignored | Reply::Version(_)) => Err(Why::UpdateThere),
        Ok(Reply::Busy) => Ok(Answer::Later),
        _ => Err(Why::Stopped),
    }
}
