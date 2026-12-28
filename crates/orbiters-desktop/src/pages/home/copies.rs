//! "Which project is this avatar in?": for an avatar whose upload none of this computer's Unity projects has, or that several have,
//! the person says which copy stands on Home ([`crate::home_character::copies`] keeps it). First the project, those that look like
//! it first, then the avatar in it: those uploaded from it and those that never were. Files are only read, on workers.

use crate::home_character::Host;
use egui::{pos2, vec2, Align2, CursorIcon, Id, Rect, Sense, Ui};
use orbiters_i18n::{mark, tr};
use orbiters_projects::character::Source;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Variant};
use orbiters_ui::icons;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub const TITLE: &str = mark("Which one is this avatar?");
const ROW_H: f32 = 52.0;
const ROW_GAP: f32 = 6.0;
/// More rows than this are searched through.
const SEARCHED_FROM: usize = 9;

/// A project one may choose.
#[derive(Clone, Debug, PartialEq)]
struct Project {
    path: PathBuf,
    name: String,
    /// Its avatars that are this very upload, and all of them.
    same: usize,
    avatars: usize,
    /// A name in it is about this avatar's.
    near: bool,
    modified: u64,
}

/// A copy of an avatar in the project chosen.
#[derive(Clone, Debug, PartialEq)]
struct Copy {
    source: Source,
    name: String,
    file: String,
    same: bool,
    near: bool,
    modified: u64,
}

/// What a worker lists; it stops when this is let go of.
struct Listing<T> {
    rx: Receiver<Vec<T>>,
    list: Option<Vec<T>>,
    stop: Arc<AtomicBool>,
}

impl<T> Drop for Listing<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl<T: Send + 'static> Listing<T> {
    fn new(ctx: &egui::Context, name: &'static str, work: impl FnOnce(&AtomicBool) -> Vec<T> + Send + 'static) -> Self {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (ctx, stopped) = (ctx.clone(), stop.clone());
        orbiters_core::threads::start(name, move || {
            let _ = tx.send(work(&stopped));
            ctx.request_repaint();
        });
        Self { rx, list: None, stop }
    }
    fn there(list: Vec<T>) -> Self {
        Self { rx: channel().1, list: Some(list), stop: Arc::default() }
    }
    fn take(&mut self) -> Option<&[T]> {
        if let Ok(list) = self.rx.try_recv() {
            self.list = Some(list);
        }
        self.list.as_deref()
    }
}

/// The dialog, while it is up.
pub struct Picker {
    serial: u64,
    origin: Rect,
    avatar: String,
    name: String,
    projects: Listing<Project>,
    inside: Option<(Project, Listing<Copy>)>,
    search: String,
}

fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Whether two names are about the same: one in the other, or a longer word of both.
fn near(a: &str, b: &str) -> bool {
    let (x, y) = (plain(a), plain(b));
    if x.chars().count() < 3 || y.chars().count() < 3 {
        return false;
    }
    let words = |s: &str| s.split(|c: char| !c.is_alphanumeric()).map(plain).filter(|w| w.chars().count() >= 3 && !matches!(w.as_str(), "avatar" | "avatars" | "final" | "test" | "copy" | "vrchat" | "the" | "new" | "old" | "and")).collect::<Vec<_>>();
    x.contains(&y) || y.contains(&x) || words(a).iter().any(|w| words(b).contains(w))
}

/// The projects as they are offered: those with this upload, those whose names are near its, then the ones worked in last.
fn offered(avatar: &str, name: &str, projects: &[orbiters_projects::discovery::Project]) -> Vec<Project> {
    let mut all: Vec<Project> = projects
        .iter()
        .filter(|p| !p.missing)
        .map(|p| Project {
            path: p.path.clone(),
            name: p.name.clone(),
            same: p.avatars.iter().filter(|a| a.id == avatar).count(),
            avatars: p.avatars.len(),
            near: near(name, &p.name) || p.avatars.iter().any(|a| near(name, &a.name)),
            modified: p.modified,
        })
        .collect();
    all.sort_by_key(|p| std::cmp::Reverse((p.same > 0, p.near, p.modified)));
    all
}

fn copies(avatar: &str, name: &str, project: &std::path::Path, stop: &AtomicBool) -> Vec<Copy> {
    let mut all: Vec<Copy> = orbiters_projects::avatars::every_copy(project, stop)
        .into_iter()
        .map(|a| {
            let file = project.join(&a.scene);
            let modified = file.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            let (same, near) = (a.id == avatar, near(name, &a.name));
            Copy { source: Source { project: project.into(), scene_or_prefab: file, object: a.path, avatar_id: a.id }, name: a.name, file: a.scene.trim_start_matches("Assets/").to_string(), same, near, modified }
        })
        .collect();
    all.sort_by_key(|c| std::cmp::Reverse((c.same, c.near, c.modified)));
    all
}

