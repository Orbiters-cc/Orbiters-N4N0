//! The avatars that are ready for the headset: read and put on the graphics card by a thread of its own, so that one is put on from one picture to the
//! next. The one asked for comes first; then those they are likely to change to (the last ones worn, the pinned ones), while there is room for them.
//! One taken off is kept as well.
use super::card::{self, Card};
use super::face::Shapes;
use super::since;
use orbiters_character::format::Character;
use orbiters_character::measure::Missing;
use orbiters_character::parts::Looks;
use orbiters_character::rig::Rig;
use orbiters_character::stage::worn::Worn;
use orbiters_character::stage::Stage;
use orbiters_character::wear::{How, Wearer};
use orbiters_core::app_log::fault_of;
use orbiters_core::locks::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub type Load = Box<dyn FnOnce(Arc<AtomicBool>) -> anyhow::Result<(Arc<Character>, Looks)> + Send>;

/// At most so many wait to be put on, and take so much of the card.
const AT_MOST: usize = 4;
const BYTES: u64 = 400 << 20;
/// None is made ahead where the card has less than this left for everybody.
const LEFT: u64 = 1536 << 20;
/// Files of an avatar that has a stand-in are looked for this often.
const LOOKS_AGAIN: Duration = Duration::from_secs(5);
/// One that has waited for this long may be another by now.
const GOOD_FOR: Duration = Duration::from_secs(1800);

/// One is being read and put on the card now.
pub static AT_WORK: AtomicBool = AtomicBool::new(false);

/// An avatar on the card, and the body it has on the person.
pub struct Dress {
    pub avatar: String,
    pub card: Arc<Card>,
    pub worn: Worn,
    pub wearer: Wearer,
    pub rig: Arc<Rig>,
    /// How large its hips' bone is where it was not made as large as the person.
    pub rest: f32,
    /// What of its face can be told.
    pub shapes: Shapes,
    /// It is the plain figure that says there are no files of this avatar here.
    pub stands_in: bool,
    bytes: u64,
    made: Instant,
}

/// One that is being made; told to stop here.
struct Making {
    avatar: String,
    stop: Arc<AtomicBool>,
    urgent: Arc<AtomicBool>,
}

#[derive(Default)]
struct Inner {
    luid: Option<u64>,
    /// In the order they are wanted.
    wants: Vec<(String, Load)>,
    making: Option<Making>,
    /// The one worn last is the last.
    ready: Vec<Dress>,
    failed: Vec<(String, anyhow::Error)>,
    /// How else the one that is being made is had, should this way fail ([`Wardrobe::or_else`]).
    other_way: Option<(String, Load)>,
    /// What nobody needs any more: let go of by its thread, which may wait for the driver.
    gone: Vec<Dress>,
    /// The one worn, and the one they want to wear.
    out: Option<String>,
    first: String,
    /// The one worn is a stand-in for this one, whose files were looked for then.
    blank: Option<(String, Instant)>,
    works: bool,
    closed: bool,
}

#[derive(Default)]
pub struct Wardrobe {
    inner: Mutex<Inner>,
    bell: Condvar,
}

impl Wardrobe {
    pub fn new(luid: Option<u64>) -> Arc<Self> {
        let it = Self::default();
        it.inner.locked().luid = luid;
        Arc::new(it)
    }

