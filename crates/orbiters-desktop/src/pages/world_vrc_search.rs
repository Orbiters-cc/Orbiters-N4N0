//! A world's page, VRC Search's part (batch 1202 round 2): what VRC Search (search.vrcwwt.com) knows of the world beyond
//! VRChat's own fields (its themes, the languages of its text, platforms, favourites and visits, its favourites-to-visits
//! share), linked to the world's page there, and "Worlds like this" (its VibeDive recommendations: shared themes and what
//! the same players favourite). Read through Orbiters as the member signed in there (`orbiters_core::vrc_search`): Orbiters
//! asks VRC Search once for every app, within its limit. Other people's text: shown, links opened on a press only.

use super::{sharing, Job};
use crate::worlds::{Picture, Pictures};
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_core::account::Server;
use orbiters_core::vrc_search::{Found, Like, WorldData, Why, SITE};
use orbiters_i18n::{tr, tr_n};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Size, Variant};
use orbiters_ui::icons;

/// Worlds like this one shown at most.
const LIKE_SHOWN: usize = 6;

/// VRC Search's part of one world's page.
#[derive(Default)]
pub struct VrcWorld {
    data_job: Job<Result<Option<WorldData>, Why>>,
    data: Option<Result<Option<WorldData>, Why>>,
    like_job: Job<Result<Vec<Found>, Why>>,
    like: Option<Result<Vec<Found>, Why>>,
    asked: bool,
    /// Screenshots: made-up answers, nothing asked.
    fixture: bool,
}

/// What a press asked for.
pub enum Act {
    Url(String),
}

fn member_call<T: Send + 'static>(ctx: &egui::Context, server: Server, f: impl FnOnce(orbiters_core::account::Api, String) -> anyhow::Result<T> + Send + 'static) -> Job<Result<T, Why>> {
    let member = crate::member::reading(server);
    Job::spawn(ctx, move || match member {
        Some(m) => {
            let (api, token) = m.api();
            f(api, token).map_err(|e| Why::of(&e))
        }
        None => Err(Why::SignIn),
    })
}

impl VrcWorld {
    /// Screenshots' made-up answers are shown.
    pub fn staged(&self) -> bool {
        self.fixture
    }

    pub fn busy(&self) -> bool {
        self.data_job.running() || self.like_job.running()
    }

    /// Screenshots: VRC Search's data of `world_id` and worlds like it, invented.
    pub fn stage(&mut self, world_id: &str) {
        self.fixture = true;
        self.asked = true;
        self.data = Some(Ok(Some(WorldData {
            world_id: world_id.into(),
            themes: vec!["cozy".into(), "rain".into(), "night".into(), "cafe".into()],
            languages: vec!["eng".into(), "jpn".into()],
            platforms: vec!["windows".into(), "android".into()],
            visits: Some(184_000),
            favorites: Some(12_400),
            vf_ratio: Some(0.067),
            url: format!("{SITE}worlds/{world_id}/"),
            ..Default::default()
        })));
        let like = |n: u32, name: &str, author: &str, shared: &[&str]| Found {
            world: orbiters_core::maps::World { world_id: format!("wrld_00000000-0000-4000-8000-0000000000{n:02}"), name: name.into(), author_name: Some(author.into()), ..Default::default() },
            data: WorldData { shared_themes: shared.iter().map(|s| s.to_string()).collect(), visits: Some(9_000 * n as u64), url: format!("{SITE}worlds/x{n}/"), ..Default::default() },
        };
        // i18n: not shown (screenshots' made-up worlds)
        self.like = Some(Ok(vec![like(11, "Lantern Rain Café", "Pretend Builder", &["cozy", "rain"]), like(12, "Moonlit Reading Room", "Imaginary Studio", &["cozy", "night"]), like(13, "Drizzle Rooftops", "Made-up Maker", &["rain"])]));
    }

    fn poll(&mut self) {
        if let Some(r) = self.data_job.take() {
            self.data = Some(r);
        }
        if let Some(r) = self.like_job.take() {
            self.like = Some(r);
        }
    }