/// One to press: a name, what is said of it, and a tag. Whether it was pressed.
fn row(ui: &mut Ui, id: Id, glyph: &str, name: &str, says: &str, tag: Option<&str>, on: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    ui.add_space(ROW_GAP);
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let ctx = ui.ctx().clone();
    widgets::note_control(&ctx, name, rect, true);
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY).clamp(0.0, 1.0);
    let p = ui.painter();
    widgets::frame(p, rect, 13.0, theme::mix(theme::surface_soft(), theme::surface_strong(), 0.35 + 0.5 * hover));
    widgets::icon(p, pos2(rect.left() + 25.0, rect.center().y), glyph, 18.0, if on || tag.is_some() { theme::accent() } else { theme::fg_3() });
    let mut right = rect.right() - 16.0;
    if on {
        widgets::icon(p, pos2(right - 7.0, rect.center().y), icons::CHECK, 15.0, theme::accent());
        right -= 26.0;
    }
    if let Some(tag) = tag {
        let t = Txt::new(tag, 11.5).weight(weight::MEDIUM).color(theme::accent());
        let w = widgets::text_size(ui, &t).x.min(rect.width() * 0.4);
        widgets::text_truncated(p, pos2(right, rect.center().y), Align2::RIGHT_CENTER, &t, w);
        right -= w + 14.0;
    }
    let left = rect.left() + 48.0;
    widgets::text_truncated(p, pos2(left, rect.top() + 18.0), Align2::LEFT_CENTER, &Txt::new(name, 13.5).weight(weight::MEDIUM), right - left);
    widgets::text_truncated(p, pos2(left, rect.top() + 36.0), Align2::LEFT_CENTER, &Txt::new(says, 12.0).color(theme::fg_3()), right - left);
    let pressed = widgets::activated(&resp);
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(format!("{name}\n{says}"));
    pressed
}

impl Picker {
    pub fn open(ctx: &egui::Context, avatar: &str, name: &str, origin: Rect) -> Self {
        let (a, n) = (avatar.to_string(), name.to_string());
        let projects = Listing::new(ctx, "home-copies", move |_| offered(&a, &n, &orbiters_projects::discovery::cached().projects));
        Self { serial: ctx.cumulative_pass_nr(), origin, avatar: avatar.into(), name: name.into(), projects, inside: None, search: String::new() }
    }

    /// Made-up projects (the screenshot review); `inside`: the first of them is looked into.
    pub fn stand_in(ctx: &egui::Context, avatar: &str, name: &str, origin: Rect, inside: bool) -> Self {
        let project = |i: usize, name: &str, same, avatars, near| Project { path: format!("D:/Unity/{name}").into(), name: name.into(), same, avatars, near, modified: 100 - i as u64 };
        let list = vec![project(0, "Fox 2026", 0, 3, true), project(1, "Summer outfits", 0, 5, false), project(2, "Old avatars", 0, 12, false), project(3, "Commissions", 0, 1, false)];
        let copy = |name: &str, file: &str, same, id: &str| Copy { source: Source { project: "D:/Unity/Fox 2026".into(), scene_or_prefab: file.into(), object: name.into(), avatar_id: id.into() }, name: name.into(), file: file.into(), same, near: true, modified: 0 };
        let inside = inside.then(|| (list[0].clone(), Listing::there(vec![copy("Fox", "Scenes/Fox.unity", false, "avtr_1"), copy("Fox (small ears)", "Scenes/Fox.unity", false, ""), copy("Fox winter", "Prefabs/Fox winter.prefab", false, "")])));
        Self { serial: ctx.cumulative_pass_nr(), origin, avatar: avatar.into(), name: name.into(), projects: Listing::there(list), inside, search: String::new() }
    }

