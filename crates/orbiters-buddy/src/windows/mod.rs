//! The overlay: a clear window only as large as the avatar needs, which goes where it goes. It never takes the keyboard, is in no list
//! of windows, and lets every click through that is not on the avatar. It has nothing on the graphics card while it is not to be seen.
//!
//! While a game runs ([`Ask::Game`]) it stays on the taskbar and knows nothing of the windows, the keys and the pointer ([`desk::Call`]).
//! What is pressed on it still reaches it, through a window of its own that has the figure's shape ([`touch`]) and nothing to see.
mod alone;
pub mod desk;
pub mod icons;
mod lift;
pub mod places;
mod touch;
pub mod unseen;

use crate::SIZES;
use crate::buddy::{Buddy, FADES};
use crate::draw::{Blit, Card, Figure, Pace, Seen, extent, lit, shot};
use crate::world::{P, Place, Size, p};
use desk::{Desk, Full, wide};
use lift::Lift;
use orbiters_character::format::Character;
use orbiters_character::parts::Looks;
use places::{Means, Places};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};
use touch::Touch;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows_sys::Win32::System::RemoteDesktop::*;
use windows_sys::Win32::System::SystemServices::MK_LBUTTON;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "OrbitersN4N0Buddy";
/// Something was asked of it ([`Asker`]).
const ASKED: u32 = WM_APP + 1;
/// Not to be seen for so long, it gives the graphics card back.
const KEEPS_FOR: Duration = Duration::from_secs(4);
/// It comes out by itself where nobody says from where.
const WAITS_FOR: Duration = Duration::from_millis(2200);
/// Nobody took it over there: at the latest it goes after so long.
const TAKEN_BY: Duration = Duration::from_secs(4);
/// Told to rest where it is seen, it fades within so much; and comes back so, told otherwise meanwhile. Seconds.
const RESTS_IN: f32 = 0.45;
/// So often in a row the graphics card may go away under it.
const TRIES: u32 = 3;
/// While a game runs, Windows is asked this often whether something fills a display.
const ASKS_EVERY: Duration = Duration::from_secs(1);
/// At something of the person's, it looks this often whether that is still a moment for it.
const LETS_FOR: Duration = Duration::from_millis(1200);

/// Its place in the app's window: its feet on the desktop, how tall it is there, both in pixels, and whose window that is (0: not to
/// be looked at).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Door {
    pub at: P,
    pub tall: f32,
    pub process: u32,
}

/// What the person chose for it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Set {
    /// Which of [`SIZES`].
    pub size: usize,
    pub pushes: bool,
    pub jumps: bool,
    /// It puts windows and icons elsewhere now and then ([`crate::prank`]).
    pub teases: bool,
}

/// What it is told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// It was made ready ahead ([`How::ahead`]), and is wanted now.
    Called,
    /// Out of its place in the app's window; nowhere: from above. `waited`: the window shows it there, down in its crouch
    /// ([`crate::moves::lets_go`]) after so many seconds, until this one does ([`Says::Out`]).
    Out { from: Option<Door>, waited: Option<f32> },
    /// Back into it.
    Home,
    /// The window shows it in its place again ([`Says::Landed`]).
    Taken,
    /// Away at once: the app goes.
    Leave,
    /// Something runs that wants the computer for itself, or no more.
    Rest(bool),
    /// A game runs, or no more: only the taskbar is its ground meanwhile, and it looks at nothing else.
    Game(bool),
    /// Another avatar is worn, or it wears something else.
    Another,
    Set(Set),
    Stay(bool),
    PutBack,
}

/// What it says.
#[derive(Debug)]
pub enum Says {
    /// Everything of it is there: it can come out. How long it was read, and then made on the graphics card.
    Ready { read: Duration, made: Duration },
    /// It has yet to come out, and this keeps it from that; or no more.
    Held(Option<Held>),
    /// It is to be seen out here.
    Out,
    /// It stands in its place in the window ([`crate::moves::at_home`]), which may show it from here on.
    Landed,
    /// It is home: this one is no more to be seen.
    Home,
    /// Nothing is left to do: its window is hidden, and what it moved is back as far as that could be. What it has on the graphics card it has
    /// still: a process of its own ends here, and waits for no driver.
    Over,
    /// It makes way ([`Ask::Rest`]) and was seen until now: its feet were there.
    Rests { at: [i32; 2] },
    /// Its pictures come too seldom to look smooth ([`crate::draw::Pace`]), or often enough again.
    Slow(bool),
    /// A right click on it, there. `waits`: this is no moment to put anything elsewhere ([`alone`]).
    Menu { at: [i32; 2], stays: bool, moved: bool, waits: bool },
    /// It cannot go on, and why, for the log.
    Failed(anyhow::Error),
}

/// Why nobody would see it come out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// Something fills the display it comes out on.
    Full,
    /// The computer is locked, or its displays are off.
    Dark,
}

/// Reads the avatar, on a thread; told to stop by the flag. With which of its meshes are off.
pub type Load = Arc<dyn Fn(Arc<AtomicBool>) -> anyhow::Result<(Arc<Character>, Looks)> + Send + Sync>;

/// How the app starts it.
pub struct How {
    pub load: Load,
    pub set: Set,
    pub rests: bool,
    pub game: bool,
    /// Only made ready, so that it is there at once when it is called ([`Ask::Called`]).
    pub ahead: bool,
    /// Where it gets the desktop's icons from, and where it writes down what it put elsewhere.
    pub means: Means,
    /// See [`Desk::there`].
    pub there: bool,
    /// Its place in the app's window, for the way home.
    pub door: Box<dyn Fn() -> Option<Door>>,
    pub says: Box<dyn FnMut(Says)>,
}

