//! The app's end, for the tests: its front door, the wire, a made-up host, and its word, around a real keeper and bridge at the other
//! end of real pipes.

use super::keeper::{Hear, Keeper};
use super::person::Listener;
use super::Bridge;
use orbiters_addon::front_door::behind::Behind;
use orbiters_addon::front_door::Server;
use orbiters_addon::host::fake::Fake;
use orbiters_addon::host::{Authority, Standing};
use orbiters_addon::shown::{Order, Said};
use orbiters_addon::wire::app::{self, Hears, Link};
use orbiters_addon::wire::addon;
use orbiters_addon::AddOn;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const IN: Authority = Authority { revision: 1, withdrawn: 0, epoch: Some(1), allowed: true, asked: true, enabled: true, paused: false };

#[derive(Default)]
pub struct Heard {
    pub said: Mutex<Said>,
    pub over: AtomicBool,
    pub stuck: AtomicUsize,
}

impl Hears for Heard {
    fn said(&self, said: Said) {
        *self.said.lock().unwrap() = said;
    }
    fn over(&self) {
        self.over.store(true, Ordering::SeqCst);
    }
    fn stuck(&self) {
        self.stuck.fetch_add(1, Ordering::SeqCst);
    }
}

pub struct App {
    pub link: Arc<Link>,
    pub host: Arc<Fake>,
    pub heard: Arc<Heard>,
    pub keeper: Arc<Keeper>,
    word: Mutex<Authority>,
}

/// The app around `bridge`, with `word` as its first; `hear` as the keeper hears the person.
pub fn around(bridge: Arc<Bridge>, word: Authority, hear: Hear) -> Arc<App> {
    let (from_app, to_addon) = std::io::pipe().unwrap();
    let (from_addon, to_app) = std::io::pipe().unwrap();
    let (host, heard): (Arc<Fake>, Arc<Heard>) = Default::default();
    *host.authority.lock().unwrap() = word;
    let (give, given) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let met = addon::meet(Box::new(from_app), Box::new(to_app), "1.0.0").unwrap();
        let saying = met.saying();
        let keeper = Keeper::new(bridge, met.welcome.word, hear, Box::new(move |said| saying.say(said)));
        keeper.start().unwrap();
        give.send(keeper.clone()).unwrap();
        met.serve(keeper);
    });
    let link = Arc::new(app::meet(Box::new(from_addon), Box::new(to_addon), "a test's", "0.0.0", host.clone(), heard.clone()).unwrap());
    let keeper = given.recv_timeout(Duration::from_secs(10)).unwrap();
    Arc::new(App { link, host, heard, keeper, word: Mutex::new(word) })
}

/// The same, open.
pub fn open(bridge: Arc<Bridge>) -> Arc<App> {
    let app = around(bridge, IN, Box::new(|_| Some(Listener::none())));
    let begun = Instant::now();
    while !app.keeper.is_open() {
        assert!(begun.elapsed() < Duration::from_secs(20), "it opens");
        std::thread::sleep(Duration::from_millis(10));
    }
    app
}

impl App {
    /// The app's next word, said.
    pub fn says(&self, change: impl FnOnce(&mut Authority)) -> Standing {
        let mut word = self.word.lock().unwrap();
        let revision = word.revision + 1;
        change(&mut word);
        word.revision = revision;
        *self.host.authority.lock().unwrap() = *word;
        self.link.word(*word);
        word.standing()
    }

    /// The person presses Stop: the app turns it off, then says so.
    pub fn stop(&self) {
        let word = self.says(|w| w.enabled = false);
        self.link.order(Order::Stop, word);
    }

    pub fn pause(&self, paused: bool) {
        let word = self.says(|w| w.paused = paused);
        self.link.order(if paused { Order::Pause } else { Order::Resume }, word);
    }

    pub fn said(&self) -> Said {
        self.heard.said.lock().unwrap().clone()
    }

    /// Its front door, which lasts as long as what is returned; the add-on ends with it.
    pub fn door(self: &Arc<Self>, token: &str, look: Duration) -> Server {
        let app = self.clone();
        Server::start_looking_every(Arc::new(Behind::new(Box::new(move || Ok(app.link.clone())))), 0, token.to_string(), look).expect("a free port")
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.link.quit();
    }
}

/// How often the app looks whether a client went away.
pub const LOOK: Duration = Duration::from_millis(200);

/// `bridge` behind the app's front door.
pub fn serve(bridge: Arc<Bridge>, token: &str) -> Server {
    open(bridge).door(token, LOOK)
}