    /// These are wanted, the first now. `how` they are had is asked for those that are not there yet, and whether a stand-in will do where there are no
    /// files: only for the one that is to be worn now, and only until it wears one.
    pub fn want(self: &Arc<Self>, avatars: &[&str], mut how: impl FnMut(&str, bool) -> Load) {
        let mut i = self.inner.locked();
        if i.closed {
            return;
        }
        i.first = avatars.first().map_or(String::new(), |a| a.to_string());
        // (An avatar can be made anew while another is worn: one that has waited for long is read once more.)
        let first = i.first.clone();
        let (stay, go) = std::mem::take(&mut i.ready).into_iter().partition(|d: &Dress| !d.card.lost() && (d.avatar == first || d.made.elapsed() < GOOD_FOR));
        i.ready = stay;
        i.gone.extend::<Vec<Dress>>(go);
        i.wants.retain(|w| avatars.contains(&w.0.as_str()));
        i.failed.retain(|f| avatars.contains(&f.0.as_str()) && !(f.0 == first && is_nowhere(&f.1)));
        let blank = i.blank.as_ref().is_some_and(|b| b.0 == first);
        if blank && i.blank.as_ref().is_some_and(|b| b.1.elapsed() > LOOKS_AGAIN) && i.making.is_none() && i.wants.is_empty() && i.ready.iter().all(|d| d.avatar != first) {
            i.blank = Some((first.clone(), Instant::now()));
            i.wants.push((first.clone(), how(&first, false)));
        }
        if let Some(m) = &i.making {
            if !avatars.contains(&m.avatar.as_str()) || (m.avatar != i.first && !i.has(&i.first)) {
                m.stop.store(true, Ordering::Relaxed);
            }
            // If they ask for the one already being prepared, finish it now without starting over.
            let now = m.avatar == i.first;
            if m.urgent.swap(now, Ordering::AcqRel) != now || m.stop.load(Ordering::Relaxed) {
                if let Some(card) = card::there() {
                    card.wake_wardrobe();
                }
            }
        }
        for a in avatars {
            let known = i.has(a) || i.making.as_ref().is_some_and(|m| m.avatar == *a && !m.stop.load(Ordering::Relaxed)) || i.wants.iter().any(|w| w.0 == *a) || i.failed.iter().any(|f| f.0 == *a);
            if !known {
                let load = how(a, *a == first);
                i.wants.push((a.to_string(), load));
            }
        }
        i.wants.sort_by_key(|w| avatars.iter().position(|a| *a == w.0));
        if !i.wants.is_empty() && !i.works {
            let it = self.clone();
            i.works = std::thread::Builder::new().name("worn-wardrobe".into()).spawn(move || it.work()).is_ok();
        }
        drop(i);
        self.bell.notify_all();
    }

    /// More is known of `avatar` than when it was asked for (the service has said which other computer has it): where the way it was asked for then
    /// failed, or fails still, it is had this way.
    pub fn or_else(&self, avatar: &str, load: Load) {
        let mut i = self.inner.locked();
        if let Some(k) = i.failed.iter().position(|f| f.0 == avatar) {
            i.failed.remove(k);
            i.wants.insert(0, (avatar.to_string(), load));
        } else if i.making.as_ref().is_some_and(|m| m.avatar == avatar) {
            i.other_way = Some((avatar.to_string(), load));
        }
        drop(i);
        self.bell.notify_all();
    }

    /// The one asked for, on the `card` it is to be drawn by: it is worn from now on. None: it is on its way. An error: it cannot be had.
    ///
    /// What was put on one device is unknown to every other: drawn there it ended the process's drawing (production 60535). One on another is let
    /// go of, for [`Self::want`] to have it made anew; where `card` is the one that is over, whoever draws by it ends as with one the driver took,
    /// and the next has both.
    pub fn take(&self, avatar: &str, card: &Arc<Card>) -> Option<anyhow::Result<Dress>> {
        let mut i = self.inner.locked();
        while let Some(k) = i.ready.iter().position(|d| d.avatar == avatar && !d.card.lost()) {
            if !Arc::ptr_eq(&i.ready[k].card, card) {
                if !card::there().is_some_and(|now| Arc::ptr_eq(&now, card)) {
                    return Some(Err(orbiters_core::app_log::fault(card::LOST, None, card::LOST)));
                }
                log_info!("worn avatar: one that was ready is on another device of the card, and is made anew"); // i18n: not shown (the log)
                let other = i.ready.remove(k);
                i.gone.push(other);
                self.bell.notify_all();
                continue;
            }
            let dress = i.ready.remove(k);
            i.out = Some(avatar.to_string());
            i.blank = dress.stands_in.then(|| (avatar.to_string(), Instant::now()));
            return Some(Ok(dress));
        }
        // (Made ahead, or before the service spoke, it was only not found: a stand-in is on its way, see [`Self::want`].)
        let k = i.failed.iter().position(|f| f.0 == avatar && !is_nowhere(&f.1))?;
        Some(Err(i.failed.remove(k).1))
    }

    /// The one that is worn.
    #[cfg(test)]
    pub fn wears(&self) -> Option<String> {
        self.inner.locked().out.clone()
    }

