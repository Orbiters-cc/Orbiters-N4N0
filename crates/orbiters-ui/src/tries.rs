//! What the window is drawn with (its pipelines) may be refused: the shaders' compiler has no memory left (`E_OUTOFMEMORY`, right after a start of
//! the computer; production 60387, 60440, 60455). A pass that uses one refused pipeline is refused whole, and with it every command recorded
//! beside it: the window's frame was thrown away, each one, until the window was started again.
//!
//! So whatever draws into the window's own frame is made here ([`make`]). Refused, it is not kept: that part of the window is drawn in its plain
//! way, as where the effect is off, and it is asked for again on a thread of its own after a pause that grows ([`look`]). Once it is there, the
//! part looks as it always does. What was refused for another reason than memory stays plain.
//!
//! On a Mac such a part stays plain until the next start: how Metal says that memory is short is not known to us, so it is taken for another reason.

use egui::Context;
use egui_wgpu::{CallbackResources, wgpu};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Why the GPU, or its shaders' compiler, would not make something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// Memory was short: it may be made later.
    pub short: bool,
    /// The system's code for it (`0x8007000E`), where one was said.
    pub code: Option<u32>,
    /// What was said, in the driver's own words (a developer's console).
    pub said: String,
    /// The window's log hears of it in another way.
    pub told: bool,
}

impl Refusal {
    fn of(e: &wgpu::Error) -> Self {
        let r = Self::from_words(e.to_string());
        Self { short: r.short || matches!(e, wgpu::Error::OutOfMemory { .. }), ..r }
    }

    /// From what was said of it alone.
    pub(crate) fn from_words(said: String) -> Self {
        let code = code_in(&said);
        let words = said.to_ascii_lowercase();
        // (The compiler's words are in the language of the system: the code tells.)
        let short = code == Some(E_OUTOFMEMORY) || ["out of memory", "outofmemory", "not enough memory"].iter().any(|w| words.contains(w)); // i18n: not shown (matched)
        #[cfg(test)]
        let short = short || seam::spoilt();
        Self { short, code, said, told: false }
    }

    /// No thread was to be had to make it on: that is no memory either.
    fn no_thread(e: &std::io::Error) -> Self {
        Self { short: true, code: None, said: e.to_string(), told: false }
    }
}

const E_OUTOFMEMORY: u32 = 0x8007_000E;

/// The first `0x` and eight digits in it.
fn code_in(said: &str) -> Option<u32> {
    said.match_indices("0x").find_map(|(at, _)| u32::from_str_radix(said.get(at + 2..at + 10)?, 16).ok())
}

/// What `make` makes, unless the GPU refused any of it: then none of it is to be used.
pub fn make<T>(device: &wgpu::Device, make: impl FnOnce() -> T) -> Result<T, Refusal> {
    #[cfg(test)]
    seam::asked();
    let scopes = [wgpu::ErrorFilter::Validation, wgpu::ErrorFilter::OutOfMemory, wgpu::ErrorFilter::Internal].map(|f| device.push_error_scope(f));
    let made = make();
    // (The innermost first. wgpu notes an error in its scope as it happens: the answers are there, nothing is waited for.)
    let refused: Vec<Refusal> = scopes.into_iter().rev().filter_map(|s| pollster::block_on(s.pop())).map(|e| Refusal::of(&e)).collect();
    match refused.iter().find(|r| r.short).or(refused.first()) {
        Some(r) => Err(r.clone()),
        None => Ok(made),
    }
}

/// Puts what was made where it is looked for.
pub(crate) type Put = Box<dyn FnOnce(&mut CallbackResources) + Send + Sync>;

/// Nothing to put anywhere: it is there already.
pub(crate) fn done() -> Put {
    Box::new(|_| {})
}

type Again = Arc<dyn Fn() -> Result<Put, Refusal> + Send + Sync>;
type Answer = Arc<Mutex<Option<Result<Put, Refusal>>>>;

