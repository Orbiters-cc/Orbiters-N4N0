//! The avatar's body shapes, set by hand on Home ("Customize", batch 1317). Those of the project are read on a worker while somebody looks at
//! them (`orbiters_projects::character::shapes`), and let go of when they no longer do. A slider that moves is shown by the graphics card
//! alone, in the avatar that stands there (`orbiters_character::stage::bend`); at rest nothing of it is worked out any more.
//!
//! One shape at a time is worked on: what it does depends on how much of the others is on, and nothing else changes meanwhile.
use super::view::View;
use super::Stop;
use crate::gpu::Handles;
use orbiters_character::stage::bend::{Bendable, Bent, No};
use orbiters_projects::character::{Limits, Shapes};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

/// Has them read: of the avatar whose sliders are looked at.
pub(super) type Read = Box<dyn FnOnce(Arc<AtomicBool>) -> anyhow::Result<Shapes> + Send>;

/// One slider: a shape by its name, in every part that has one of that name of which as much is on in the game.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    /// The parts it is of, where another slider has the same name.
    pub of: Option<String>,
    /// How much of it is on in the game, 0 to 1.
    pub own: f32,
    /// The places among all that were read.
    pub(crate) all: Vec<usize>,
}

/// What there is to show.
pub enum Shown<'a> {
    /// Nobody looks at them.
    Closed,
    Reading,
    /// There is no project of this avatar here.
    Nowhere,
    Failed,
    There(&'a [Row]),
}

/// What a worker is to make of a row: what so much of it does, with so much of all the others on.
struct Ask {
    row: usize,
    came: u32,
    /// By the place among all that were read.
    on: Vec<f32>,
    at: f32,
    /// Each of the row's, and the mesh it moves in the avatar that stands there.
    of: Vec<(usize, usize)>,
    bendable: Bendable,
    gpu: Handles,
}

struct Done {
    row: usize,
    came: u32,
    at: f32,
    bent: Result<Vec<Bent>, No>,
}

enum Said {
    Rows(Vec<Row>, Vec<(String, String, f32)>),
    Failed,
    Done(Done),
}

struct Work {
    ask: Sender<Ask>,
    said: Receiver<Said>,
    _stop: Stop,
}

/// A row on the graphics card.
pub(super) struct Now {
    pub(super) row: usize,
    came: u32,
    /// So much of it is right to the last corner; more or less of it nearly so.
    pub(super) at: f32,
    bent: Vec<Bent>,
}

#[derive(Default)]
enum Is {
    #[default]
    Closed,
    Reading,
    Nowhere,
    Failed,
    There,
}

#[derive(Default)]
pub(super) struct Sliders {
    is: Is,
    /// Of which avatar they are.
    of: String,
    work: Option<Work>,
    rows: Vec<Row>,
    /// Each that was read: its part, its name, and how much of it is on in the game.
    all: Vec<(String, String, f32)>,
    /// How much of each is on the avatar that stands there, and which one that is.
    pub(super) on: Vec<f32>,
    came: Option<u32>,
    pub(super) now: Option<Now>,
    pub(super) asked: bool,
    /// The slider somebody holds.
    held: Option<usize>,
    /// The graphics card does not do it: the avatar is made anew once a slider is let go of.
    pub(super) refused: bool,
    /// That is so for the avatar that stands there alone: the next one is of the mesh that was read.
    of_it_alone: bool,
    /// Something may be to be done: at rest nothing is looked at.
    pub(super) stirs: bool,
    /// The files they were read from, in one number ([`super::From::files`]).
    files: Option<u64>,
    /// Set up by the screenshot review.
    staged: bool,
}

impl Sliders {
    pub fn is_open(&self) -> bool {
        !matches!(self.is, Is::Closed)
    }

    /// They are this avatar's, as it is saved now. (Not known at the time, or now: they may be.)
    pub fn are_of(&self, avatar: &str, files: Option<u64>) -> bool {
        self.staged || (self.is_open() && self.of == avatar && (self.files == files || self.files.is_none() || files.is_none()))
    }