    /// Something changed, or so long has passed.
    pub fn wait(&self, long: Duration) {
        drop(self.bell.wait_timeout(self.inner.locked(), long));
    }

    /// Whoever drew the one that is worn fell over, and it with them: it counts as worn no more, or it would never be made again.
    pub fn lost_the_worn(&self) {
        let mut i = self.inner.locked();
        (i.out, i.blank) = (None, None);
        drop(i);
        self.bell.notify_all();
    }

    /// One that is worn no more: kept while there is room.
    pub fn give_back(&self, mut dress: Dress) {
        dress.worn.rests();
        let mut i = self.inner.locked();
        // (Not when its files came, and it is worn itself now.)
        if i.out.as_deref() == Some(dress.avatar.as_str()) && dress.stands_in == i.blank.is_some() {
            (i.out, i.blank) = (None, None);
        }
        if i.closed || !i.works || dress.card.lost() {
            let closed = std::mem::take(&mut i.gone);
            drop(i);
            let card = dress.card.clone();
            drop((dress, closed));
            let _ = card.device.poll(eframe::wgpu::PollType::Poll);
            return;
        }
        if dress.stands_in {
            i.gone.push(dress);
        } else {
            i.ready.push(dress);
            i.make_room(None);
        }
        drop(i);
        self.bell.notify_all();
    }

    /// The avatars are let go of, and none is made any more.
    pub fn close(&self) {
        let mut i = self.inner.locked();
        i.closed = true;
        i.wants.clear();
        if let Some(m) = &i.making {
            m.stop.store(true, Ordering::Relaxed);
        }
        let all = std::mem::take(&mut i.ready);
        i.gone.extend(all);
        drop(i);
        self.bell.notify_all();
    }

    fn work(&self) {
        loop {
            let (avatar, load, stop, luid, first, urgent) = {
                let mut i = self.inner.locked();
                loop {
                    // (What is on a card the driver took goes before anything is made: there is no other card until then.)
                    let (lost, stay) = std::mem::take(&mut i.ready).into_iter().partition::<Vec<Dress>, _>(|d| d.card.lost());
                    i.ready = stay;
                    let mut gone = std::mem::take(&mut i.gone);
                    gone.extend(lost);
                    if !gone.is_empty() {
                        drop(i);
                        let card = gone[0].card.clone();
                        drop(gone);
                        // (wgpu lets go of what it drew with when it is asked next.)
                        let _ = card.device.poll(eframe::wgpu::PollType::Poll);
                        i = self.inner.locked();
                        continue;
                    }
                    if i.closed {
                        i.works = false;
                        return;
                    }
                    if i.room_for_next() {
                        break;
                    }
                    i = self.bell.wait(i).unwrap_or_else(std::sync::PoisonError::into_inner);
                }
                let (avatar, load) = i.wants.remove(0);
                let first = avatar == i.first;
                let stop = Arc::new(AtomicBool::new(false));
                let urgent = Arc::new(AtomicBool::new(first));
                i.making = Some(Making { avatar: avatar.clone(), stop: stop.clone(), urgent: urgent.clone() });
                (avatar, load, stop, i.luid, first, urgent)
            };
            AT_WORK.store(true, Ordering::Relaxed);
            let made = dress(&avatar, load, luid, &stop, &urgent);
            AT_WORK.store(false, Ordering::Relaxed);
            let mut i = self.inner.locked();
            i.making = None;
            let other_way = i.other_way.take().filter(|o| o.0 == avatar);
            match made {
                Ok(Some((dress, took))) => {
                    since::mark(since::Mark::Avatar, std::time::SystemTime::now());
                    let (all, bytes) = (i.ready.len() + 1, i.bytes() + dress.bytes);
                    log_info!(
                        "worn avatar: one is ready for the headset after {all_of} ms (waited for: {first}): {read} reading, {card} waiting for the card's device, {stage} on it, {sent} sent there; {bytes} MB; {n} wait to be worn, {together} MB", // i18n: not shown (the log)
                        all_of = took[4].as_millis(),
                        first = first,
                        read = took[0].as_millis(),
                        card = took[1].as_millis(),
                        stage = took[2].as_millis(),
                        sent = took[3].as_millis(),
                        bytes = dress.bytes >> 20,
                        n = all,
                        together = bytes >> 20
                    );
                    if i.closed {
                        i.gone.push(dress);
                    } else {
                        // (In front: the one worn last stays longest.)
                        i.ready.insert(0, dress);
                        i.make_room(Some(&avatar));
                    }
                }
                Ok(None) => {}
                // (Told to stop it says so as well.)
                Err(_) if stop.load(Ordering::Relaxed) => {}
                // (Nothing is wrong with the avatar: asked for next, it is made on the next card.)
                Err(e) if card_s_fault(&e) => {}
                // (Its stand-in stays on.)
                Err(_) if i.blank.as_ref().is_some_and(|b| b.0 == avatar) => {}
                Err(e) => match other_way {
                    Some(other) => i.wants.insert(0, other),
                    None => i.failed.push((avatar, e)),
                },
            }
            drop(i);
            self.bell.notify_all();
        }
    }
}