/// Asks things of the one that is out, from any thread.
#[derive(Clone)]
pub struct Asker {
    to: Sender<Ask>,
    w: Arc<AtomicIsize>,
}
impl Asker {
    pub fn ask(&self, a: Ask) {
        let _ = self.to.send(a);
        wake(self.w.load(Ordering::Acquire));
    }
}
/// [`run`]'s end of it.
pub struct Asked {
    from: Receiver<Ask>,
    w: Arc<AtomicIsize>,
}
pub fn asker() -> (Asker, Asked) {
    let ((to, from), w) = (channel(), Arc::new(AtomicIsize::new(0)));
    (Asker { to, w: w.clone() }, Asked { from, w })
}
fn wake(w: isize) {
    if w != 0 {
        // SAFETY: a message to a window by its number; one that is gone is an error, no more.
        unsafe { PostMessageW(w as HWND, ASKED, 0, 0) };
    }
}

#[derive(Clone, Copy, Debug)]
enum Told {
    Down(P),
    /// The pointer went to there over its own window, and whether the button was still down.
    At(P, bool),
    Up,
    Menu(P),
    Lost,
    Displays,
    Locked(bool),
    /// The session is on no screen: another person's is, or its connection from afar ended.
    Away(bool),
    Dark(bool),
    Quit,
}
thread_local! {
    static TOLD: RefCell<Vec<Told>> = const { RefCell::new(vec![]) };
}
fn tell(t: Told) {
    TOLD.with(|q| q.borrow_mut().push(t));
}

unsafe extern "system" fn heard(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    let at = || {
        let mut q = POINT { x: i32::from(b as i16), y: i32::from((b >> 16) as i16) };
        unsafe { windows_sys::Win32::Graphics::Gdi::ClientToScreen(w, &mut q) };
        p(q.x as f32, q.y as f32)
    };
    match m {
        // (Whatever becomes of it, the click is here: the window under it is not brought to the front, nor is this one.)
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => tell(Told::Down(at())),
        WM_LBUTTONUP => tell(Told::Up),
        WM_MOUSEMOVE => tell(Told::At(at(), a & MK_LBUTTON as usize != 0)),
        WM_RBUTTONUP => tell(Told::Menu(at())),
        WM_CAPTURECHANGED => tell(Told::Lost),
        // (A setting: the taskbar came, went or changed its side.)
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => tell(Told::Displays),
        WM_WTSSESSION_CHANGE => match a as u32 {
            WTS_SESSION_LOCK => tell(Told::Locked(true)),
            WTS_SESSION_UNLOCK => tell(Told::Locked(false)),
            WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => tell(Told::Away(true)),
            WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => tell(Told::Away(false)),
            _ => {}
        },
        WM_POWERBROADCAST if a as u32 == PBT_POWERSETTINGCHANGE && b != 0 => {
            // The displays: 0 is off, 1 on, 2 dimmed.
            tell(Told::Dark(unsafe { (*(b as *const POWERBROADCAST_SETTING)).Data[0] } == 0));
        }
        WM_CLOSE | WM_ENDSESSION if m == WM_CLOSE || a != 0 => {
            tell(Told::Quit);
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_SETCURSOR => {
            unsafe { SetCursor(LoadCursorW(null_mut(), IDC_HAND)) };
            return 1;
        }
        _ => return unsafe { DefWindowProcW(w, m, a, b) },
    }
    0
}

/// Its picture, and all it takes of the graphics card.
struct Picture {
    card: Card,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    blit: Blit,
    figure: Figure,
    lost: Arc<AtomicBool>,
}
impl Picture {
    fn new(w: HWND, c: &Character, looks: &Looks) -> anyhow::Result<Self> {
        let instance = Card::instance();
        let number = std::num::NonZeroIsize::new(w as isize).ok_or_else(|| anyhow::anyhow!("no window"))?;
        let raw = wgpu::rwh::RawWindowHandle::Win32(wgpu::rwh::Win32WindowHandle::new(number));
        let target = wgpu::SurfaceTargetUnsafe::RawHandle { raw_display_handle: Some(wgpu::rwh::RawDisplayHandle::Windows(wgpu::rwh::WindowsDisplayHandle::new())), raw_window_handle: raw };
        // SAFETY: the window is this thread's and outlives the picture: `run` lets go of the one before the other.
        let surface = unsafe { instance.create_surface_unsafe(target) }?;
        let card = Card::new(instance, Some(&surface))?;
        let lost = Arc::new(AtomicBool::new(false));
        let (gone, wrong) = (lost.clone(), lost.clone());
        card.device.set_device_lost_callback(move |_, _| gone.store(true, Ordering::Release));
        card.device.on_uncaptured_error(Arc::new(move |_| wrong.store(true, Ordering::Release)));
        let figure = Figure::new(&card, c, looks)?;
        let caps = surface.get_capabilities(&card.adapter);
        let format = caps.formats.iter().copied().find(|f| *f == wgpu::TextureFormat::Bgra8Unorm).or(caps.formats.first().copied()).ok_or_else(|| anyhow::anyhow!("no picture for a window"))?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: 8,
            height: 8,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 1,
            alpha_mode: wgpu::CompositeAlphaMode::PreMultiplied,
            view_formats: vec![],
            color_space: Default::default(),
        };
        let blit = Blit::new(&card.device, format);
        Ok(Self { card, surface, config, blit, figure, lost })
    }
}

/// What a worker read.
type Read = anyhow::Result<(Arc<Character>, Looks)>;

/// Hears what it does, for whoever watches (a rehearsal).
pub trait Watch {
    fn before(&mut self, app: &mut App, dt: f32);
    /// Where the pointer is for it; on a desktop that is not the one shown there is none.
    fn pointer(&self) -> Option<P>;
    /// A button of it is down.
    fn down(&self) -> bool {
        false
    }
}