/// What became of a part of the window, for its log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// It is drawn plain from now on. `short`: until memory is there again.
    Refused { what: &'static str, short: bool, code: Option<u32> },
    /// The same, asked for again: for the how manieth time, and in how long it is the next time.
    Still { what: &'static str, times: u32, next: Duration },
    /// It is there after all.
    Back { what: &'static str, times: u32 },
}

struct Waiting {
    what: &'static str,
    again: Again,
    /// How many times it was asked for again.
    times: u32,
    at: Instant,
    /// It is being made.
    coming: Option<Answer>,
}

#[derive(Default)]
struct All {
    waiting: Vec<Waiting>,
    /// Refused for good.
    gone: Vec<&'static str>,
    news: Vec<News>,
    /// Whose window it is, once it was looked at.
    ctx: Option<Context>,
    /// Off screen, where every frame is kept: made again in the frame that is due.
    at_once: bool,
}

/// What a renderer was refused and asks for again (in its callback resources, and in the context's memory).
#[derive(Clone, Default)]
pub(crate) struct Tries(Arc<Mutex<All>>);

/// The first pause, and the longest.
const PAUSE: Duration = Duration::from_secs(5);
const LONGEST: Duration = Duration::from_secs(300);

fn pause(times: u32) -> Duration {
    (PAUSE * (1 << times.min(6))).min(LONGEST)
}

fn now() -> Instant {
    #[cfg(test)]
    return Instant::now() + seam::later();
    #[cfg(not(test))]
    Instant::now()
}

impl Tries {
    /// The renderer's.
    pub fn of(resources: &mut CallbackResources) -> Self {
        resources.entry::<Self>().or_insert_with(Self::default).clone()
    }

    fn all(&self) -> MutexGuard<'_, All> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `what` was refused: it is asked for with `again` after a pause (never, where memory was not the reason).
    pub fn put_off(&self, what: &'static str, refusal: Refusal, again: impl Fn() -> Result<Put, Refusal> + Send + Sync + 'static) {
        let mut all = self.all();
        if refusal.short {
            all.waiting.push(Waiting { what, again: Arc::new(again), times: 0, at: now() + pause(0), coming: None });
        } else {
            all.gone.push(what);
        }
        if !refusal.told {
            all.news.push(News::Refused { what, short: refusal.short, code: refusal.code });
        }
        let ctx = all.ctx.clone();
        drop(all);
        // (Its plain way is drawn in the next frame.)
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    }

    /// Makes `what` for the first time, on a thread called `thread` (here where `at_once`), then `woken`; put off where it is refused. False where
    /// there was no thread to be had: put off as well.
    pub fn start(&self, what: &'static str, thread: &str, at_once: bool, make: impl Fn() -> Result<Put, Refusal> + Send + Sync + 'static, woken: impl FnOnce() + Send + 'static) -> bool {
        let make = Arc::new(make);
        let (tries, first) = (self.clone(), make.clone());
        let work = move || {
            if let Err(refusal) = first() {
                tries.put_off(what, refusal, move || first());
            }
            woken();
        };
        if at_once {
            work();
            return true;
        }
        let Err(e) = std::thread::Builder::new().name(thread.into()).spawn(work) else { return true };
        self.put_off(what, Refusal::no_thread(&e), move || make());
        false
    }

    /// Whether `what` is to be drawn plain: it was refused, and is not there yet.
    pub fn waits(&self, what: &str) -> bool {
        let all = self.all();
        all.waiting.iter().any(|w| w.what == what) || all.gone.iter().any(|g| *g == what)
    }

    /// `make`'s answer now, put where it belongs; put off where it was refused.
    pub fn first(resources: &mut CallbackResources, what: &'static str, make: impl Fn() -> Result<Put, Refusal> + Send + Sync + 'static) {
        match make() {
            Ok(put) => put(resources),
            Err(refusal) => Self::of(resources).put_off(what, refusal, make),
        }
    }
}

/// `T` of a renderer's resources, made there the first time it is asked for. None while it is refused.
pub fn there<'a, T: Send + Sync + 'static>(device: &wgpu::Device, resources: &'a mut CallbackResources, what: &'static str, new: impl Fn(&wgpu::Device) -> T + Send + Sync + 'static) -> Option<&'a T> {
    if resources.get::<T>().is_none() && !Tries::of(resources).waits(what) {
        put(device, resources, what, new);
    }
    resources.get::<T>()
}

/// Makes `T` for a renderer's resources; where it is refused there is none until it is not.
pub(crate) fn put<T: Send + Sync + 'static>(device: &wgpu::Device, resources: &mut CallbackResources, what: &'static str, new: impl Fn(&wgpu::Device) -> T + Send + Sync + 'static) {
    let device = device.clone();
    Tries::first(resources, what, move || {
        let made = make(&device, || new(&device))?;
        Ok(Box::new(move |r: &mut CallbackResources| drop(r.insert(made))))
    });
}

/// For what is drawn on its own beside the window's frame and keeps its refused pipelines itself: `why` it was refused is said, and `again` asks
/// for them after the same pauses, on the same thread. To call once for a refusal that is new.
pub fn wait_for(textures: &crate::blur::Textures, what: &'static str, why: &wgpu::Error, again: impl Fn() -> Result<(), wgpu::Error> + Send + Sync + 'static) {
    let tries = Tries::of(&mut textures.write().callback_resources);
    tries.put_off(what, Refusal::of(why), move || again().map(|()| done()).map_err(|e| Refusal::of(&e)));
}

/// Every frame is kept (pictures, the bench).
pub(crate) fn at_once(resources: &mut CallbackResources) {
    Tries::of(resources).all().at_once = true;
}

fn id() -> egui::Id {
    egui::Id::unique("orbiters-tries")
}

/// Whether `what` is to be drawn plain in this context's window ([`look`] is called for it).
pub(crate) fn plain(ctx: &Context, what: &str) -> bool {
    ctx.data(|d| d.get_temp::<Tries>(id())).is_some_and(|t| t.waits(what))
}

/// To call once each frame, before anything of it is drawn: asks again for what is due, takes what has come, and says what became of it.
pub fn look(ctx: &Context, textures: &crate::blur::Textures) -> Vec<News> {
    // (Whoever draws or makes something meanwhile is held up by writing only: each frame, it is read.)
    let known = {
        let renderer = textures.read();
        renderer.callback_resources.get::<Tries>().cloned().filter(|_| !renderer.has_mono_news())
    };
    let (tries, mono) = known.map_or_else(
        || {
            let mut renderer = textures.write();
            (Tries::of(&mut renderer.callback_resources), renderer.take_mono_news(|e| Refusal::of(e).short))
        },
        |tries| (tries, None),
    );
    let new = tries.all().ctx.as_ref() != Some(ctx);
    if new {
        let ctx = ctx.clone();
        textures.write().on_mono_news(move || ctx.request_repaint());
    }
    let mut all = tries.all();
    if new {
        all.ctx = Some(ctx.clone());
        ctx.data_mut(|d| d.insert_temp(id(), tries.clone()));
    }
    // (It asks again by itself, in the frame that is due.)
    if let Some(n) = mono {
        let what = "one colour"; // i18n: not shown (the log)
        let refusal = n.error.map(|e| Refusal::of(&e));
        if refusal.as_ref().is_some_and(|r| r.short) {
            ctx.request_repaint_after(n.next);
        }
        all.news.push(match refusal {
            None => News::Back { what, times: n.times },
            Some(r) if r.short && n.times > 0 => News::Still { what, times: n.times, next: n.next },
            Some(r) => News::Refused { what, short: r.short, code: r.code },
        });
    }
    let mut puts = Vec::new();
    if !all.waiting.is_empty() {
        let (now, at_once) = (now(), all.at_once);
        let All { waiting, gone, news, .. } = &mut *all;
        // (One at a time: where memory is short, many compilers side by side would each take of it.)
        let mut busy = waiting.iter().any(|w| w.coming.is_some());
        waiting.retain_mut(|w| {
            if !busy && now >= w.at {
                w.coming = Some(ask(w.again.clone(), at_once, ctx));
                busy = true;
            }
            let Some(answer) = w.coming.as_ref().and_then(|c| c.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()) else { return true };
            w.coming = None;
            busy = false;
            w.times += 1;
            match answer {
                Ok(put) => {
                    puts.push(put);
                    news.push(News::Back { what: w.what, times: w.times });
                    false
                }
                Err(refusal) if refusal.short => {
                    let next = pause(w.times);
                    w.at = now + next;
                    news.push(News::Still { what: w.what, times: w.times, next });
                    true
                }
                Err(refusal) => {
                    gone.push(w.what);
                    if !refusal.told {
                        news.push(News::Refused { what: w.what, short: false, code: refusal.code });
                    }
                    false
                }
            }
        });
        // (A window nothing moves in draws no frame by itself. The one in the making asks for one when it is done.)
        if let Some(at) = waiting.iter().filter(|_| !busy).map(|w| w.at).min() {
            ctx.request_repaint_after(at.saturating_duration_since(now));
        }
    }
    let news = std::mem::take(&mut all.news);
    drop(all);
    if !puts.is_empty() {
        let mut renderer = textures.write();
        puts.into_iter().for_each(|put| put(&mut renderer.callback_resources));
        drop(renderer);
        ctx.request_repaint();
    }
    news
}

/// Asks once more, on a thread of its own.
fn ask(again: Again, at_once: bool, ctx: &Context) -> Answer {
    let answer = Answer::default();
    let leaves = Leaves { to: answer.clone(), ctx: ctx.clone() };
    let work = move || {
        let made = again();
        leaves.answer(made);
    };
    if at_once {
        work();
    } else {
        // (No thread to be had is no memory either: `leaves` says so.)
        let _ = std::thread::Builder::new().name("orbiters-again".into()).spawn(work);
    }
    answer
}

/// Leaves an answer in every case, and has a frame take it: a retry that panicked, or never began, would hold up all the others for as long as
/// the window lives. It counts as short of memory, and is asked for again.
struct Leaves {
    to: Answer,
    ctx: Context,
}

impl Leaves {
    fn answer(&self, made: Result<Put, Refusal>) {
        self.to.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert(made);
    }
}

impl Drop for Leaves {
    fn drop(&mut self) {
        self.answer(Err(Refusal { short: true, code: None, said: String::new(), told: false }));
        self.ctx.request_repaint();
    }
}

/// A shader's text as it is compiled.
pub(crate) fn text(source: String) -> wgpu::ShaderSource<'static> {
    #[cfg(test)]
    let source = seam::spoil(source);
    wgpu::ShaderSource::Wgsl(source.into())
}

/// For the tests, on their own thread: shaders that cannot be compiled, a clock that is ahead, and how often something was made.
#[cfg(test)]
pub(crate) mod seam {
    use std::cell::Cell;
    use std::time::Duration;

    thread_local! {
        static SPOILT: Cell<Option<&str>> = const { Cell::new(None) };
        static LATER: Cell<Duration> = const { Cell::new(Duration::ZERO) };
        static ASKED: Cell<u32> = const { Cell::new(0) };
    }

    /// Every shader is refused from now on, as where memory is short; or none is.
    pub fn short(on: bool) {
        SPOILT.set(on.then_some(""));
    }
    /// Only those with `words` in their text are.
    pub fn short_for(words: &'static str) {
        SPOILT.set(Some(words));
    }
    pub fn spoilt() -> bool {
        SPOILT.get().is_some()
    }
    pub fn spoil(source: String) -> String {
        if SPOILT.get().is_some_and(|w| source.contains(w)) { source + "\nfn refused() -> nothing_of_this_name {}\n" } else { source }
    }
    pub fn pass(time: Duration) {
        LATER.set(LATER.get() + time);
    }
    pub fn later() -> Duration {
        LATER.get()
    }
    pub fn asked() {
        ASKED.set(ASKED.get() + 1);
    }
    /// How often something was asked for since the last call.
    pub fn count() -> u32 {
        ASKED.replace(0)
    }
}

#[cfg(test)]
#[path = "tries_tests.rs"]
mod tests;