impl Inner {
    fn has(&self, avatar: &str) -> bool {
        self.out.as_deref() == Some(avatar) || self.ready.iter().any(|d| d.avatar == avatar && !d.card.lost())
    }

    fn bytes(&self) -> u64 {
        self.ready.iter().map(|d| d.bytes).sum()
    }

    /// There is one to make: one that is waited for, or one more for which there is room.
    fn room_for_next(&self) -> bool {
        if self.wants.is_empty() {
            return false;
        }
        // (The one they wait for has room, whatever goes for it.)
        self.wants[0].0 == self.first || (self.ready.len() < AT_MOST && self.bytes() < BYTES && card::there().is_none_or(|c| left(&c)))
    }

    /// Lets go of the ones worn longest ago until there is room, but never of `but`.
    fn make_room(&mut self, but: Option<&str>) {
        while self.ready.len() > AT_MOST || self.bytes() > BYTES {
            let Some(k) = (0..self.ready.len()).find(|k| but != Some(self.ready[*k].avatar.as_str())).filter(|_| self.ready.len() > 1) else { return };
            let gone = self.ready.remove(k);
            self.gone.push(gone);
        }
    }
}

/// The card has room for more than what is worn: a game needs it more.
fn left(card: &Card) -> bool {
    use windows::Win32::Graphics::Dxgi::{DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO};
    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
    // SAFETY: a read-only query of the adapter's DXGI object, into a valid out parameter.
    unsafe { card.adapter.as_hal::<eframe::wgpu::hal::api::Dx12>().and_then(|a| a.as_raw().QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).ok()) };
    info.Budget.saturating_sub(info.CurrentUsage) > LEFT
}

/// Stay responsive to cancellation even when the previous batch is still behind a delayed frame.
fn finished(card: &Card, sent: eframe::wgpu::SubmissionIndex, stop: &AtomicBool) -> bool {
    use eframe::wgpu::{PollError, PollType};
    let began = Instant::now();
    while !stop.load(Ordering::Relaxed) && !card.lost() {
        match card.device.poll(PollType::Wait { submission_index: Some(sent.clone()), timeout: Some(Duration::from_millis(10)) }) {
            Ok(_) => return !card.lost(),
            Err(PollError::Timeout) if began.elapsed() < Duration::from_secs(20) => {}
            Err(_) => break,
        }
    }
    false
}