    /// Somebody holds this one's slider, or none.
    pub fn hold(&mut self, row: Option<usize>) {
        self.stirs |= self.held != row;
        self.held = row;
    }
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }
    /// Another value is wanted of one.
    pub fn stir(&mut self) {
        self.stirs = true;
    }

    /// The part and the name of each shape a row moves.
    pub fn moves<'a>(&'a self, row: &'a Row) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        row.all.iter().filter_map(|i| self.all.get(*i)).map(|(part, name, _)| (part.as_str(), name.as_str()))
    }

    pub fn shown(&self) -> Shown<'_> {
        match self.is {
            Is::Closed => Shown::Closed,
            Is::Reading if self.rows.is_empty() => Shown::Reading,
            Is::Reading => Shown::There(&self.rows),
            Is::Nowhere => Shown::Nowhere,
            Is::Failed => Shown::Failed,
            Is::There => Shown::There(&self.rows),
        }
    }

    pub fn is_refused(&self) -> bool {
        self.refused
    }

    /// They are looked at from now on. `read`: none, where there is no project of the avatar.
    pub fn open(&mut self, ctx: &egui::Context, of: &str, files: Option<u64>, read: Option<Read>) {
        // (Something else of it was set meanwhile: those that are there stay where they are until they were read again.)
        let before = std::mem::take(self);
        *self = Self { of: of.into(), files, is: Is::Nowhere, ..Self::default() };
        let Some(read) = read else { return };
        if before.of == of {
            (self.rows, self.all, self.held) = (before.rows, before.all, before.held);
        }
        let ((ask, asks), (says, said)) = (channel(), channel());
        let (cancel, wake) = (Arc::new(AtomicBool::new(false)), ctx.clone());
        let stop = Stop(cancel.clone());
        let began = Instant::now();
        let started = orbiters_core::threads::start("home-character-shapes", move || works(read, &asks, &says, &cancel, &wake, began));
        self.is = if started { Is::Reading } else { Is::Failed };
        self.work = started.then_some(Work { ask, said, _stop: stop });
    }

    /// Nobody looks at them any more: all that was read of them goes.
    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// Once a frame, before the avatar is drawn: what was made is put on it, and what is to be made next is asked for. `wants`: how much of
    /// one the person wants (of its part, by its name), `stands`: how much of it the one that stands there was made with; none: as in the
    /// game. `mesh`: which of the avatar's meshes a part is.
    pub fn turn(&mut self, view: &mut View, wants: &dyn Fn(&str, &str) -> Option<f32>, stands: &dyn Fn(&str, &str) -> Option<f32>, mesh: &dyn Fn(&str) -> Option<usize>) {
        let Some(work) = &self.work else { return };
        let mut fresh = false;
        self.stirs |= self.came.is_some_and(|c| c != view.came());
        for said in work.said.try_iter() {
            self.stirs = true;
            match said {
                Said::Rows(rows, all) => {
                    let held = self.held.and_then(|h| self.rows.get(h)).and_then(|h| rows.iter().position(|r| r.name == h.name && r.of == h.of));
                    (self.is, self.rows, self.all, self.came, self.held) = (Is::There, rows, all, None, held);
                }
                Said::Failed => self.is = Is::Failed,
                Said::Done(d) => {
                    self.asked = false;
                    if Some(d.came) == self.came && d.came == view.came() {
                        self.refused |= d.bent.is_err();
                        self.of_it_alone |= matches!(d.bent, Err(No::Another));
                        self.now = d.bent.ok().map(|bent| Now { row: d.row, came: d.came, at: d.at, bent });
                        fresh = true;
                    }
                }
            }
        }
        if !matches!(self.is, Is::There) || !std::mem::take(&mut self.stirs) {
            return;
        }
        if self.came != Some(view.came()) {
            // (Another one stands there, as it was read.)
            self.on = self.all.iter().map(|(part, name, own)| stands(part, name).unwrap_or(*own)).collect();
            (self.came, self.now) = (Some(view.came()), None);
            self.refused &= !std::mem::take(&mut self.of_it_alone);
        }
        let wanted = |r: &Row| r.all.first().and_then(|i| self.all.get(*i)).and_then(|(part, name, _)| wants(part, name)).unwrap_or(r.own);
        if let Some(n) = self.now.as_ref().filter(|n| n.came == view.came()) {
            let to = wanted(&self.rows[n.row]);
            if fresh || self.rows[n.row].all.iter().any(|i| self.on[*i] != to) {
                if view.bend(&n.bent, to, fresh) {
                    self.rows[n.row].all.iter().for_each(|i| self.on[*i] = to);
                } else {
                    self.refused = true;
                }
            }
        }
        if self.asked || self.refused {
            return;
        }
        let other = |r: usize| self.rows[r].all.iter().any(|i| self.on[*i] != wanted(&self.rows[r]));
        let now = self.now.as_ref().map(|n| n.row);
        let next = self.held.filter(|r| *r < self.rows.len() && other(*r)).or_else(|| (0..self.rows.len()).find(|r| other(*r)));
        // (Let go of: what is there by now is made right to the last corner.)
        let exact = || self.now.as_ref().filter(|n| self.held != Some(n.row)).map(|n| (n.row, n.at)).filter(|(r, at)| ![*at, 0.0].contains(&wanted(&self.rows[*r]))).map(|n| n.0);
        let Some(row) = next.or_else(exact) else { return };
        // (Nothing stands there yet, or an old one: looked at again when it does.)
        let (Some(came), Some(can)) = (self.came, view.bendable()) else {
            self.stirs = true;
            return;
        };
        let Some((bendable, gpu)) = can else {
            self.refused = true;
            return;
        };
        let to = wanted(&self.rows[row]);
        let at = if self.held == Some(row) || to == 0.0 { 1.0 } else { to };
        let of = self.rows[row].all.iter().filter_map(|i| Some((*i, mesh(&self.all[*i].0)?))).collect();
        self.asked = work.ask.send(Ask { row, came, on: self.on.clone(), at, of, bendable, gpu }).is_ok();
        // (What one does is made for the others as they are: none of them moves until this one is there.)
        if now != Some(row) {
            self.now = None;
        }
    }

    /// These, whoever wears what (the screenshot review): each by its name, its part where another has that name, and how much of it is on
    /// in the game. None: they are being read.
    pub fn stage(&mut self, rows: Option<Vec<(String, Option<String>, f32)>>) {
        *self = Self { staged: true, is: if rows.is_some() { Is::There } else { Is::Reading }, ..Self::default() };
        for (i, (name, of, own)) in rows.into_iter().flatten().enumerate() {
            self.all.push((of.clone().unwrap_or_default(), name.clone(), own));
            self.rows.push(Row { name, of, own, all: vec![i] });
        }
    }
    pub fn stage_nowhere(&mut self) {
        *self = Self { staged: true, is: Is::Nowhere, ..Self::default() };
    }
}

