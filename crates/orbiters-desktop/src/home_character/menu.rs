//! The avatar's own menu, as it was made for VRChat, set by hand on Home ("Customize", batch 1329). It is read from the avatar's project on
//! a worker while somebody looks at it (`orbiters_projects::character::menu`), and is a short list after that: nothing of it is worked out
//! until something is pressed. The avatar that stands there is read again with what was set.
//!
//! What one would not see here, a sound or a way to walk, is not in the list.
use super::{Stamp, Stop};
use orbiters_projects::character::{Brings, Brought, Control, Kind, Menu as Read_, Reads};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;

pub(super) type Read = Box<dyn FnOnce(Arc<AtomicBool>) -> anyhow::Result<Read_> + Send>;

/// One thing that can be pressed or moved.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub param: String,
    /// What its parameter is while it is on.
    pub value: f32,
    /// What it is in the game.
    pub own: f32,
    /// The parts that are there, or are not, once it is pressed ([`Control::parts`]).
    pub parts: Vec<(String, bool)>,
    /// What is set with it ([`Control::brings`]).
    pub brings: Brings,
}

impl Item {
    /// What else is set once it is this.
    pub fn brings(&self, to: f32) -> &[Brought] {
        if (to - self.value).abs() < 1e-3 {
            &self.brings.on
        } else if to.abs() < 1e-3 {
            &self.brings.off
        } else {
            &[]
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Is {
    Switch(Item),
    Slider(Item),
    /// One of several: a menu of colours.
    Choice(Vec<Item>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The menus it is in; none: the first one.
    pub under: String,
    pub name: String,
    pub is: Is,
    /// Something it does is not shown here.
    pub partly: bool,
}

impl Row {
    /// Whether a search for these (small) letters finds it: by its name, its menu's, or that of one of its choices.
    pub fn found(&self, find: &str) -> bool {
        let has = |s: &str| s.to_lowercase().contains(find);
        has(&self.name) || has(&self.under) || matches!(&self.is, Is::Choice(all) if all.iter().any(|i| has(&i.name)))
    }

    /// The menu it is in itself.
    pub fn menu(&self) -> &str {
        self.under.rsplit(IN).next().unwrap_or_default()
    }
}

/// Between a menu and the one in it.
const IN: &str = " › "; // i18n: not shown (a sign between two names)

/// What there is to show.
pub enum Shown<'a> {
    Closed,
    Reading,
    /// There is no project of this avatar here.
    Nowhere,
    Failed,
    /// The rows, and whether the avatar has controls that are not among them as they are not understood.
    There(&'a [Row], bool),
}

#[derive(Default)]
enum State {
    #[default]
    Closed,
    Reading(Receiver<Option<(Vec<Row>, bool)>>, #[allow(dead_code)] Stop),
    Nowhere,
    Failed,
    There(Vec<Row>, bool),
}

#[derive(Default)]
pub(super) struct Menu {
    is: State,
    of: String,
    file: Stamp,
    held: bool,
    staged: bool,
}

impl Menu {
    pub fn is_open(&self) -> bool {
        !matches!(self.is, State::Closed)
    }

    pub fn is_of(&self, avatar: &str, file: Stamp) -> bool {
        self.staged || (self.is_open() && self.of == avatar && self.file == file)
    }

    /// Which parts are there with this chosen, of those its switches put on or take off: known at once, before the avatar was read again.
    /// `set`: what a parameter is set to here.
    pub fn puts(&self, set: &dyn Fn(&str) -> Option<f32>) -> HashMap<&str, bool> {
        let State::There(rows, _) = &self.is else { return HashMap::new() };
        let all = || rows.iter().flat_map(|r| match &r.is {
            Is::Switch(i) => std::slice::from_ref(i),
            Is::Choice(all) => all.as_slice(),
            Is::Slider(_) => &[],
        });
        // (What a switch changes is otherwise while nobody has pressed it.)
        let mut puts: HashMap<&str, bool> = all().flat_map(|i| &i.parts).map(|(key, on)| (key.as_str(), !on)).collect();
        // (One that is on in the game is pressed to be off.)
        let pressed = |i: &Item| set(&i.param).is_some_and(|v| if (i.own - i.value).abs() < 1e-3 { v.abs() < 1e-3 } else { (v - i.value).abs() < 1e-3 });
        puts.extend(all().filter(|i| pressed(i)).flat_map(|i| &i.parts).map(|(key, on)| (key.as_str(), *on)));
        puts
    }

    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }
    pub fn is_held(&self) -> bool {
        self.held
    }

    /// What the worker found, once a frame.
    pub fn take(&mut self) {
        let State::Reading(said, _) = &self.is else { return };
        match said.try_recv() {
            Ok(Some((rows, more))) => self.is = State::There(rows, more),
            Ok(None) => self.is = State::Failed,
            Err(_) => {}
        }
    }

    pub fn open(&mut self, ctx: &egui::Context, of: &str, file: Stamp, read: Option<Read>) {
        *self = Self { of: of.into(), file, is: State::Nowhere, ..Self::default() };
        let Some(read) = read else { return };
        let (says, said) = channel();
        let (cancel, wake, began) = (Arc::new(AtomicBool::new(false)), ctx.clone(), Instant::now());
        let stop = Stop(cancel.clone());
        let started = orbiters_core::threads::start("home-character-menu", move || {
            let found = read(cancel.clone());
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let _ = says.send(match found {
                Ok(menu) => {
                    let (rows, more) = rows(&menu);
                    log_info!("home character: {n} of {all} controls of its own menu can be set, read in {ms} ms", n = rows.len(), all = menu.controls.len(), ms = began.elapsed().as_millis()); // i18n: not shown (the log)
                    for (why, n) in &menu.why {
                        log_info!("home character: of its own menu {n} are not read whole: {why}", n = n, why = orbiters_core::app_log::Word(why)); // i18n: not shown (the log)
                    }
                    Some((rows, more))
                }
                Err(e) => {
                    log_info!("home character: its own menu could not be read: {why:#}", why = orbiters_core::app_log::readable(e)); // i18n: not shown (the log)
                    None
                }
            });
            wake.request_repaint();
        });
        self.is = if started { State::Reading(said, stop) } else { State::Failed };
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn shown(&self) -> Shown<'_> {
        match &self.is {
            State::Closed => Shown::Closed,
            State::Reading(..) => Shown::Reading,
            State::Nowhere => Shown::Nowhere,
            State::Failed => Shown::Failed,
            State::There(rows, more) => Shown::There(rows, *more),
        }
    }

    /// This one, whoever wears what (the screenshot review); none: it is being read.
    pub fn stage(&mut self, menu: Option<Read_>) {
        let (_, never) = channel();
        let is = match &menu {
            Some(m) => {
                let (rows, more) = rows(m);
                State::There(rows, more)
            }
            None => State::Reading(never, Stop(Arc::default())),
        };
        *self = Self { staged: true, is, ..Self::default() };
    }
}

impl Menu {
    pub fn stage_nowhere(&mut self) {
        *self = Self { staged: true, is: State::Nowhere, ..Self::default() };
    }
}

/// A name as one reads it: without the signs that colour it in the game's menu.
fn plain(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some(a) = rest.find('<') {
        let Some(b) = rest[a..].find('>') else { break };
        // (Only what is such a sign: "<3" is none.)
        let sign = rest[a + 1..a + b].trim_start_matches('/');
        let is = sign.starts_with(|c: char| c.is_ascii_alphabetic() || c == '#');
        out.push_str(&rest[..a]);
        if !is {
            out.push_str(&rest[a..=a + b]);
        }
        rest = &rest[a + b + 1..];
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The list one sees: first what the menu has at once, then menu by menu as they come in it. A menu whose switches all set one
/// parameter, or several such in one menu, are one choice. And whether something of it is not understood.
fn rows(menu: &Read_) -> (Vec<Row>, bool) {
    let more = menu.controls.iter().any(|c| c.reads == Reads::Not);
    let mut seen = std::collections::HashSet::new();
    // By menu, in the order of their first control.
    let mut menus: Vec<(Vec<String>, Vec<&Control>)> = vec![];
    for c in menu.controls.iter().filter(|c| matches!(c.reads, Reads::Whole | Reads::Part)) {
        let Some((_, folder)) = c.path.split_last() else { continue };
        // (Some menus have the same control twice, in "favourites".)
        if !seen.insert((c.param.as_str(), c.value.to_bits(), c.kind == Kind::Slider)) {
            continue;
        }
        let folder: Vec<String> = folder.iter().map(|f| plain(f)).filter(|f| !f.is_empty()).collect();
        match menus.iter_mut().find(|m| m.0 == folder) {
            Some(m) => m.1.push(c),
            None => menus.push((folder, vec![c])),
        }
    }
    menus.sort_by_key(|m| !m.0.is_empty());
    let mut rows = vec![];
    for (folder, all) in menus {
        let mut of = HashMap::<&str, usize>::new();
        all.iter().filter(|c| c.kind != Kind::Slider).for_each(|c| *of.entry(&c.param).or_default() += 1);
        let mut done = std::collections::HashSet::new();
        for c in &all {
            let name = |c: &Control| Some(plain(c.path.last().map_or("", String::as_str))).filter(|n| !n.is_empty()).unwrap_or_else(|| last(&c.param));
            let item = |c: &Control| Item { name: name(c), param: c.param.clone(), value: c.value, own: c.now, parts: c.parts.clone(), brings: c.brings.clone() };
            let row = |under: &[String], name: String, is: Is, partly: bool| Row { under: under.join(IN), name, is, partly };
            let partly = c.reads == Reads::Part;
            if c.kind == Kind::Slider {
                rows.push(row(&folder, name(c), Is::Slider(item(c)), partly));
            } else if of[c.param.as_str()] < 2 {
                rows.push(row(&folder, name(c), Is::Switch(item(c)), partly));
            } else if done.insert(c.param.as_str()) {
                let choices: Vec<&&Control> = all.iter().filter(|x| x.kind != Kind::Slider && x.param == c.param).collect();
                let partly = choices.iter().any(|x| x.reads == Reads::Part);
                let is = Is::Choice(choices.iter().map(|x| item(x)).collect());
                // (The menu is this choice: it has its name.)
                match folder.split_last().filter(|_| choices.len() == all.len()) {
                    Some((own, above)) => rows.push(row(above, own.clone(), is, partly)),
                    None => rows.push(row(&folder, last(&c.param), is, partly)),
                }
            }
        }
    }
    // (A menu that is one choice belongs with the others of the menu it is in, and those of the first one come first.)
    let mut order: Vec<String> = vec![String::new()];
    rows.iter().for_each(|r| if !order.contains(&r.under) { order.push(r.under.clone()) });
    rows.sort_by_key(|r| order.iter().position(|o| *o == r.under));
    (rows, more)
}

/// A parameter's own name, without the folders it is kept in.
fn last(param: &str) -> String {
    param.rsplit('/').next().unwrap_or(param).replace('_', " ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_projects::character::Shows;

    pub(super) fn control(path: &[&str], kind: Kind, param: &str, value: f32, reads: Reads) -> Control {
        Control { path: path.iter().map(|p| p.to_string()).collect(), kind, param: param.into(), value, now: 0.0, reads, shows: Shows::default(), parts: vec![], brings: Brings::default() }
    }

    #[test]
    fn a_menu_is_read_as_a_person_would_name_what_is_in_it() {
        use Kind::{Slider, Switch};
        use Reads::{Not, Part, Unseen, Whole};
        let menu = Read_ {
            controls: vec![
                control(&["Clothes", "<color=#ff0>Hoodie</color>"], Switch, "Hoodie", 1.0, Whole),
                control(&["Clothes", "Collar"], Switch, "Collar", 1.0, Part),
                control(&["Colors", "Eyes", "Green"], Switch, "EyeColor", 1.0, Whole),
                control(&["Colors", "Eyes", "Blue"], Switch, "EyeColor", 2.0, Whole),
                control(&["Colors", "Fur hue"], Slider, "Hue", 1.0, Whole),
                control(&["Lamp"], Switch, "Lamp", 1.0, Whole),
                control(&["Favourites", "Hoodie"], Switch, "Hoodie", 1.0, Whole),
                control(&["Sounds", "Horn"], Switch, "Horn", 1.0, Unseen),
                control(&["I <3 you"], Switch, "Heart", 1.0, Not),
            ],
            ..Default::default()
        };
        let (rows, more) = rows(&menu);
        let said: Vec<(&str, &str)> = rows.iter().map(|r| (r.under.as_str(), r.name.as_str())).collect();
        assert_eq!(said, [("", "Lamp"), ("Clothes", "Hoodie"), ("Clothes", "Collar"), ("Colors", "Eyes"), ("Colors", "Fur hue")]);
        assert!(more && rows[2].partly && !rows[1].partly);
        let Is::Choice(eyes) = &rows[3].is else { panic!("{:?}", rows[3]) };
        assert_eq!(eyes.iter().map(|i| (i.name.as_str(), i.value)).collect::<Vec<_>>(), [("Green", 1.0), ("Blue", 2.0)]);
        // By its own name, its menu's, and one of its choices'.
        assert_eq!(rows.iter().filter(|r| r.found("blue")).count(), 1);
        assert_eq!(rows.iter().filter(|r| r.found("colors")).count(), 2);
    }

    #[test]
    fn what_a_switch_puts_on_is_known_before_the_avatar_is_read_again() {
        let on = |mut c: Control, now: f32, parts: &[(&str, bool)]| {
            (c.now, c.parts) = (now, parts.iter().map(|(k, on)| (k.to_string(), *on)).collect());
            c
        };
        let all = |path: &[&str], param: &str, value: f32| control(path, Kind::Switch, param, value, Reads::Whole);
        let mut menu = Menu::default();
        menu.stage(Some(Read_ {
            controls: vec![
                on(all(&["Hat"], "Hat", 1.0), 1.0, &[("Hat", false)]),
                on(all(&["Shoes", "Boots"], "Shoes", 1.0), 0.0, &[("Boots", true), ("Socks", false)]),
                on(all(&["Shoes", "Heels"], "Shoes", 2.0), 0.0, &[("Heels", true)]),
            ],
            ..Default::default()
        }));
        let puts = |set: &[(&str, f32)]| {
            let set = set.to_vec();
            let mut all: Vec<(String, bool)> = menu.puts(&move |p| set.iter().find(|s| s.0 == p).map(|s| s.1)).into_iter().map(|(k, on)| (k.to_string(), on)).collect();
            all.sort();
            all.into_iter().filter(|p| p.1).map(|p| p.0).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(puts(&[]), "Hat Socks");
        assert_eq!(puts(&[("Hat", 0.0)]), "Socks");
        assert_eq!(puts(&[("Shoes", 1.0)]), "Boots Hat");
        assert_eq!(puts(&[("Shoes", 2.0), ("Hat", 0.0)]), "Heels Socks");
    }

    #[test]
    fn what_is_set_with_a_switch_is_that_of_the_way_it_is_pressed() {
        let brought = |param: &str| Brought { param: param.into(), to: 0.0, own: 1.0 };
        let brings = Brings { on: vec![brought("Dress")], off: vec![brought("Shoes")] };
        let item = Item { name: "Coat".into(), param: "Coat".into(), value: 2.0, own: 0.0, parts: vec![], brings };
        let said = |to: f32| item.brings(to).iter().map(|b| b.param.as_str()).collect::<String>();
        assert_eq!((said(2.0), said(0.0), said(1.0)), ("Dress".to_owned(), "Shoes".to_owned(), String::new()));
    }

    #[test]
    fn names_lose_only_what_colours_them() {
        assert_eq!(plain("<b>Long  <size=20>ears</size></b>"), "Long ears");
        assert_eq!(plain("I <3 you"), "I <3 you");
        assert_eq!(plain("a <3 b> c"), "a <3 b> c");
        assert_eq!(last("Outfit/Coat_Long"), "Coat Long");
    }
}