/// Reads the avatar and puts it on the card. What took how long: reading, the card's device, on it, sent, all. None: not wanted any more.
fn dress(avatar: &str, load: Load, luid: Option<u64>, stop: &Arc<AtomicBool>, urgent: &AtomicBool) -> anyhow::Result<Option<(Dress, [Duration; 5])>> {
    let began = Instant::now();
    let gone = || stop.load(Ordering::Relaxed);
    card::ahead(luid);
    // (The projects' reader has its own word for stopping.)
    let (character, looks) = load(stop.clone())?;
    let read = began.elapsed();
    if gone() {
        return Ok(None);
    }
    let card = card::of(luid)?;
    let opened = began.elapsed();
    let mut last: Option<eframe::wgpu::SubmissionIndex> = None;
    let made = Stage::ahead(&card.device, card.programs.pipes(), &character, &gone, |commands, _bytes| {
        if gone() || card.lost() {
            return false;
        }
        // Even when the card stalls past the idle timeout, never stack speculative copies.
        if !urgent.load(Ordering::Acquire) && last.take().is_some_and(|sent| !finished(&card, sent, stop)) {
            return false;
        }
        card.before_upload(urgent, stop);
        if gone() || card.lost() {
            return false;
        }
        last = Some(card.queue.submit([commands]));
        true
    }).map_err(|e| if card.is_gone() { orbiters_core::app_log::fault(card::LOST, None, card::LOST) } else { lacks(e) })?;
    if gone() {
        return Ok(None);
    }
    let Some((stage, player)) = made else {
        return Err(orbiters_core::app_log::fault(card::LOST, None, card::LOST));
    };
    let (shapes, stands_in) = (Shapes::of(&character), orbiters_character::made_up::armature::is(&character));
    drop(character);
    let bytes = stage.bytes();
    let (rig, skel, chains, binds) = player.into_parts();
    let mut worn = Worn::by(&card.device, stage, card.programs.clone());
    worn.hide(looks.hidden);
    // (The mirror's too: it opens at once.)
    worn.ready(&card.device, false);
    worn.ready(&card.device, true);
    let staged = began.elapsed();
    // What it is made of is on its way now, and not with the first picture.
    let sent = last.unwrap_or_else(|| card.queue.submit([]));
    let completed = finished(&card, sent, stop);
    if gone() {
        return Ok(None);
    }
    if !completed {
        return Err(orbiters_core::app_log::fault(card::LOST, None, card::LOST));
    }
    let all = began.elapsed();
    let rest = skel.world[rig.hips].x_axis.length();
    let mut wearer = Wearer::new(rig.clone(), skel, chains, binds, How::default());
    wearer.hold_still(&looks.still);
    Ok(Some((Dress { avatar: avatar.to_string(), card, worn, wearer, rig, rest, shapes, stands_in, bytes, made: Instant::now() }, [read, opened - read, staged - opened, all - staged, all])))
}

/// It was read, and cannot be put on its feet: why, for the log too.
fn lacks(e: Missing) -> anyhow::Error {
    crate::home_character::lies(e);
    let what = match e {
        Missing::Hips => "it has no hips", // i18n: not shown (the log)
        Missing::Head => "it has no head", // i18n: not shown (the log)
        Missing::Arms => "it lacks an arm", // i18n: not shown (the log)
        Missing::Legs => "it lacks a leg", // i18n: not shown (the log)
        Missing::NotStanding(_) => "it does not stand on its feet", // i18n: not shown (the log)
        Missing::Mesh => "it has no mesh", // i18n: not shown (the log)
    };
    orbiters_core::app_log::fault(what, None, e)
}

/// Nothing is wrong with it: it has no files on this computer.
fn is_nowhere(e: &anyhow::Error) -> bool {
    fault_of(e).is_some_and(|f| f.what == crate::home_character::NOWHERE)
}