    /// The dialog, once a frame. False once it is closed.
    pub fn show(&mut self, ctx: &egui::Context, host: &mut Host) -> bool {
        let id = Id::unique(("home-copies", self.serial));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let chosen_by_hand = host.is_chosen(&self.avatar);
        let shown = host.source().cloned();
        let subtitle = match &self.inside {
            Some((p, _)) => orbiters_i18n::tr!("Choose the avatar in {project}.", project = p.name),
            None => match self.name.trim() {
                "" => tr("Choose the Unity project it is in.").to_string(),
                name => orbiters_i18n::tr!("Choose the Unity project {avatar} is in.", avatar = name),
            },
        };
        let (mut into, mut take, mut back, mut close) = (None, None, false, false);
        let Self { projects, inside, search, avatar, name, .. } = self;
        let response = Dialog::new(id, self.origin, tr(TITLE)).glyph(icons::CUBE).subtitle(&subtitle).width(560.0).least(300.0).footer(true).show(ctx, |ui, part| match part {
            Part::Body => {
                let quiet = |ui: &mut Ui, words: &str| {
                    ui.add_space(18.0);
                    crate::pages::auto_accept::para(ui, words, 13.0, theme::fg_3());
                };
                let hunt = plain(search);
                let found = |name: &str, more: &str| hunt.is_empty() || plain(name).contains(&hunt) || plain(more).contains(&hunt);
                let mut field = |ui: &mut Ui, count: usize, hint: &str, search: &mut String| {
                    if count >= SEARCHED_FROM {
                        widgets::search_field_clearable(ui, "home-copies-search", search, hint, ui.available_width());
                        ui.add_space(10.0);
                    }
                };
                match inside {
                    Some((_, list)) => match list.take() {
                        None => quiet(ui, tr("Looking through its scenes and prefabs…")),
                        Some([]) => quiet(ui, tr("There is no avatar in this project.")),
                        Some(all) => {
                            field(ui, all.len(), tr("Search avatars"), search);
                            for (i, c) in all.iter().enumerate().filter(|(_, c)| found(&c.name, &c.file)) {
                                let says = match c.modified {
                                    0 => c.file.clone(),
                                    at => format!("{} · {}", c.file, crate::pages::ago(ui.ctx(), at, now)),
                                };
                                let on = shown.as_ref() == Some(&c.source);
                                if row(ui, id.with(("copy", i)), icons::PERSON, &c.name, &says, c.same.then(|| tr("The same upload")), on) {
                                    take = Some(c.source.clone());
                                }
                            }
                        }
                    },
                    None => match projects.take() {
                        None => quiet(ui, tr("Looking for your Unity projects…")),
                        Some([]) => quiet(ui, tr("No Unity project was found on this computer. Open Unity projects once, so that N4N0 looks for them.")),
                        Some(all) => {
                            field(ui, all.len(), tr("Search projects"), search);
                            for (i, p) in all.iter().enumerate().filter(|(_, p)| found(&p.name, &p.path.to_string_lossy())) {
                                let says = orbiters_i18n::tr!("Avatars uploaded from it: {count}", count = p.avatars);
                                let tag = (p.same > 0).then(|| tr("Has this avatar"));
                                if row(ui, id.with(("project", i)), icons::CUBE, &p.name, &says, tag, false) {
                                    into = Some(p.clone());
                                }
                            }
                        }
                    },
                }
            }
            Part::Footer => {
                close |= widgets::activated(&Button::new(tr("Cancel")).variant(Variant::Ghost).id_salt("home-copies-cancel").show(ui));
                if inside.is_some() {
                    back = widgets::activated(&Button::new(tr("Back")).variant(Variant::Ghost).id_salt("home-copies-back").show(ui));
                } else if chosen_by_hand && widgets::activated(&Button::new(tr("Let N4N0 choose")).variant(Variant::Ghost).id_salt("home-copies-auto").show(ui)) {
                    host.choose_copy(avatar, None);
                    close = true;
                }
            }
        });
        if let Some(p) = into {
            let (a, n, path) = (avatar.clone(), name.clone(), p.path.clone());
            *inside = Some((p, Listing::new(ctx, "home-copies", move |stop| copies(&a, &n, &path, stop))));
            search.clear();
        }
        if back {
            *inside = None;
            search.clear();
        }
        if let Some(source) = take {
            host.choose_copy(avatar, Some(source));
            close = true;
        }
        if close {
            dialog::close(ctx, id);
        }
        !response.closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The project with this upload first, then one of about its name, then the one worked in last.
    #[test]
    fn the_likeliest_project_comes_first() {
        let project = |name: &str, modified, avatars: &[(&str, &str)]| {
            let avatars = avatars.iter().map(|(id, name)| orbiters_projects::avatars::Avatar { id: (*id).into(), name: (*name).into(), ..Default::default() }).collect();
            orbiters_projects::discovery::Project { path: name.into(), name: name.into(), modified, avatars, ..Default::default() }
        };
        let all = [project("Summer", 9, &[]), project("Things", 1, &[("avtr_b", "Snow Leopard v3")]), project("Older", 2, &[("avtr_a", "x")])];
        let order: Vec<_> = offered("avtr_a", "Snow Leopard", &all).into_iter().map(|p| p.name).collect();
        assert_eq!(order, ["Older", "Things", "Summer"]);
    }

    #[test]
    fn names_are_near_when_they_are_about_the_same() {
        assert!(near("Snow Leopard v4", "snowleopard") && near("Fox_Final", "My Fox"));
        assert!(near("Fox summer", "Summer outfits") && near("Kitsune (Copy)", "Kitsune"));
        for (a, b) in [("", "Fox"), ("Avatar 1", "Avatar 2"), ("v2", "v2 of all"), ("Final test", "Test final copy of it")] {
            assert!(!near(a, b), "{a} {b}");
        }
    }
}