pub struct App {
    w: HWND,
    /// Called home, and on its way.
    homeward: bool,
    wakes: Arc<AtomicIsize>,
    picture: Option<Picture>,
    load: Load,
    /// Being read, and how to stop that.
    reading: Option<(Receiver<Read>, Arc<AtomicBool>)>,
    /// Since when it is read, or was made ready last; and what was said last of what keeps it.
    since: Instant,
    held_back: Option<Held>,
    door: Box<dyn Fn() -> Option<Door>>,
    says: Box<dyn FnMut(Says)>,
    /// It has yet to be seen out here, and that is to be said.
    comes: bool,
    /// Since when it stands in the window; and that the window took it.
    landed: Option<Instant>,
    taken: bool,
    /// How much of its picture is there, over the window's as that one hands it over, and as that one takes it back.
    there: f32,
    /// How much of it is there as it goes to rest.
    stands: f32,
    /// Nobody called it yet.
    ahead: bool,
    seen: Seen,
    /// How its pictures come while it goes about; and that it did so at the last one.
    pace: Pace,
    goes: bool,
    /// Once it came out.
    pub buddy: Option<Buddy>,
    /// Ready, and since when nobody has said from where it is to come.
    waits: Option<Instant>,
    /// Where it is to come out, as soon as it can.
    from: Option<(Option<Door>, Option<f32>)>,
    desk: Desk,
    moves: Places,
    /// When it was looked last whether this is a moment for it, and that it asked for the icons.
    lets_at: Option<Instant>,
    asked_icons: bool,
    /// What the person does with the mouse and the keys; none in a rehearsal.
    hand: Option<desk::Hand>,
    watch: Option<Box<dyn Watch>>,
    set: Set,
    stays: bool,
    /// The display's own scale.
    scale: f32,
    at: [i32; 2],
    through: bool,
    shown: bool,
    hidden_since: Option<Instant>,
    rests: bool,
    /// A game runs; what is pressed on it meanwhile, where it holds it, and when Windows was asked last what fills the displays.
    game: bool,
    touch: Option<Touch>,
    held: Option<P>,
    full_at: Option<Instant>,
    locked: bool,
    dark: bool,
    full: Full,
    beat: f32,
    screen: u64,
    last: Instant,
    tries: u32,
    quit: bool,
    pub frames: u32,
}

/// A window of its own of nothing: neither its picture nor its size yet. Clicks go through it, or are its.
fn window(through: bool) -> HWND {
    unsafe {
        // (A second time it is known already.)
        let c = WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(heard), hInstance: GetModuleHandleW(null()), lpszClassName: wide(CLASS).leak().as_ptr(), ..zeroed() };
        RegisterClassW(&c);
        let ex = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | if through { WS_EX_LAYERED | WS_EX_TRANSPARENT } else { 0 };
        let w = CreateWindowExW(ex, wide(CLASS).as_ptr(), wide("Orbiters - N4N0").as_ptr(), WS_POPUP, 0, 0, 8, 8, null_mut(), null_mut(), GetModuleHandleW(null()), null());
        // Layered so that clicks can go through; its picture is the compositor's.
        if through {
            SetLayeredWindowAttributes(w, 0, 255, LWA_ALPHA);
        }
        w
    }
}

/// Called home, it is there at once when nobody can see it go any more: a film or a game fills the display since, it is locked or off, or
/// the graphics card went away under its picture (`lost`; none: it has no picture). Hidden on its way it never got there, and was ended for
/// not coming (60468).
fn is_there(homeward: bool, hidden: bool, lost: Option<bool>) -> bool {
    homeward && (hidden || lost != Some(false))
}