/// It could not be had because the driver took the card's device: not the avatar's fault.
pub fn card_s_fault(e: &anyhow::Error) -> bool {
    fault_of(e).is_some_and(|f| f.what == card::LOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The last worn avatar is asked for before the service is there. One that only another computer has cannot be read then: it is once that is known,
    /// whether the first try has failed by then or does so later, and never shown as one that cannot be had.
    #[test]
    fn an_avatar_not_found_before_the_service_spoke_is_looked_for_again() {
        // (The device is asked for with it.)
        let _alone = crate::overlay::floating::screen::stand_in::ONE_TEST.locked();
        let Ok(card) = card::of(None) else { return };
        let nowhere = || -> Load { Box::new(|_| Err(anyhow::anyhow!("no project of this computer has it"))) };
        for late in [false, true] {
            let w = Wardrobe::new(None);
            let (go, wait) = std::sync::mpsc::channel::<()>();
            let mut first: Option<Load> = Some(if late { Box::new(move |_| { let _ = wait.recv(); Err(anyhow::anyhow!("no project of this computer has it")) }) } else { nowhere() });
            w.want(&["theirs"], |_, _| first.take().unwrap());
            let until = Instant::now() + Duration::from_secs(20);
            while Instant::now() < until && !(if late { w.inner.locked().making.is_some() } else { !w.inner.locked().failed.is_empty() }) {
                std::thread::sleep(Duration::from_millis(1));
            }
            let (tell, told) = std::sync::mpsc::channel();
            w.or_else("theirs", Box::new(move |_| { let _ = tell.send(()); Err(anyhow::anyhow!("asked the other way")) }));
            drop(go);
            told.recv_timeout(Duration::from_secs(20)).expect("it is had the other way");
            let e = loop {
                match w.take("theirs", &card) {
                    Some(Err(e)) => break e.to_string(),
                    Some(Ok(_)) => panic!("there is none"),
                    None if Instant::now() < until => w.wait(Duration::from_millis(5)),
                    None => panic!("nothing was said"),
                }
            };
            assert_eq!(e, "asked the other way", "the first failure is nobody's any more (late: {late})");
            w.close();
        }
    }

    /// One without files here is a plain figure at once; its files are looked for again now and then, and it is worn itself as soon as they are there. The
    /// figure is kept for nobody.
    #[test]
    fn one_without_files_has_a_stand_in_until_they_are_there() {
        use orbiters_character::made_up::{character, Build};
        use orbiters_core::app_log::fault;
        let _alone = crate::overlay::floating::screen::stand_in::ONE_TEST.locked();
        let Ok(card) = card::of(None) else { return };
        let w = Wardrobe::new(None);
        let (there, tries) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(vec![])));
        let how = |id: &str, stands_in: bool| -> Load {
            let (there, tries, id) = (there.clone(), tries.clone(), id.to_string());
            Box::new(move |_| {
                tries.locked().push((id, stands_in));
                let nowhere = crate::home_character::NOWHERE;
                match (there.load(Ordering::Relaxed), stands_in) {
                    (true, _) => Ok((Arc::new(character(Build::HUMAN)), Looks::default())),
                    (_, true) => Ok((crate::home_character::stand_in::character(), Looks::default())),
                    _ => Err(fault(nowhere, None, nowhere)),
                }
            })
        };
        let until = |what: &str, is: &mut dyn FnMut() -> bool| {
            let since = Instant::now();
            while !is() {
                assert!(since.elapsed() < Duration::from_secs(30), "{what}");
                w.wait(Duration::from_millis(5));
            }
        };
        // Before the service spoke it is not found, which is nothing to say of it once it is asked for.
        let mut worn = None;
        w.want(&["theirs"], |id, _| how(id, false));
        until("it was tried", &mut || w.inner.locked().failed.len() == 1);
        assert!(w.take("theirs", &card).is_none());
        w.want(&["theirs"], how);
        until("a stand-in", &mut || {
            worn = w.take("theirs", &card);
            worn.is_some()
        });
        let Some(Ok(plain)) = worn.take() else { return w.close() };
        assert!(plain.stands_in && w.wears().as_deref() == Some("theirs"));
        // Not looked for again at once; later, and there is nothing still.
        let n = tries.locked().len();
        w.want(&["theirs"], how);
        assert!(w.inner.locked().wants.is_empty());
        let later = || w.inner.locked().blank.as_mut().unwrap().1 = Instant::now().checked_sub(LOOKS_AGAIN * 2).unwrap();
        later();
        w.want(&["theirs"], how);
        until("looked for again", &mut || tries.locked().len() == n + 1 && w.inner.locked().making.is_none());
        assert!(w.take("theirs", &card).is_none() && w.inner.locked().failed.is_empty());
        // Now there is.
        there.store(true, Ordering::Relaxed);
        later();
        w.want(&["theirs"], how);
        until("it itself", &mut || {
            worn = w.take("theirs", &card);
            worn.is_some()
        });
        let it = worn.take().unwrap().unwrap();
        w.give_back(plain);
        assert!(!it.stands_in && w.wears().as_deref() == Some("theirs") && w.inner.locked().ready.iter().all(|d| !d.stands_in) && w.inner.locked().blank.is_none());
        w.give_back(it);
        assert!(w.wears().is_none());
        w.close();
    }

    /// Production 60535: an avatar put on one device and drawn by another. It is never handed out for that: it is made anew on the one there is, and
    /// whoever still draws by the older one ends for the next to begin.
    #[test]
    fn one_on_another_device_is_made_anew_and_never_handed_out() {
        use orbiters_character::made_up::{character, Build};
        let _alone = crate::overlay::floating::screen::stand_in::ONE_TEST.locked();
        let Ok(old) = card::of(None) else { return };
        let w = Wardrobe::new(None);
        let read = Arc::new(Mutex::new(0));
        let ask = || {
            let read = read.clone();
            w.want(&["theirs"], |_, _| {
                let read = read.clone();
                Box::new(move |_| {
                    *read.locked() += 1;
                    Ok((Arc::new(character(Build::HUMAN)), Looks::default()))
                })
            })
        };
        let ready = |w: &Wardrobe| {
            let since = Instant::now();
            while w.inner.locked().ready.is_empty() {
                assert!(since.elapsed() < Duration::from_secs(30), "it is made");
                w.wait(Duration::from_millis(5));
            }
        };
        ask();
        ready(&w);
        let new = card::another().unwrap();
        // The one asking has the new one: what is on the old one is not for it, and is asked for again.
        assert!(w.take("theirs", &new).is_none() && w.inner.locked().ready.is_empty());
        ask();
        ready(&w);
        assert_eq!(*read.locked(), 2);
        // Whoever draws by the old one still has to end; the avatar waits for the next.
        let e = w.take("theirs", &old).unwrap().err().expect("not on the old one");
        assert!(card_s_fault(&e) && !old.lost() && w.inner.locked().ready.len() == 1);
        let it = w.take("theirs", &new).unwrap().unwrap();
        assert!(Arc::ptr_eq(&it.card, &new) && w.wears().as_deref() == Some("theirs"));
        // Whoever drew it falls over: it goes with them, and is made once more.
        drop(it);
        ask();
        assert!(w.inner.locked().wants.is_empty() && w.inner.locked().making.is_none(), "worn, as far as is known");
        w.lost_the_worn();
        ask();
        ready(&w);
        assert_eq!(*read.locked(), 3);
        w.close();
    }

    /// The driver takes the card under an avatar that is ready: it is no fault of the avatar's, and is made once more on the next card.
    #[test]
    fn one_on_a_card_the_driver_took_is_made_on_the_next() {
        use crate::gpu::testing;
        use orbiters_character::made_up::{character, Build};
        let _alone = crate::overlay::floating::screen::stand_in::ONE_TEST.locked();
        let _gpu = testing::lock();
        let Some((adapter, ..)) = testing::software() else { return };
        let luid = crate::overlay::worlds::render::adapter_luid(&adapter);
        drop(adapter);
        let w = Wardrobe::new(luid);
        let ready = |w: &Arc<Wardrobe>| {
            let since = Instant::now();
            loop {
                // (As the overlay does, now and then.)
                w.want(&["theirs"], |_, _| Box::new(|_| Ok((Arc::new(character(Build::HUMAN)), Looks::default()))));
                let i = w.inner.locked();
                assert!(i.failed.is_empty(), "{:?}", i.failed);
                if let Some(d) = i.ready.iter().find(|d| !d.card.lost()) {
                    return d.card.clone();
                }
                drop(i);
                assert!(since.elapsed() < Duration::from_secs(50), "it is made");
                w.wait(Duration::from_millis(20));
            }
        };
        let card = ready(&w);
        crate::gpu::take_away(&card.device);
        assert!(card.is_gone());
        drop(card);
        let next = ready(&w);
        assert!(!next.is_gone());
        assert!(w.take("theirs", &next).unwrap().is_ok());
        w.close();
        drop(next);
        card::let_go();
    }

    #[test]
    fn requesting_the_prefetch_finishes_it_without_loading_again() {
        let w = Wardrobe::new(None);
        let stop = Arc::new(AtomicBool::new(false));
        let urgent = Arc::new(AtomicBool::new(false));
        {
            let mut i = w.inner.locked();
            i.out = Some("worn".into());
            i.making = Some(Making { avatar: "next".into(), stop: stop.clone(), urgent: urgent.clone() });
        }
        w.want(&["next", "worn"], |_, _| panic!("already in progress"));
        assert!(urgent.load(Ordering::Acquire) && !stop.load(Ordering::Relaxed));
        w.want(&["worn", "next"], |_, _| panic!("both known"));
        assert!(!urgent.load(Ordering::Acquire) && !stop.load(Ordering::Relaxed));
        w.want(&["worn"], |_, _| panic!("still worn"));
        assert!(stop.load(Ordering::Relaxed));
    }
}