/// The rows of what was read: those of one name of which as much is on belong together, a body's and that of the clothes over it.
fn rows(all: &Shapes) -> Vec<Row> {
    let mut rows: Vec<Row> = vec![];
    for (i, s) in all.list.iter().enumerate() {
        match rows.iter_mut().find(|r| r.name == s.name && r.own == s.own && r.all.iter().all(|k| all.list[*k].part != s.part)) {
            Some(r) => r.all.push(i),
            None => rows.push(Row { name: s.name.clone(), of: None, own: s.own, all: vec![i] }),
        }
    }
    let mut named = std::collections::HashMap::<String, usize>::new();
    rows.iter().for_each(|r| *named.entry(r.name.clone()).or_default() += 1);
    for r in rows.iter_mut().filter(|r| named[&r.name] > 1) {
        r.of = r.all.first().map(|i| all.list[*i].part.clone());
    }
    rows.sort_by_cached_key(|r| (r.name.to_lowercase(), r.of.clone()));
    rows
}

fn works(read: Read, asks: &Receiver<Ask>, says: &Sender<Said>, stop: &Arc<AtomicBool>, wake: &egui::Context, began: Instant) {
    let gone = || stop.load(Ordering::Relaxed);
    let all = match read(stop.clone()) {
        Ok(all) => all,
        Err(_) if gone() => return,
        Err(e) => {
            log_info!("home character: its shapes could not be read: {why:#}", why = orbiters_core::app_log::readable(e)); // i18n: not shown (the log)
            let _ = says.send(Said::Failed);
            return wake.request_repaint();
        }
    };
    let rows = rows(&all);
    log_info!("home character: {n} shapes of it can be set, read in {ms} ms", n = rows.len(), ms = began.elapsed().as_millis()); // i18n: not shown (the log)
    let of = all.list.iter().map(|s| (s.part.clone(), s.name.clone(), s.own)).collect();
    if says.send(Said::Rows(rows, of)).is_err() {
        return;
    }
    wake.request_repaint();
    let limits = Limits { cancel: Some(stop.clone()), background: true, ..Limits::new(super::READS_FOR) };
    while let Ok(ask) = asks.recv() {
        let Ask { row, came, on, at, of, bendable, gpu } = ask;
        let mut bent = Ok(vec![]);
        for (i, mesh) in of {
            let Ok(moves) = all.moves(i, &|k| on.get(k).copied().unwrap_or(0.0), at, &limits) else { return };
            // (One that moves nothing is as good as on.)
            if moves.is_empty() {
                continue;
            }
            let Some(m) = all.mesh_of(i) else { continue };
            bent = bent.and_then(|mut made: Vec<Bent>| {
                made.push(bendable.bent(&gpu.device, &gpu.queue, mesh, m, &moves)?);
                Ok(made)
            });
        }
        let bent = bent.inspect_err(|no: &No| log_info!("home character: its shapes do not move by hand: {why}", why = orbiters_core::app_log::Word(no.why()))); // i18n: not shown (the log)
        if gone() || says.send(Said::Done(Done { row, came, at, bent })).is_err() {
            return;
        }
        wake.request_repaint();
    }
}