    /// Draws the section `width` wide; what was pressed.
    pub fn show(&mut self, ui: &mut Ui, world_id: &str, server: Server, width: f32, pictures: Option<&mut Pictures>) -> Option<Act> {
        let ctx = ui.ctx().clone();
        self.poll();
        if !self.asked && !self.fixture {
            self.asked = true;
            let ids = vec![world_id.to_string()];
            let id = world_id.to_string();
            self.data_job = member_call(&ctx, server, move |api, token| Ok(api.vrc_search_worlds(&token, &ids)?.items.into_iter().find(|d| d.world_id == id)));
        }
        let mut act = None;
        let wid = Id::unique(("world-vrc-search", world_id));
        // Title, with the credit VRC Search asks for as a link.
        let (title, _) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
        let p = ui.painter().clone();
        widgets::text(&p, pos2(title.left(), title.top() + 12.0), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(tr("Themes and numbers")), 18.0).weight(weight::SEMIBOLD));
        let credit = tr("Data from VRC Search");
        let cw = widgets::text_size(ui, &Txt::new(credit, 12.5)).x;
        let cr = Rect::from_min_size(pos2(title.left(), title.top() + 26.0), vec2(cw, 18.0));
        let resp = ui.interact(cr, wid.with("credit"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        widgets::text(&p, pos2(cr.left(), cr.center().y), Align2::LEFT_CENTER, &Txt::new(credit, 12.5).color(if resp.hovered() { theme::fg_2() } else { theme::fg_3() }));
        if widgets::pressed(&resp) {
            act = Some(Act::Url(SITE.into()));
        }
        ui.add_space(6.0);
        match &self.data {
            None => {
                let (r, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
                orbiters_ui::feedback::shimmer(ui.painter(), Rect::from_min_size(r.min, vec2(width.min(420.0), 28.0)), 14.0);
            }
            Some(Err(why)) => quiet(ui, width, &why_text(why)),
            Some(Ok(None)) => quiet(ui, width, &tr("VRC Search doesn't list this world yet.")),
            Some(Ok(Some(d))) => {
                let d = d.clone();
                chips(ui, &d, width);
                ui.add_space(10.0);
                let mut numbers: Vec<String> = Vec::new();
                if let Some(f) = d.favorites {
                    numbers.push(tr_n("{count} favorite", "{count} favorites", f).replace(&f.to_string(), &super::worlds::compact(f)));
                }
                if let Some(v) = d.visits {
                    numbers.push(tr_n("{count} visit", "{count} visits", v).replace(&v.to_string(), &super::worlds::compact(v)));
                }
                if let Some(r) = d.vf_ratio {
                    numbers.push(tr!("{percent} % of visitors favorite it", percent = format!("{:.1}", r * 100.0)));
                }
                let (r, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
                let b = Button::new(tr("Open on VRC Search")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Ghost).size(Size::Sm).id_salt(wid.with("open"));
                let bw = b.desired_width(ui);
                widgets::text_truncated(ui.painter(), pos2(r.left(), r.center().y), Align2::LEFT_CENTER, &Txt::new(numbers.join(" · "), 13.0).color(theme::fg_2()), width - bw - 16.0);
                if sharing::pressed(b.show_at(ui, Rect::from_min_size(pos2(r.right() - bw, r.top()), vec2(bw, 32.0)))) {
                    act = Some(Act::Url(d.url.clone()));
                }
            }
        }
        // Worlds like this one.
        ui.add_space(14.0);
        let (r, _) = ui.allocate_exact_size(vec2(width, 36.0), Sense::hover());
        let running = self.like_job.running();
        let b = Button::new(if running { tr("Finding worlds like this one…") } else { tr("Worlds like this") })
            .icon(icons::SPARKLE)
            .variant(Variant::Secondary)
            .size(Size::Sm)
            .enabled(!running)
            .id_salt(wid.with("like"));
        let bw = b.desired_width(ui);
        if sharing::pressed(b.show_at(ui, Rect::from_min_size(r.min, vec2(bw, 34.0)))) && !self.fixture {
            let like = Like { worlds: vec![world_id.to_string()], ..Default::default() };
            self.like_job = member_call(&ctx, server, move |api, token| api.vrc_search_like(&token, &like));
        }
        widgets::text_truncated(
            ui.painter(),
            pos2(r.left() + bw + 12.0, r.center().y),
            Align2::LEFT_CENTER,
            &Txt::new(tr("VibeDive's picks: shared themes and what the same players favorite"), 12.0).color(theme::fg_3()),
            width - bw - 12.0,
        );
        match &self.like {
            None => {}
            Some(Err(why)) => {
                ui.add_space(8.0);
                quiet(ui, width, &why_text(why));
            }
            Some(Ok(list)) if list.is_empty() => {
                ui.add_space(8.0);
                quiet(ui, width, &tr("VRC Search found no world like this one."));
            }
            Some(Ok(list)) => {
                ui.add_space(10.0);
                let list = list.clone();
                let mut pictures = pictures;
                for (i, f) in list.iter().take(LIKE_SHOWN).enumerate() {
                    let tex = f.world.thumbnail_url.as_ref().filter(|u| u.starts_with("https://")).and_then(|u| {
                        pictures.as_deref_mut().and_then(|p| p.get(&ctx, &Picture::Remote { world_id: format!("vrcsearch-{}", f.world.world_id), url: u.clone(), large: false }))
                    });
                    if let Some(u) = row(ui, wid.with(("row", i)), f, tex.as_ref(), width) {
                        act = Some(Act::Url(u));
                    }
                    ui.add_space(8.0);
                }
            }
        }
        act
    }
}

fn why_text(why: &Why) -> String {
    match why {
        Why::Off => tr("Orbiters' server doesn't offer VRC Search yet.").into(),
        Why::SignIn => tr("Sign in to Orbiters to see what VRC Search knows of this world.").into(),
        Why::Busy(_) => tr("VRC Search is busy for everyone right now: try again in a minute.").into(),
        Why::Paused => tr("VRC Search changed its terms: paused until Orbiters has read them.").into(),
        Why::Unreachable(w) => tr!("could not be reached: {why}", why = w),
    }
}

fn quiet(ui: &mut Ui, width: f32, text: &str) {
    let g = ui.painter().layout_job(Txt::new(text, 13.0).color(theme::fg_3()).job(width));
    let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, theme::fg_3());
}

/// Its themes, languages and platforms as chips.
fn chips(ui: &mut Ui, d: &WorldData, width: f32) {
    let mut facts: Vec<(&str, String)> = d.themes.iter().map(|t| (icons::TAG, t.clone())).collect();
    if !d.languages.is_empty() {
        facts.push((icons::TRANSLATE, d.languages.iter().map(|c| super::event_sources::language_name(c)).collect::<Vec<_>>().join(", ")));
    }
    if !d.platforms.is_empty() {
        let names: Vec<String> = d.platforms.iter().map(|p| super::event_sources::platform_name(if p == "windows" { "standalonewindows" } else { p })).collect();
        facts.push((icons::DESKTOP, names.join(", ")));
    }
    if facts.is_empty() {
        return;
    }
    let widths: Vec<f32> = facts.iter().map(|(_, t)| (widgets::text_size(ui, &Txt::new(t, 12.5)).x + 46.0).min(width)).collect();
    let (at, h) = widgets::flow(&widths, width, 28.0, 8.0);
    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let p = ui.painter().clone();
    for (i, (glyph, label)) in facts.iter().enumerate() {
        let fr = Rect::from_min_size(r.min + at[i], vec2(widths[i], 28.0));
        p.rect_filled(fr, theme::radius(14.0), theme::white(0.06));
        widgets::icon(&p, pos2(fr.left() + 20.0, fr.center().y), glyph, 13.0, theme::fg_3());
        widgets::text_truncated(&p, pos2(fr.left() + 33.0, fr.center().y), Align2::LEFT_CENTER, &Txt::new(label, 12.5).color(theme::fg_2()), fr.right() - fr.left() - 43.0);
    }
}

/// A world like this one: its picture, name, author and the themes it shares; pressed, its page on VRC Search.
fn row(ui: &mut Ui, id: Id, f: &Found, tex: Option<&egui::TextureHandle>, width: f32) -> Option<String> {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 64.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter().clone();
    widgets::frame(&p, r, 14.0, if resp.hovered() { theme::ink_800() } else { theme::surface_soft() });
    let thumb = Rect::from_min_size(pos2(r.left() + 10.0, r.top() + 8.0), vec2(85.0, 48.0));
    match tex {
        Some(t) => orbiters_ui::feedback::cover(&p, thumb, [8.0; 4], t, 1.0, 1.0),
        None => {
            p.rect_filled(thumb, theme::radius(8.0), widgets::name_color(&f.world.world_id).gamma_multiply(0.45));
            widgets::icon(&p, thumb.center(), icons::GLOBE, 16.0, theme::white(0.6));
        }
    }
    let x = thumb.right() + 14.0;
    let room = r.right() - x - 40.0;
    widgets::text_truncated(&p, pos2(x, r.top() + 20.0), Align2::LEFT_CENTER, &Txt::new(&f.world.name, 14.0).weight(weight::SEMIBOLD), room);
    let mut under: Vec<String> = Vec::new();
    if let Some(a) = &f.world.author_name {
        under.push(tr!("by {author}", author = a));
    }
    if !f.data.shared_themes.is_empty() {
        under.push(tr!("shares {themes}", themes = f.data.shared_themes.join(", ")));
    }
    widgets::text_truncated(&p, pos2(x, r.top() + 42.0), Align2::LEFT_CENTER, &Txt::new(under.join(" · "), 12.0).color(theme::fg_3()), room);
    widgets::icon(&p, pos2(r.right() - 22.0, r.center().y), icons::ARROW_SQUARE_OUT, 15.0, theme::fg_3());
    let _ = id;
    widgets::pressed(&resp).then(|| f.data.url.clone())
}