impl App {
    fn new(how: How, wakes: Arc<AtomicIsize>, watch: Option<Box<dyn Watch>>) -> anyhow::Result<Self> {
        let w = window(true);
        anyhow::ensure!(!w.is_null(), "no window");
        wakes.store(w as isize, Ordering::Release);
        // SAFETY: this thread's own window.
        unsafe {
            WTSRegisterSessionNotification(w, NOTIFY_FOR_THIS_SESSION);
            RegisterPowerSettingNotification(w, &windows_sys::Win32::System::SystemServices::GUID_SESSION_DISPLAY_STATUS, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
        let mut app = Self {
            w, homeward: false, wakes, picture: None, load: how.load, reading: None, since: Instant::now(), held_back: None, door: how.door, says: how.says, comes: false, landed: None, taken: false, there: 1.0, stands: 1.0, ahead: how.ahead, seen: Seen::default(), pace: Pace::default(), goes: false, buddy: None, waits: None, from: None,
            desk: Desk::new(how.game), moves: Places::new(how.means), lets_at: None, asked_icons: false, hand: watch.is_none().then(desk::Hand::default), watch, set: how.set, stays: false, scale: 1.0, at: [i32::MIN; 2], through: true, shown: false, hidden_since: None,
            rests: how.rests, game: how.game, touch: None, held: None, full_at: None, locked: false, dark: false, full: Full::No, beat: 60.0, screen: 0, last: Instant::now(), tries: 0, quit: false, frames: 0,
        };
        app.set.size = app.set.size.min(SIZES.len() - 1);
        app.desk.there = how.there;
        app.moves.game(how.game);
        app.moves.all_back();
        if !app.hidden() {
            app.read();
        }
        Ok(app)
    }

    /// The avatar worn, on a worker.
    fn read(&mut self) {
        if let Some((_, stop)) = self.reading.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.since = Instant::now();
        let ((tx, rx), stop) = (channel(), Arc::new(AtomicBool::new(false)));
        let (load, told, wakes) = (self.load.clone(), stop.clone(), self.wakes.clone());
        let begun = std::thread::Builder::new().name("buddy-reads".into()).spawn(move || {
            let _ = tx.send(load(told));
            wake(wakes.load(Ordering::Acquire));
        });
        match begun {
            Ok(_) => self.reading = Some((rx, stop)),
            Err(e) => self.fails(e.into()),
        }
    }
    fn fails(&mut self, why: anyhow::Error) {
        (self.says)(Says::Failed(why));
        self.quit = true;
    }
    /// What the worker read, on the graphics card.
    fn take(&mut self) {
        let Some(read) = self.reading.as_ref().and_then(|(rx, _)| rx.try_recv().ok()) else { return };
        self.reading = None;
        let (read_in, making) = (self.since.elapsed(), Instant::now());
        // (Until everything of it is there.)
        let _lift = Lift::new();
        let made = read.and_then(|(c, looks)| Picture::new(self.w, &c, &looks));
        match made {
            Ok(p) => {
                self.picture = Some(p);
                self.at = [i32::MIN; 2];
                if self.buddy.is_none() && self.waits.is_none() {
                    // (The window that lets it go waits for its first picture here, down in its crouch.)
                    let large = (self.door)().and_then(|d| self.place(d)).map(|home| home.hip);
                    if let Some(q) = &mut self.picture {
                        let size = q.figure.size(large.unwrap_or(SIZES[self.set.size]));
                        q.figure.gets_ready(&q.card, size);
                    }
                    self.waits = Some(Instant::now());
                    (self.says)(Says::Ready { read: read_in, made: making.elapsed() });
                }
                self.fit();
            }
            Err(e) => self.fails(e),
        }
    }
    /// Nothing of it stays on the graphics card.
    fn let_go(&mut self) {
        if self.picture.is_some() {
            let _lift = Lift::new();
            self.picture = None;
        }
        self.seen = Seen::default();
        if let Some((_, stop)) = self.reading.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    /// Out of the app's window, or down from above.
    fn come_out(&mut self) {
        let from = match (self.from, self.waits) {
            _ if self.ahead || self.buddy.is_some() || self.picture.is_none() || self.hidden() => return,
            (Some(from), _) => from,
            (None, Some(since)) if since.elapsed() > WAITS_FOR => (None, None),
            _ => return,
        };
        desk::dirty();
        let world = self.desk.read().unwrap_or_default();
        let first = world.screens.iter().find(|s| s.all.has(p(1.0, 1.0))).or(world.screens.first()).copied();
        let top = first.map_or(p(300.0, 0.0), |s| p(s.all.x0 + s.all.w() * 0.62, s.all.y0));
        let (from, waited) = from;
        self.scale = world.screen(from.map_or(top, |d| d.at)).map_or(1.0, |s| s.scale);
        let Some(size) = self.size() else { return };
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |t| t.as_micros() as u64);
        let seed = if self.watch.is_some() { 7 } else { seed };
        let mut b = match from.and_then(|d| self.place(d)) {
            Some(home) => {
                if let (Some(waited), Some(q)) = (waited, &mut self.picture) {
                    Buddy::remembers(&mut q.figure.player, waited);
                    self.there = 0.0;
                }
                Buddy::from_home(seed, size, world, home, waited.is_some())
            }
            // (Nothing drops through a game: it comes up where it stands.)
            None => {
                let ground = first.filter(|_| self.game).map(|s| {
                    let bar = world.bars.iter().find(|b| b.r.over(&s.all) && b.r.w() > b.r.h() && b.r.y1 >= s.all.y1 - 2.0);
                    p(top.x, bar.map_or(s.all.y1, |b| b.r.y0) - 2.0)
                });
                let mut b = Buddy::new(seed, size, ground.unwrap_or(top), P::default());
                b.sees(world);
                b
            }
        };
        b.stays = self.stays;
        self.buddy = Some(b);
        self.chosen(true);
        (self.from, self.waits, self.last, self.comes) = (None, None, Instant::now(), true);
    }

    /// What was chosen for it, as far as it goes now: beside a game it moves no window and jumps at no pointer. `begun`: that is nothing
    /// somebody switched on just now.
    fn chosen(&mut self, begun: bool) {
        if let Some(b) = &mut self.buddy {
            (b.pushes, b.jumps) = (self.set.pushes && !self.game, self.set.jumps && !self.game);
            b.may_tease(self.set.teases && !self.game, begun);
        }
        self.settles();
    }
    /// What it began, moved, let go of or lost since this was asked last goes to who does that.
    fn settles(&mut self) {
        let Some(b) = &mut self.buddy else { return };
        for (t, at) in b.begins.drain(..) {
            self.moves.begins(t, at);
        }
        for m in b.moved.drain(..) {
            self.moves.pane(m.pane, m.x);
        }
        for (id, at) in b.put.drain(..) {
            self.moves.icon(id, at);
        }
        for t in b.theirs.drain(..) {
            self.moves.theirs(t);
        }
        for t in b.done.drain(..) {
            self.moves.done(t);
        }
        self.moves.back(std::mem::take(&mut b.drops));
    }
    /// Whether this is a moment to put something elsewhere, and what there is; and that it is no more.
    fn teases(&mut self) {
        let (Some(b), Some(q)) = (&mut self.buddy, &self.picture) else { return };
        if !b.teases {
            // (Nothing is out of its place, and nothing will be: nobody has to wait for that.)
            if !b.pushes {
                self.moves.rests();
            }
            return;
        }
        b.kept = self.moves.is_kept();
        b.down = b.pranks() && self.watch.as_ref().map_or_else(desk::held, |w| w.down());
        if let Some(icons) = self.moves.found().filter(|_| self.asked_icons) {
            self.asked_icons = false;
            b.out = self.moves.out();
            b.finds(&q.figure.player.ctx, &icons);
            self.lets_at = None;
        }
        if b.looks && !self.asked_icons {
            b.looks = false;
            if alone::lets(&self.desk) {
                self.asked_icons = true;
                self.moves.look();
            } else {
                b.not_now();
            }
        }
        if b.pranks() && self.lets_at.is_none_or(|l| l.elapsed() > LETS_FOR) {
            self.lets_at = Some(Instant::now());
            if !alone::lets(&self.desk) {
                b.breaks_off();
            }
        }
    }
    /// A game runs, or no more.
    fn beside(&mut self, game: bool) {
        if std::mem::replace(&mut self.game, game) == game {
            return;
        }
        // Whatever it holds, or is held by, is let go of: from here on the pointer is told another way.
        if let (Some(b), Some(q)) = (&mut self.buddy, &mut self.picture) {
            b.release(&mut q.figure.player);
            b.pointer(None, 1.0);
            (b.busy, b.calm) = (None, !game);
            b.may_tease(false, true);
        }
        self.settles();
        unsafe { ReleaseCapture() };
        self.desk.game(game);
        self.moves.game(game);
        (self.touch, self.held, self.full_at) = (None, None, None);
        self.passes(true);
        self.chosen(true);
    }
    /// Clicks go through its picture, or are its.
    fn passes(&mut self, through: bool) {
        if through != self.through {
            self.through = through;
            let ex = unsafe { GetWindowLongW(self.w, GWL_EXSTYLE) } as u32;
            unsafe { SetWindowLongW(self.w, GWL_EXSTYLE, (if through { ex | WS_EX_TRANSPARENT } else { ex & !WS_EX_TRANSPARENT }) as i32) };
        }
    }

    fn place(&self, d: Door) -> Option<Place> {
        let tall = self.picture.as_ref()?.figure.player.rig.body.height;
        Some(Place { at: d.at, hip: d.tall / tall.max(0.1) })
    }
    fn size(&self) -> Option<Size> {
        Some(self.picture.as_ref()?.figure.size(SIZES[self.set.size] * self.scale))
    }
    fn fit(&mut self) {
        let Some(z) = self.size() else { return };
        if let Some(b) = self.buddy.as_mut().filter(|b| b.size != z) {
            b.resize(z);
        }
        let b = self.buddy.as_ref();
        let [mut w, mut h] = extent(b.map_or(z, |b| b.drawn()));
        let Some(p) = &mut self.picture else { return };
        let big = b.is_some_and(|b| b.is_big());
        if big {
            // Only ever larger on its way: its left upper corner is where a small one's is, so that nothing jumps when it is cut to
            // size at the end. (On the way in it grows as large as it will be at once.)
            let most = b.map_or([0, 0], |b| extent(b.largest()));
            (w, h) = (w.max(most[0]).max(p.config.width), h.max(most[1]).max(p.config.height));
            let most = p.card.device.limits().max_texture_dimension_2d;
            (w, h) = (w.min(most), h.min(most));
        }
        p.figure.as_at_home(big);
        if (w, h) != (p.config.width, p.config.height) {
            (p.config.width, p.config.height) = (w, h);
            p.surface.configure(&p.card.device, &p.config);
            self.at = [i32::MIN; 2];
        }
    }

    fn hidden(&self) -> bool {
        self.rests || self.unseen()
    }
    /// Whatever it did, nobody would see it.
    fn unseen(&self) -> bool {
        self.locked || self.dark || self.full == Full::All || matches!(self.full, Full::On(s) if s == self.screen)
    }
    /// What fills a display hides it only there: until it is out, on the one it would come out on. And the app's own window, with its place
    /// in it to be seen, hides nothing of it.
    fn covers(&mut self) {
        if !matches!(self.full, Full::On(_)) {
            return;
        }
        let door = (self.door)();
        if self.buddy.is_none() {
            let on = self.desk.display(door.map(|d| d.at));
            if on != self.screen {
                (self.screen, self.beat) = (on, desk::beat(on));
            }
        }
        if door.is_some_and(|d| d.process != 0 && self.desk.front_is(d.process)) {
            self.full = Full::No;
        }
    }
    /// What keeps it from coming out, as soon as it is that or no more.
    fn says_held(&mut self) {
        let held = match self.buddy.is_none() && !self.rests && self.unseen() {
            true if self.locked || self.dark => Some(Held::Dark),
            true => Some(Held::Full),
            false => None,
        };
        if std::mem::replace(&mut self.held_back, held) != held {
            (self.says)(Says::Held(held));
        }
    }
    fn look(&mut self) {
        if let Some(w) = self.desk.read() {
            if let Some(b) = &mut self.buddy {
                b.sees(w);
                b.busy = if self.game { None } else { Desk::busy() };
            }
            self.full = self.desk.full();
        }
        // (Beside a game nobody tells it that something changed: it asks Windows for the one thing it has to know.)
        let asks = self.game && self.full_at.is_none_or(|a| a.elapsed() >= ASKS_EVERY);
        if asks {
            self.full_at = Some(Instant::now());
            self.full = self.desk.full();
        }
        self.covers();
        if let Some(touch) = self.touch.as_ref().filter(|_| asks) {
            touch.rises();
        }
        if (desk::front_changed() || asks) && self.shown {
            // The taskbar comes to the front when it is used: what sits on it stays before it.
            unsafe { SetWindowPos(self.w, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
    }
    fn pointer(&self) -> Option<P> {
        if self.game {
            return self.held;
        }
        self.watch.as_ref().map_or_else(desk::cursor, |r| r.pointer())
    }

    fn told(&mut self, t: Told) {
        // (Where the pointer goes over it is nothing to it, but for what it is held by; and its picture is no news of the desktop.)
        if let Told::At(at, down) = t {
            if self.held.is_some() && down {
                self.held = Some(at);
                return;
            }
            // Let go of where nobody told it.
            return if self.held.is_some() { self.told(Told::Up) };
        }
        if let (Some(b), Some(q)) = (&mut self.buddy, &mut self.picture) {
            let player = &mut q.figure.player;
            match t {
                Told::Down(at) if b.touches(player, at) => {
                    self.held = self.game.then_some(at);
                    unsafe { SetCapture(self.touch.as_ref().map_or(self.w, Touch::window)) };
                    b.press(player, at);
                }
                Told::Up => {
                    b.release(player);
                    unsafe { ReleaseCapture() };
                }
                Told::Lost => b.release(player),
                Told::Menu(at) if b.touches(player, at) => {
                    let (stays, moved) = (self.stays, self.moves.any());
                    let waits = self.set.teases && !self.game && !alone::lets(&self.desk);
                    (self.says)(Says::Menu { at: [at.x as i32, at.y as i32], stays, moved, waits });
                }
                _ => {}
            }
        }
        if matches!(t, Told::Up | Told::Lost) {
            self.held = None;
        }
        match t {
            Told::Displays => self.desk.displays_changed(),
            Told::Locked(on) | Told::Away(on) => self.locked = on,
            Told::Dark(on) => self.dark = on,
            Told::Quit => self.quit = true,
            _ => {}
        }
        desk::dirty();
    }
    fn asked(&mut self, a: Ask) {
        match a {
            Ask::Out { from, waited } => self.from = Some((from, waited)),
            Ask::Taken => self.taken = true,
            Ask::Called => {
                self.ahead = false;
                self.waits = self.waits.map(|_| Instant::now());
            }
            Ask::Home => {
                self.homeward = true;
                self.set.teases = false;
                self.chosen(false);
                self.moves.all_back();
                // (Behind another window there is nothing to be seen of its place. Beside a game nobody can say whether it is: it goes
                // where it stands.)
                let to = (self.door)().filter(|_| !self.game).and_then(|d| Some((d, self.place(d)?))).filter(|(d, home)| d.process == 0 || desk::shows(home.at - p(0.0, 1.2 * home.hip), d.process));
                match &mut self.buddy {
                    // (Nobody sees it go: it is there.)
                    Some(b) if self.picture.is_some() && self.shown && !self.rests => match to {
                        Some((_, home)) => b.return_home(home),
                        None => b.go_home(None),
                    },
                    _ => {
                        (self.says)(Says::Home);
                        self.quit = true;
                    }
                }
            }
            Ask::Leave => self.quit = true,
            Ask::Rest(on) => self.rests = on,
            Ask::Game(on) => self.beside(on),
            Ask::Another => {
                if self.picture.is_some() || self.reading.is_some() {
                    self.read();
                }
            }
            Ask::Set(set) => {
                let before = std::mem::replace(&mut self.set, Set { size: set.size.min(SIZES.len() - 1), ..set });
                self.chosen(false);
                if before.teases && !set.teases {
                    self.moves.all_back();
                }
            }
            Ask::Stay(on) => {
                self.stays = on;
                if let Some(b) = &mut self.buddy {
                    b.stays = on;
                }
            }
            Ask::PutBack => {
                if let Some(b) = &mut self.buddy {
                    b.breaks_off();
                }
                self.settles();
                self.moves.all_back();
            }
        }
        desk::dirty();
    }

    /// Seconds until it wants another picture; none: not before Windows or the app says something.
    fn wait(&self) -> Option<f32> {
        let most = 1.0 / self.beat;
        if self.hidden() && !self.shown {
            // (What it has on the graphics card goes after a while.)
            let keeps = self.picture.is_some().then(|| self.hidden_since.map_or(0.0, |s| KEEPS_FOR.saturating_sub(s.elapsed()).as_secs_f32()));
            // (Nor does anybody tell it beside a game that the displays are free again.)
            let asks = (self.game && !self.rests && !self.locked && !self.dark).then_some(ASKS_EVERY.as_secs_f32());
            return keeps.into_iter().chain(asks).reduce(f32::min);
        }
        let (Some(b), Some(_)) = (&self.buddy, &self.picture) else {
            return self.waits.filter(|_| !self.ahead).map(|s| WAITS_FOR.saturating_sub(s.elapsed()).as_secs_f32() + 0.01);
        };
        // (Fifo waits for the display by itself: this only has to be ready in time.)
        if desk::is_dirty() || self.comes || self.taken || self.stands < 1.0 { return Some(most * 0.8) }
        let wait = self.seen.wait(b.rate(), self.beat);
        Some(if wait <= most { most * 0.8 } else { wait })
    }

    fn turn(&mut self) {
        self.take();
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.06);
        let came = now - self.last;
        self.last = now;
        if let Some(mut r) = self.watch.take() {
            r.before(self, dt);
            self.watch = Some(r);
        }
        self.look();
        self.says_held();
        // (It does not vanish under somebody's eyes.)
        let fades = self.rests && self.shown && !self.unseen() && self.buddy.is_some() && self.picture.as_ref().is_some_and(|p| !p.lost.load(Ordering::Acquire));
        if let Some(b) = self.buddy.as_ref().filter(|_| fades && self.stands >= 1.0) {
            let at = b.base();
            (self.says)(Says::Rests { at: [at.x as i32, at.y as i32] });
        }
        self.stands = if fades { (self.stands - dt / RESTS_IN).max(0.0) } else if self.hidden() { 1.0 } else { (self.stands + dt / RESTS_IN).min(1.0) };
        if fades && self.stands > 0.0 {
            return self.frame(dt);
        }
        if !self.quit && is_there(self.homeward, self.hidden(), self.picture.as_ref().map(|p| p.lost.load(Ordering::Acquire))) {
            self.quit = true;
            return (self.says)(Says::Home);
        }
        if self.hidden() {
            return self.hide();
        }
        // (Kept from it until now: the window has yet to hear that, and lets it go then.)
        if self.hidden_since.take().is_some() && self.buddy.is_none() {
            self.waits = self.waits.map(|_| Instant::now());
        }
        if self.picture.as_ref().is_some_and(|p| p.lost.load(Ordering::Acquire)) {
            // The graphics card went away under it (a driver's update): once more from the beginning.
            self.let_go();
            self.tries += 1;
            if self.tries > TRIES {
                return self.fails(anyhow::anyhow!("the graphics card keeps going away"));
            }
        }
        if self.picture.is_none() {
            if self.reading.is_none() {
                self.read();
            }
            return;
        }
        self.come_out();
        let goes = self.shown && self.buddy.as_ref().is_some_and(|b| b.rate().is_none());
        if let Some(slow) = (goes && self.goes).then(|| self.pace.went(came.as_secs_f32())).flatten() {
            (self.says)(Says::Slow(slow));
        }
        self.goes = goes;
        self.frame(dt);
    }

    fn frame(&mut self, dt: f32) {
        let Some(b) = &self.buddy else { return };
        // Another display, with other dots.
        if let Some(s) = b.world().screen(b.base()).copied() {
            if s.id != self.screen {
                (self.screen, self.beat) = (s.id, desk::beat(s.id));
            }
            if (s.scale - self.scale).abs() > 0.01 && !b.holds() && b.on().is_some() {
                self.scale = s.scale;
            }
        }
        self.fit();
        self.teases();
        let at = self.pointer();
        let (Some(b), Some(q)) = (&mut self.buddy, &mut self.picture) else { return };
        let mut at = at;
        if let Some(hand) = self.hand.as_mut().filter(|_| b.jumps && !self.game) {
            b.calm = hand.calm(at);
            match hand.arrow(self.scale) {
                Some(arrow) => b.arrow = arrow,
                // (A game or a film took it away: there is nothing to jump at, or to hang from.)
                None => at = None,
            }
        }
        b.pointer(at, dt);
        let home = b.is_big().then(|| (self.door)()).flatten();
        if let Some(d) = home {
            b.home_moved(Place { at: d.at, hip: d.tall / q.figure.player.rig.body.height.max(0.1) });
        }
        b.tick(&mut q.figure.player, dt);
        self.settles();
        let (Some(b), Some(q)) = (&mut self.buddy, &mut self.picture) else { return };
        if b.is_home() && self.landed.is_none() {
            self.landed = Some(Instant::now());
            (self.says)(Says::Landed);
        }
        // Its place in the window went while it was on its way, nobody takes it there, or it is there.
        let left = self.taken && self.there <= 0.0 || self.landed.is_some_and(|l| home.is_none() || l.elapsed() > TAKEN_BY);
        let step = if self.taken { -dt / FADES } else { dt / FADES };
        let next = (self.there + step).clamp(0.0, 1.0);
        let there = std::mem::replace(&mut self.there, next);
        if b.gone || left {
            self.quit = true;
            return (self.says)(Says::Home);
        }
        // Clicks are its own only where it is.
        let through = b.hangs() || !(b.holds() || at.is_some_and(|at| b.touches(&q.figure.player, at)));
        let draws = self.seen.differs(&q.figure.player, b.drawn(), b.base(), b.grounded(), dt);
        if self.game {
            let touch = self.touch.get_or_insert_with(Touch::new);
            touch.follows(b, &q.figure.player, self.held);
        }
        self.passes(through || self.game);
        if draws || self.comes || self.stands < 1.0 || there != self.there || !self.shown || self.at[0] == i32::MIN {
            self.draw();
        }
    }

    fn draw(&mut self) {
        let (Some(b), Some(q)) = (&self.buddy, &mut self.picture) else { return };
        let (corner, s) = shot(b.drawn(), b.base(), q.figure.player.rig.body.height);
        let light = lit(&q.figure.light, b.grounded());
        use wgpu::CurrentSurfaceTexture as Got;
        let pic = match q.surface.get_current_texture() {
            Got::Success(t) | Got::Suboptimal(t) => t,
            Got::Outdated | Got::Lost => return q.surface.configure(&q.card.device, &q.config),
            _ => return,
        };
        let to = pic.texture.create_view(&Default::default());
        let c = &q.card;
        let mut enc = c.device.create_command_encoder(&Default::default());
        let f = &mut q.figure;
        let area = f.stage.draw(&c.device, &c.queue, &mut enc, &f.player, &light, &s);
        q.blit.draw(c, &mut enc, &to, &f.stage, area, self.there * self.stands);
        c.queue.submit([enc.finish()]);
        if corner != self.at || !self.shown {
            let [w, h] = [q.config.width as i32, q.config.height as i32];
            let show = if self.shown { SWP_NOZORDER } else { SWP_SHOWWINDOW };
            unsafe { SetWindowPos(self.w, HWND_TOPMOST, corner[0], corner[1], w, h, SWP_NOACTIVATE | SWP_NOREDRAW | show) };
            (self.at, self.shown) = (corner, true);
        }
        c.queue.present(pic);
        self.frames += 1;
        // (All of it: the window's own goes now.)
        if self.comes && self.there >= 1.0 {
            self.comes = false;
            (self.says)(Says::Out);
        }
        // (It has been well for a minute or so.)
        if self.frames % 2000 == 0 {
            self.tries = 0;
        }
    }

    fn hide(&mut self) {
        if self.shown {
            unsafe { ShowWindow(self.w, SW_HIDE) };
            self.shown = false;
        }
        (self.touch, self.held) = (None, None);
        if let (Some(b), Some(q)) = (&mut self.buddy, &mut self.picture) {
            b.release(&mut q.figure.player);
            // It comes back softly. (And has nothing in its hands: nobody saw it with that.)
            b.shown = 0.0;
            b.breaks_off();
        }
        self.settles();
        // (What it makes way for wants that memory now, and for a while.)
        if self.hidden_since.get_or_insert_with(Instant::now).elapsed() >= KEEPS_FOR || self.rests {
            self.let_go();
        }
    }

    pub fn desk(&mut self) -> &mut Desk {
        &mut self.desk
    }
    /// What it has put elsewhere.
    pub fn puts(&self) -> &Places {
        &self.moves
    }
    pub fn window(&self) -> HWND {
        self.w
    }
    pub fn is_shown(&self) -> bool {
        self.shown
    }
    /// It has something on the graphics card.
    pub fn is_made(&self) -> bool {
        self.picture.is_some()
    }
    /// The picture of this moment with its clearness, for a rehearsal.
    pub fn taken(&mut self) -> Option<Vec<u8>> {
        let there = self.there * self.stands;
        let (b, q) = (self.buddy.as_ref()?, self.picture.as_mut()?);
        let (_, s) = shot(b.drawn(), b.base(), q.figure.player.rig.body.height);
        let light = lit(&q.figure.light, b.grounded());
        let f = &mut q.figure;
        let mut taken = f.stage.taken(&q.card.device, &q.card.queue, &f.player, &light, &s)?;
        // (The window has it as faded as it is drawn there.)
        taken.iter_mut().for_each(|c| *c = (f32::from(*c) * there) as u8);
        Some(taken)
    }
    /// Where it is pressed beside a game, and its window, for a rehearsal.
    pub fn touched(&self) -> Option<HWND> {
        self.touch.as_ref().map(Touch::window)
    }
    /// As its own menu does it, for a rehearsal.
    pub fn does(&mut self, a: Ask) {
        self.asked(a);
    }
    /// How far from what it leans on it stands ([`orbiters_character::ctx::Ctx::edge`]).
    pub fn edge(&self) -> f32 {
        self.picture.as_ref().map_or(0.0, |q| q.figure.player.ctx.edge())
    }
    pub fn end(&mut self) {
        self.quit = true;
    }
}

/// Out on the desktop until it goes home or is told to leave. The thread is its own from here on.
pub fn run(how: How, asked: Asked, watch: Option<Box<dyn Watch>>) -> anyhow::Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // It is seen though it has no window in the taskbar: its clock is not to be made coarse.
        let clock = PROCESS_POWER_THROTTLING_STATE { Version: 1, ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, StateMask: 0 };
        SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, (&raw const clock).cast(), size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32);
    }
    let rehearses = watch.is_some();
    let mut app = App::new(how, asked.w.clone(), watch)?;
    let timer = unsafe { CreateWaitableTimerExW(null(), null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS) };
    let mut last = None::<Instant>;
    loop {
        // SAFETY: this thread's own messages.
        unsafe {
            let mut m = zeroed::<MSG>();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        TOLD.take().into_iter().for_each(|t| app.told(t));
        let mut news = false;
        while let Ok(a) = asked.from.try_recv() {
            app.asked(a);
            news = true;
        }
        // (Home, or told to leave: nothing is read, made or looked at any more.)
        if app.quit {
            break;
        }
        let wait = |a: &App| if rehearses { Some(a.wait().unwrap_or(0.05).min(0.05)) } else { a.wait() };
        let due = wait(&app).is_some_and(|s| last.is_none_or(|l| l.elapsed().as_secs_f32() >= s - 0.0005));
        let unseen = !app.shown || app.reading.is_some();
        if due || news || desk::is_dirty() && unseen || app.reading.is_some() {
            last = Some(Instant::now());
            app.turn();
        }
        if app.quit {
            break;
        }
        unsafe {
            // Nothing at all while it is not seen: Windows' next word wakes it, or the app's.
            let n = wait(&app).map_or(0, |s| {
                let left = (s - last.map_or(0.0, |l| l.elapsed().as_secs_f32())).max(0.0);
                let due = -((left * 1e7) as i64).max(1);
                SetWaitableTimer(timer, &due, 0, None, null(), 0);
                1
            });
            MsgWaitForMultipleObjectsEx(n, &timer, INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
    // What it put elsewhere goes back, whatever ends it; nobody has to see it meanwhile.
    unsafe { ShowWindow(app.w, SW_HIDE) };
    app.touch = None;
    app.moves.ends();
    app.wakes.store(0, Ordering::Release);
    (app.says)(Says::Over);
    app.let_go();
    unsafe { DestroyWindow(app.w) };
    Ok(())
}

#[cfg(test)]
mod tests {
    /// 60606: called home while it rests it is there at once, and then it ends: it reads no avatar, and says that it is over before it waits
    /// for a graphics driver. (Its window is never shown.)
    #[test]
    fn home_it_ends_and_does_nothing_more() {
        use super::*;
        let (asker, asked) = asker();
        let (tell, told) = channel();
        let read = Arc::new(AtomicBool::new(false));
        let reads = read.clone();
        let how = How {
            load: Arc::new(move |_| {
                reads.store(true, Ordering::Release);
                anyhow::bail!("nobody is to be read")
            }),
            set: Set::default(),
            rests: true,
            game: false,
            ahead: false,
            means: Means::default(),
            there: false,
            door: Box::new(|| None),
            says: Box::new(move |s| tell.send(format!("{s:?}")).unwrap()),
        };
        // (Both before it looks: wanted again, and called home.)
        asker.ask(Ask::Rest(false));
        asker.ask(Ask::Home);
        let begun = Instant::now();
        run(how, asked, None).unwrap();
        assert!(begun.elapsed() < Duration::from_secs(5));
        assert_eq!(told.iter().collect::<Vec<_>>(), ["Home", "Over"]);
        assert!(!read.load(Ordering::Acquire));
    }

    /// Called home, it does not wait for a way nobody sees; and nothing else ends it.
    #[test]
    fn called_home_it_is_there_when_nobody_sees_it_go() {
        use super::is_there;
        assert!(!is_there(true, false, Some(false)), "seen, it walks");
        assert!(is_there(true, true, Some(false)), "a film fills the display");
        assert!(is_there(true, false, Some(true)) && is_there(true, false, None), "its picture is gone");
        assert!(!is_there(false, true, None) && !is_there(false, false, Some(true)), "nobody called it");
    }
}
