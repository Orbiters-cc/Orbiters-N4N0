//! The store of automations (batch 1239; contracts `Docs/automations.md`, The store): what members publish, drawn as its blocks; one looked at
//! before it is added, turned off, onto the playground. Whether a member sees it is Orbiters' to say, once a visit.

use super::look::{self, Blocks, Sides};
use super::play::still::Still;
use super::share::{server, WIDE};
use super::travel::{self, adds, how_says, needs, to_choose, Adding, Here, How};
use crate::pages::auto_accept::{heading, para};
use crate::pages::{job_for, launcher, Cx, ForAccount, Job, Owner};
use crate::worlds::{Picture, Pictures};
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Rect, Sense, Ui};
use orbiters_core::automations_shared::{self as shared, Card, Cards, Likes, Looking, Sort, Version};
use orbiters_i18n::{tr, tr_ctx, tr_n};
use orbiters_n4n0_core::flows::document::{self, Document};
use orbiters_n4n0_core::flows::Flow;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::dialog::{self, Dialog, Part};
use orbiters_ui::popup::{self, Item};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets::{self, Button, Chip, Variant};
use orbiters_ui::{feedback, icons};
use std::collections::HashMap;

/// A card's blocks: the room for them, how large they are drawn, and what stands under them.
const HIGH: f32 = 158.0;
const ZOOM: f32 = 0.8;
const UNDER: f32 = 108.0;
const GAP: f32 = 14.0;
/// How long after the last letter it is searched.
const TYPES: f64 = 0.35;

/// What can be asked for: its name, and the blocks one of which an automation of it has.
fn kinds() -> [(&'static str, &'static [&'static str]); 6] {
    [
        (tr_ctx("automations", "All"), &[]),
        (tr("Friends"), &["start.friend", "start.someone", "start.invite_request", "start.invited", "check.friend", "check.favourite", "check.with_me", "check.present", "step.invite", "step.ask_invite", "step.bring"]),
        (tr("Worlds"), &["start.world", "start.into", "check.world", "check.access", "step.home"]),
        (tr("My status"), &["start.my_status", "check.my_status", "check.my_text", "step.status", "step.status_text", "step.status_asked", "step.bio"]),
        (tr("Avatar"), &["start.parameter", "check.avatar", "step.avatar", "step.state", "step.parameter"]),
        (tr("By the clock"), &["start.at", "start.every", "check.between", "check.days", "check.date"]),
    ]
}

fn sorts() -> [(&'static str, Sort); 3] {
    [(tr("Newest"), Sort::New), (tr("Most liked"), Sort::Liked), (tr("Most added"), Sort::Added)]
}

/// The version of N4N0 that runs every block `uses` names, when this one does not.
fn needs_newer(uses: &std::collections::BTreeMap<String, String>) -> Option<&str> {
    let number = |v: &str| v.split(['.', '-']).map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    uses.iter().filter(|(name, _)| !orbiters_n4n0_core::flows::form::has(name)).map(|(_, first)| first.as_str()).max_by_key(|v| number(v))
}

/// The picture of a block by its name (`step.discord@1`), where nothing more is known of it.
fn glyph_of(name: &str) -> &'static str {
    let (sort, block) = name.split('@').next().unwrap_or_default().split_once('.').unwrap_or_default();
    match (sort, block) {
        (_, "friend" | "favourite" | "with_me" | "present" | "absent" | "more_than" | "fewer_than") => icons::USERS,
        (_, "someone" | "invite" | "invited" | "invite_request" | "ask_invite" | "bring") => icons::USER_PLUS,
        (_, "at" | "every" | "between" | "days" | "date" | "wait") => icons::CLOCK,
        (_, "world" | "into" | "home" | "access") => icons::GLOBE,
        (_, "midi" | "parameter" | "switch") => icons::SLIDERS_HORIZONTAL,
        (_, "avatar" | "state") => icons::PERSON_ARMS_SPREAD,
        (_, "discord") => icons::DISCORD_LOGO,
        (_, "osc") => icons::BROADCAST,
        (_, "tell" | "status_text" | "bio" | "status" | "my_status" | "my_text") => icons::CHAT_CIRCLE_TEXT,
        (_, "press") => icons::PLAY,
        _ => icons::MAGIC_WAND,
    }
}

fn price(card: &Card) -> String {
    match &card.price {
        Some(p) if !p.free && p.cents > 0 => format!("{}.{:02} {}", p.cents / 100, p.cents % 100, p.currency), // i18n: not shown (an amount, written the same everywhere)
        _ => tr("Not for you to add").into(),
    }
}

/// One looked at.
struct Detail {
    id: Id,
    origin: Rect,
    card: Card,
    flows: Vec<Flow>,
    doc: Option<Document>,
    job: Job<ForAccount<anyhow::Result<(Card, Option<Result<Document, String>>, Likes)>>>,
    likes: Option<Likes>,
    liking: Job<ForAccount<anyhow::Result<Likes>>>,
    /// Tells Orbiters that it was added.
    adding: Job<()>,
    failed: Option<String>,
    copied: Option<f64>,
    drawn: Blocks,
}

type Asked = (String, usize, Sort, bool);

#[derive(Default)]
pub struct Tab {
    /// The visit it was asked in whether this member sees the store, and the answer.
    asked: Option<(u64, Owner)>,
    asking: Job<ForAccount<anyhow::Result<bool>>>,
    allowed: bool,
    query: String,
    typed: Option<f64>,
    kind: usize,
    sort: Sort,
    mine: bool,
    /// What the cards on show were asked for by.
    of: Option<Asked>,
    cards: Vec<Card>,
    total: u64,
    job: Job<ForAccount<(Asked, u64, anyhow::Result<Cards>)>>,
    failed: Option<String>,
    drawn: HashMap<u64, ((u32, u32), Option<Still>)>,
    pictures: Option<Pictures>,
    detail: Option<Detail>,
    serial: u64,
    /// Nothing is asked: it was staged (screenshots, tests).
    staged: bool,
}

impl Tab {
    /// The window is not seen: the cards' pictures go, and are read again where they are drawn next. Whether there were any.
    pub fn let_go_of_pictures(&mut self) -> bool {
        self.pictures.take().is_some()
    }

    /// Whether this member sees the store: asked once a visit, and nothing of another member's stays.
    pub fn allowed(&mut self, ctx: &egui::Context, cx: &Cx, owner: &Owner) -> bool {
        if self.staged {
            return true;
        }
        if self.asked.as_ref().is_some_and(|a| a.1 != *owner) {
            *self = Tab { serial: self.serial, ..Default::default() };
        }
        if self.asked.as_ref().is_none_or(|a| a.0 != cx.visit) && !owner.account.is_empty() {
            if let Some(member) = crate::member::reading(server(cx)) {
                self.asked = Some((cx.visit, owner.clone()));
                self.asking = job_for(ctx, owner, move || {
                    let (api, token) = member.api();
                    api.member_feature(&token, shared::STORE)
                });
            }
        }
        // (While Orbiters is away it stays as it was.)
        if let Some(Ok(allowed)) = self.asking.take().and_then(|a| a.take_for(Some(owner))) {
            self.allowed = allowed;
        }
        self.allowed
    }

    /// Whether it is still being asked whether this member sees it.
    pub fn asking(&self) -> bool {
        self.asked.is_none() || self.asking.running()
    }

    /// Cards on show, and one of them opened (screenshots, tests).
    pub fn stage(&mut self, cards: Vec<Card>, open: Option<(Card, Document)>) {
        self.staged = true;
        self.of = Some(self.asks());
        (self.total, self.cards) = (cards.len() as u64, cards);
        if let Some((card, doc)) = open {
            let mut detail = self.opened(Rect::from_center_size(pos2(640.0, 380.0), vec2(40.0, 40.0)), card);
            detail.flows = doc.flows("").into_iter().flatten().collect();
            (detail.doc, detail.likes) = (Some(doc), Some(Likes { like_count: 96, liked_by_current_user: true }));
            self.detail = Some(detail);
        }
    }

    fn asks(&self) -> Asked {
        (self.query.trim().to_string(), self.kind, self.sort, self.mine)
    }

    fn opened(&mut self, origin: Rect, card: Card) -> Detail {
        self.serial += 1;
        let id = Id::unique(("automation-store", self.serial));
        Detail { id, origin, card, flows: Vec::new(), doc: None, job: Job::default(), likes: None, liking: Job::default(), adding: Job::default(), failed: None, copied: None, drawn: Blocks::default() }
    }

    /// Opens the page of one: `card` as the list has it, or one by its number alone (a link).
    pub fn open(&mut self, ctx: &egui::Context, cx: &Cx, owner: &Owner, origin: Rect, card: Card) {
        let mut detail = self.opened(origin, card);
        detail.read(ctx, cx, owner);
        self.detail = Some(detail);
    }

    fn follow(&mut self, ctx: &egui::Context, cx: &Cx, owner: &Owner, end: bool) {
        if self.staged {
            return;
        }
        if let Some((asked, offset, answer)) = self.job.take().and_then(|a| a.take_for(Some(owner))) {
            match answer {
                Ok(cards) => {
                    if offset == 0 {
                        self.cards.clear();
                        self.drawn.clear();
                    }
                    // (One may move to the next page while it is read.)
                    for card in cards.assets {
                        if !self.cards.iter().any(|c| c.id == card.id) {
                            self.cards.push(card);
                        }
                    }
                    // A page with nothing new on it is the last.
                    self.total = if offset + cards.limit.max(1) >= cards.total { self.cards.len() as u64 } else { cards.total };
                    self.failed = None;
                }
                Err(e) => self.failed = Some(e.to_string()),
            }
            self.of = Some(asked);
        }
        let now = anim::time(ctx);
        if let Some(typed) = self.typed {
            if now < typed + TYPES && anim::is_live(ctx) {
                crate::pages::frame_in(ctx, typed + TYPES - now);
                return;
            }
            self.typed = None;
        }
        let asks = self.asks();
        let new = self.of.as_ref() != Some(&asks);
        let more = end && !new && self.failed.is_none() && (self.cards.len() as u64) < self.total;
        if self.job.running() || !(new || more) {
            return;
        }
        let Some(member) = crate::member::reading(server(cx)) else { return };
        let offset = if new { 0 } else { self.cards.len() as u64 };
        let looking = Looking { q: asks.0.clone(), blocks: kinds()[asks.1].1.to_vec(), sort: asks.2, mine: asks.3, offset };
        self.job = job_for(ctx, owner, move || {
            let (api, token) = member.api();
            (asks, offset, api.store_automations(&token, &looking))
        });
    }

    /// The store in the page's scroll area.
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State, owner: &Owner, here: &Here<'_>) {
        let ctx = ui.ctx().clone();
        self.pictures.get_or_insert_with(|| Pictures::with_backend(&ctx, Some(cx.ctl.clone())));
        self.head(ui);
        ui.add_space(16.0);
        let width = ui.available_width();
        let fresh = self.of.as_ref() != Some(&self.asks());
        if let Some(why) = self.failed.clone() {
            feedback::banner(ui, Id::unique("automation-store-failed"), widgets::Tone::Danger, &why, false);
            ui.add_space(8.0);
            if widgets::activated(&Button::new(tr("Try again")).icon(icons::ARROW_CLOCKWISE).variant(Variant::Secondary).id_salt("automation-store-again").show(ui)) {
                (self.failed, self.of) = (None, None);
            }
            ui.add_space(12.0);
        }
        let columns = ((width + GAP) / (232.0 + GAP)).floor().max(1.0) as usize;
        let w = (width - GAP * (columns as f32 - 1.0)) / columns as f32;
        if self.cards.is_empty() {
            if fresh && self.failed.is_none() {
                let (area, _) = ui.allocate_exact_size(vec2(width, HIGH + UNDER), Sense::hover());
                (0..columns).for_each(|i| feedback::shimmer(ui.painter(), Rect::from_min_size(area.min + vec2(i as f32 * (w + GAP), 0.0), vec2(w, HIGH + UNDER)), 20.0));
            } else if self.failed.is_none() {
                let says = match (self.mine, self.query.trim().is_empty() && self.kind == 0) {
                    (true, true) => tr("You have published none yet. Open a flow’s menu and choose “Publish in the store…”."),
                    (false, true) => tr("Nothing is in the store yet. Open a flow’s menu and choose “Publish in the store…” to be the first."),
                    _ => tr("No automation found"),
                };
                ui.add_space(40.0);
                let g = ui.painter().layout_job(Txt::new(says, 14.0).color(theme::fg_3()).line_height(20.0).job(width.min(460.0)));
                let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y), Sense::hover());
                ui.painter().galley(pos2(r.center().x - g.size().x * 0.5, r.top()), g, theme::fg_3());
            }
        }
        let rows = self.cards.len().div_ceil(columns);
        let (area, _) = ui.allocate_exact_size(vec2(width, rows as f32 * (HIGH + UNDER + GAP)), Sense::hover());
        let mut pressed = None;
        for i in 0..self.cards.len() {
            let r = Rect::from_min_size(area.min + vec2((i % columns) as f32 * (w + GAP), (i / columns) as f32 * (HIGH + UNDER + GAP)), vec2(w, HIGH + UNDER));
            if ui.is_rect_visible(r) && self.card(ui, cx, launcher, i, r, here, fresh) {
                pressed = Some((self.cards[i].clone(), r));
            }
        }
        let (end, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
        let end = ui.is_rect_visible(end.expand(200.0));
        if self.job.running() && !self.cards.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
            feedback::spinner(ui.painter(), r.center(), 8.0, 2.0, theme::accent());
        }
        self.follow(&ctx, cx, owner, end);
        if let Some((card, r)) = pressed {
            self.open(&ctx, cx, owner, r, card);
        }
    }

    /// The search, the kinds, the order, and the member's own: in one row where there is room.
    fn head(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        let sorts = sorts();
        let sort_w = sorts.iter().map(|s| widgets::text_size(ui, &Txt::new(s.0, 12.5).weight(weight::MEDIUM)).x).fold(0.0, f32::max) + 46.0;
        let mine = Chip::new(tr_ctx("automations", "Mine")).selected(self.mine).id_salt("store-mine");
        let mine_w = mine.width(ui);
        let kinds = kinds();
        let chips: Vec<Chip> = kinds.iter().enumerate().map(|(i, k)| Chip::new(k.0).selected(i == self.kind).id_salt(("store-kind", i))).collect();
        let widths: Vec<f32> = chips.iter().map(|c| c.width(ui)).collect();
        let all = widths.iter().map(|w| w + 8.0).sum::<f32>();
        let one = 230.0 + 12.0 + all + 12.0 + sort_w + 8.0 + mine_w <= width;
        let (row, _) = ui.allocate_exact_size(vec2(width, 40.0), Sense::hover());
        let right = row.right() - mine_w - 8.0 - sort_w;
        let search = Rect::from_min_size(row.min, vec2(if one { 230.0 } else { (right - 12.0 - row.left()).min(360.0) }, 40.0));
        let mut su = ui.new_child(egui::UiBuilder::new().max_rect(search).id_salt("store-search"));
        if widgets::search_field_clearable(&mut su, "automation-store-search", &mut self.query, tr("Find an automation"), search.width()).changed() {
            self.typed = Some(anim::time(ui.ctx()));
        }
        let items: Vec<Item> = sorts.iter().map(|s| Item::new(s.0)).collect();
        let at = sorts.iter().position(|s| s.1 == self.sort).unwrap_or(0);
        let mid = |x: f32, w: f32| Rect::from_min_size(pos2(x, row.center().y - 17.0), vec2(w, 34.0));
        if let Some(i) = popup::dropdown(ui, "store-sort", mid(right, sort_w), sorts[at].0, &items, Some(at), true) {
            self.sort = sorts[i].1;
        }
        let chip = |x: f32, y: f32, w: f32| Rect::from_min_size(pos2(x, y - widgets::CHIP_H * 0.5), vec2(w, widgets::CHIP_H));
        if mine.show_at(ui, chip(row.right() - mine_w, row.center().y, mine_w)).pressed {
            self.mine = !self.mine;
        }
        let (mut from, room) = if one {
            (row.min + vec2(230.0 + 12.0, (40.0 - widgets::CHIP_H) * 0.5), f32::INFINITY)
        } else {
            ui.add_space(10.0);
            let (_, h) = widgets::flow(&widths, width, widgets::CHIP_H, 8.0);
            (ui.allocate_exact_size(vec2(width, h), Sense::hover()).0.min, width)
        };
        let (places, _) = widgets::flow(&widths, room, widgets::CHIP_H, 8.0);
        from.y += widgets::CHIP_H * 0.5;
        for (i, c) in chips.into_iter().enumerate() {
            if c.show_at(ui, chip(from.x + places[i].x, from.y + places[i].y, widths[i])).pressed {
                self.kind = i;
            }
        }
    }

    /// One card; whether it was pressed. `fades`: other ones are on their way.
    #[allow(clippy::too_many_arguments)]
    fn card(&mut self, ui: &mut Ui, cx: &Cx, launcher: &mut launcher::State, i: usize, r: Rect, here: &Here<'_>, fades: bool) -> bool {
        let ctx = ui.ctx().clone();
        let card = &self.cards[i];
        let id = Id::unique(("automation-store-card", card.id));
        let resp = ui.interact(r, id, Sense::click());
        widgets::note_control(&ctx, &card.name, r, true);
        let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY).clamp(0.0, 1.0);
        let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
        let c = Rect::from_center_size(r.center(), r.size() * (1.0 - 0.015 * press));
        let mut p = ui.painter().clone();
        if fades {
            p.multiply_opacity(0.5);
        }
        // Its page grows out of it, its name with it.
        let mut taking = orbiters_ui::shared::source(&p, id, None, r);
        let fill = theme::mix(theme::surface_soft(), theme::ink_700(), hover * 0.7);
        taking.ground(&p, orbiters_ui::shared::Ground { rect: c, radius: 20.0, fill, round: false }, |p| widgets::frame(p, c, 20.0, fill));
        let top = c.with_max_y(c.top() + HIGH);
        // (Inside the line that is round the card in Retro.)
        let ground = if orbiters_ui::retro::on() { Rect::from_min_max(top.min + vec2(1.0, 1.0), top.max - vec2(1.0, 0.0)) } else { top };
        feedback::fill_corners(&p, ground, [20.0, 20.0, 0.0, 0.0], theme::ink_950());
        let pad = 12.0;
        let theirs = card.theirs() || card.access.state == "creator";
        let wide = (c.width() - 2.0 * pad) / ZOOM;
        // (Laid out again in another font: its words are measured.)
        let key = (wide.to_bits(), orbiters_ui::faces::generation());
        if self.drawn.get(&card.id).is_none_or(|d| d.0 != key) {
            let flow = card.opening.as_ref().filter(|_| theirs).and_then(|o| Document::opening(&o.start, &o.steps));
            self.drawn.insert(card.id, (key, flow.map(|f| Still::within(ui, &f, wide, (HIGH - 2.0 * pad) / ZOOM))));
        }
        if let Some((_, Some(still))) = self.drawn.get(&card.id) {
            still.paint(&p.with_clip_rect(top.intersect(p.clip_rect())), launcher, top.min + vec2(pad, pad), ZOOM);
        } else {
            unread(&mut self.pictures, &ctx, &p, cx, card, top);
        }
        let x = c.left() + 14.0;
        let w = c.width() - 28.0;
        taking.text(orbiters_ui::shared::TITLE, &p, pos2(x, top.bottom() + 24.0), Align2::LEFT_CENTER, &Txt::new(&card.name, 14.5).weight(weight::SEMIBOLD), w);
        widgets::avatar(&p, Rect::from_center_size(pos2(x + 9.0, top.bottom() + 50.0), vec2(18.0, 18.0)), None, &card.creator.name);
        widgets::text_truncated(&p, pos2(x + 26.0, top.bottom() + 50.0), Align2::LEFT_CENTER, &Txt::new(&card.creator.name, 12.5).color(theme::fg_2()), w - 26.0);
        let y = top.bottom() + 80.0;
        let mut x = x;
        for (glyph, n) in [(icons::HEART, card.like_count), (icons::DOWNLOAD_SIMPLE, card.added)] {
            widgets::icon(&p, pos2(x + 7.0, y), glyph, 14.0, theme::fg_3());
            x = widgets::text_truncated(&p, pos2(x + 19.0, y), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::format::points(n as f64), 12.5).color(theme::fg_3()), 70.0).right() + 14.0;
        }
        if let Some((says, ink)) = state_of(card, here) {
            widgets::text_truncated(&p, pos2(c.right() - 14.0, y), Align2::RIGHT_CENTER, &Txt::new(says, 12.5).weight(weight::SEMIBOLD).color(ink), c.right() - 14.0 - x);
        }
        taking.done(&p);
        let hit = widgets::activated(&resp);
        resp.on_hover_cursor(CursorIcon::PointingHand);
        hit
    }

    /// The page of the one looked at, over the page. What is to be added, once that was pressed.
    pub(super) fn window(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State, owner: &Owner, here: &Here<'_>, account: &str) -> Vec<Adding> {
        let Some(detail) = self.detail.as_mut() else { return Vec::new() };
        detail.follow(owner, account);
        let (added, stays) = detail.show(ui, cx, launcher, owner, here);
        // The list says at once how many like it.
        if let (Some(likes), Some(card)) = (&detail.likes, self.cards.iter_mut().find(|c| c.id == detail.card.id)) {
            card.like_count = likes.like_count;
        }
        if !stays {
            self.detail = None;
        }
        added
    }
}

/// In place of the blocks where they are not to be seen (one that is to be bought) or not known: its picture, and what it is made of.
fn unread(pictures: &mut Option<Pictures>, ctx: &egui::Context, p: &egui::Painter, cx: &Cx, card: &Card, top: Rect) {
    let url = card.thumbnail.clone().filter(|u| !u.is_empty());
    let picture = url.map(|url| Picture::Gallery { development: cx.snap.settings.development, asset: 0, id: 0, url, large: false });
    let texture = picture.and_then(|pic| pictures.as_mut()?.get(ctx, &pic));
    let uses: Vec<&'static str> = card.release.iter().flat_map(|r| r.uses.keys()).map(|k| glyph_of(k)).fold(Vec::new(), |mut all, g| {
        if !all.contains(&g) {
            all.push(g);
        }
        all
    });
    let shown = uses.len().min(5);
    let row = 34.0 * shown as f32 + 6.0 * shown.saturating_sub(1) as f32;
    if let Some(t) = &texture {
        feedback::cover(p, top, [20.0, 20.0, 0.0, 0.0], t, 1.0, 1.0);
    }
    // Over a picture they stand in its corner, else in the middle.
    let from = if texture.is_some() { pos2(top.left() + 10.0, top.bottom() - 44.0) } else { pos2(top.center().x - row * 0.5, top.center().y - 17.0) };
    for (n, glyph) in uses.iter().take(shown).enumerate() {
        let r = Rect::from_min_size(from + vec2(n as f32 * 40.0, 0.0), vec2(34.0, 34.0));
        p.rect_filled(r, theme::radius(10.0), if texture.is_some() { theme::alpha(theme::ink_950(), 0.82) } else { theme::ink_800() });
        widgets::icon(p, r.center(), glyph, 17.0, theme::fg_2());
    }
}

/// What a card says of the reader's own: that they have it, that there is a newer version, that it needs a newer N4N0, what it costs.
fn state_of(card: &Card, here: &Here<'_>) -> Option<(String, Color32)> {
    let version = card.release.as_ref()?;
    if card.access.scopes.is_empty() && card.access.state != "creator" {
        return Some((price(card), theme::fg()));
    }
    match here.release(&version.document_id) {
        Some(have) if have < version.version => return Some((tr("Update").into(), theme::accent())),
        Some(_) => return Some((tr_ctx("automations", "Added").into(), theme::accent())),
        None => {}
    }
    needs_newer(&version.uses).map(|v| (orbiters_i18n::tr!("Needs N4N0 {version}", version = v), theme::WARN))
}

impl Detail {
    fn read(&mut self, ctx: &egui::Context, cx: &Cx, owner: &Owner) {
        self.failed = None;
        let Some(member) = crate::member::now(server(cx)).or_else(|| crate::member::reading(server(cx))) else {
            self.failed = Some(tr("Sign in to Orbiters in Settings first.").into());
            return;
        };
        let asset = self.card.id;
        self.job = job_for(ctx, owner, move || {
            let (api, token) = member.api();
            let card = api.store_automation(&token, asset)?;
            let version = card.release.as_ref().filter(|_| card.theirs() || card.access.state == "creator");
            let doc = version.map(|v| {
                let text = api.store_document(&token, asset, v.id, false).map_err(|e| e.to_string())?;
                let doc = Document::read(text.as_bytes()).map_err(|e| e.says())?;
                // What the store says of it is of this document, or it is not shown as it.
                if doc.id.as_deref() == Some(v.document_id.as_str()) && doc.release == v.version { Ok(doc) } else { Err(document::Refused::Changed.says()) }
            });
            // (How many like it is worth no page that does not open.)
            let likes = api.store_likes(&token, asset).unwrap_or(Likes { like_count: card.like_count, ..Default::default() });
            Ok((card, doc, likes))
        });
    }

    fn follow(&mut self, owner: &Owner, account: &str) {
        match self.job.take().and_then(|a| a.take_for(Some(owner))) {
            Some(Ok((card, doc, likes))) => {
                (self.card, self.likes) = (card, Some(likes));
                match doc {
                    Some(Ok(doc)) => {
                        self.flows = doc.flows(account).into_iter().flatten().collect();
                        self.doc = Some(doc);
                    }
                    Some(Err(why)) => self.failed = Some(why),
                    None => {}
                }
            }
            Some(Err(e)) if shared::not_there(&e) => self.failed = Some(tr("This automation is not in the store any more, or not for you.").into()),
            Some(Err(e)) => self.failed = Some(e.to_string()),
            None => {}
        }
        match self.liking.take().and_then(|a| a.take_for(Some(owner))) {
            Some(Ok(likes)) => self.likes = Some(likes),
            Some(Err(e)) => self.failed = Some(e.to_string()),
            None => {}
        }
        let _ = self.adding.take();
    }

    /// Draws it: what is to be added, and whether it stays.
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx, launcher: &mut launcher::State, owner: &Owner, here: &Here<'_>) -> (Vec<Adding>, bool) {
        let ctx = ui.ctx().clone();
        let version = self.card.release.clone().unwrap_or_default();
        let hows: Vec<How> = self.flows.iter().enumerate().map(|(at, f)| here.how(&version.document_id, at, version.version, f)).collect();
        let title = if self.card.name.is_empty() { tr("Automation").to_string() } else { self.card.name.clone() };
        let likes = self.likes.as_ref().map_or(self.card.like_count, |l| l.like_count);
        let sub = if self.card.creator.name.is_empty() {
            String::new()
        } else {
            [self.card.creator.name.clone(), tr_n("{count} like", "{count} likes", likes), tr_n("added {count} time", "added {count} times", self.card.added)].join(" · ")
        };
        let (mut added, mut over, mut go) = (Vec::new(), false, false);
        let id = self.id;
        let response = Dialog::new(id, self.origin, &title).glyph(icons::MAGIC_WAND).subtitle(&sub).width(WIDE).footer(true).show(&ctx, |ui, part| match part {
            Part::Body => self.body(ui, cx, launcher, &version, &hows, here),
            Part::Footer => {
                if !self.flows.is_empty() {
                    let how = hows.iter().find(|h| !matches!(h, How::Have(_))).unwrap_or(&hows[0]);
                    let label = adds(how, version.version);
                    let glyph = if matches!(how, How::Update { .. }) { icons::ARROW_CLOCKWISE } else { icons::PLUS };
                    let b = Button::new(&label).icon(glyph).variant(Variant::Primary).id_salt("automation-store-add").show(ui);
                    if widgets::activated_fresh(&b) {
                        let all = matches!(how, How::Have(_));
                        for ((at, flow), how) in self.flows.iter().enumerate().zip(&hows) {
                            // (Of several, those that are here as they are stay the only ones.)
                            if all || !matches!(how, How::Have(_)) {
                                let came = travel::came(&version.document_id, version.version, at, self.card.access.state == "creator", Some(self.card.id), self.card.creator.name.clone(), flow);
                                added.push(travel::adding(flow, Some(came), how.clone()));
                            }
                        }
                        over = true;
                    }
                } else if !self.job.running() && self.card.release.is_some() && self.card.access.scopes.is_empty() {
                    let label = orbiters_i18n::tr!("Get it on Orbiters: {price}", price = price(&self.card));
                    go |= widgets::activated_fresh(&Button::new(&label).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Primary).id_salt("automation-store-buy").show(ui));
                }
                if let Some(l) = self.likes.clone() {
                    let on = l.liked_by_current_user;
                    let b = Button::new(if on { tr("You like it") } else { tr("Like") }).icon(icons::HEART).variant(Variant::Secondary).enabled(!self.liking.running()).id_salt("automation-store-like");
                    if widgets::activated_fresh(&b.show(ui)) && !self.liking.running() {
                        self.like(&ctx, cx, owner, !on);
                    }
                }
                let now = anim::time(&ctx);
                let copied = self.copied.is_some_and(|at| now - at < crate::pages::sharing::COPIED_FOR);
                if let Some(at) = self.copied.filter(|_| copied) {
                    crate::pages::frame_in(&ctx, at + crate::pages::sharing::COPIED_FOR - now);
                }
                let b = Button::new(if copied { tr("Link copied") } else { tr("Copy link") }).icon(if copied { icons::CHECK } else { icons::LINK_SIMPLE }).variant(Variant::Secondary).id_salt("automation-store-link");
                if widgets::activated_fresh(&b.show(ui)) {
                    ctx.copy_text(shared::store_page(self.card.id, cx.snap.settings.development));
                    self.copied = Some(now);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    // Its page there has its reviews, and where to report it.
                    let b = Button::new(tr("Open on Orbiters")).icon(icons::ARROW_SQUARE_OUT).variant(Variant::Ghost).id_salt("automation-store-page");
                    go |= widgets::activated_fresh(&b.show(ui));
                });
            }
        });
        if go {
            let opened = crate::controller::open_url(&shared::store_page(self.card.id, cx.snap.settings.development));
            cx.run(&ctx, opened);
        }
        if !added.is_empty() {
            self.count(&ctx, cx, owner, version.id);
        }
        if over {
            dialog::close(&ctx, id);
        }
        // (It stays until Orbiters was told, though nothing of it shows.)
        (added, !response.closed || self.adding.running())
    }

    fn like(&mut self, ctx: &egui::Context, cx: &Cx, owner: &Owner, on: bool) {
        let Some(member) = crate::member::now(server(cx)) else { return };
        let asset = self.card.id;
        self.liking = job_for(ctx, owner, move || {
            let (api, token) = member.api();
            api.store_like(&token, asset, on)
        });
    }

    /// Orbiters counts it as added: reading its document for that is how it is told.
    fn count(&mut self, ctx: &egui::Context, cx: &Cx, _owner: &Owner, version: u64) {
        let Some(member) = crate::member::now(server(cx)) else { return };
        let asset = self.card.id;
        self.adding = Job::spawn(ctx, move || {
            let (api, token) = member.api();
            let _ = api.store_document(&token, asset, version, true);
        });
    }

    fn body(&mut self, ui: &mut Ui, cx: &Cx, launcher: &mut launcher::State, version: &Version, hows: &[How], here: &Here<'_>) {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        if let Some(why) = &self.failed {
            feedback::banner(ui, self.id.with("failed"), widgets::Tone::Warn, why, false);
            ui.add_space(12.0);
        }
        if self.job.running() && self.flows.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 180.0), Sense::hover());
            feedback::spinner(ui.painter(), r.center(), 10.0, 2.4, theme::accent());
            return;
        }
        let mut sides = Sides::new(ui, look::LEFT);
        if !self.flows.is_empty() {
            sides.left(ui, |ui| self.drawn.show(ui, launcher, (&version.document_id, version.version), || self.flows.clone()));
        } else {
            // What can be known of one that is not theirs yet: what it is made of.
            sides.left(ui, |ui| {
                heading(ui, tr("What it uses"));
                let names: std::collections::BTreeSet<&str> = version.uses.keys().map(|k| uses_says(k)).collect();
                names.into_iter().for_each(|n| look::line(ui, icons::CHECK, n, None, theme::fg_2()));
            });
        }
        sides.right(ui, |ui| {
            for flow in &self.flows {
                look::listens(ui, flow);
                look::sentences(ui, flow);
                ui.add_space(4.0);
                // Before all else that is said of it: this is what a stranger's automation is judged by.
                look::notices(ui, flow);
                ui.add_space(8.0);
            }
            if let Some(how) = hows.iter().find(|h| !matches!(h, How::New)) {
                how_says(ui, how, version.version);
            }
            if hows.iter().any(|h| !matches!(h, How::Update { .. })) {
                self.flows.iter().for_each(|f| to_choose(ui, f));
            }
            if let Some(doc) = &self.doc {
                needs(ui, doc);
            }
            let words = if self.card.description.is_empty() { &self.card.short_description } else { &self.card.description };
            if !words.trim().is_empty() && words.trim() != self.card.name.trim() {
                heading(ui, tr("About it"));
                para(ui, words.trim(), 13.0, theme::fg_2());
            }
            if !self.card.releases.is_empty() {
                heading(ui, tr("Versions"));
                let have = here.release(&version.document_id);
                for v in &self.card.releases {
                    let says = if v.changelog.trim().is_empty() { tr("No word on what is new") } else { v.changelog.trim() };
                    let mine = have == Some(v.version);
                    version_line(ui, v.version, says, mine);
                }
            }
        });
        let _ = cx;
        sides.done(ui);
    }
}

/// A version: its number, what is new in it, and that it is the one here.
fn version_line(ui: &mut Ui, number: u64, says: &str, here: bool) {
    let width = ui.available_width();
    let ink = if here { theme::fg() } else { theme::fg_2() };
    let number = Txt::new(number.to_string(), 13.0).weight(weight::SEMIBOLD).color(ink);
    let x = 36.0;
    let says = if here { format!("{says} ({})", tr("yours")) } else { says.to_string() };
    let g = ui.painter().layout_job(Txt::new(&says, 13.0).color(ink).line_height(18.0).job(width - x));
    let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y + 8.0), Sense::hover());
    widgets::text(ui.painter(), pos2(r.left(), r.top() + 9.0), Align2::LEFT_CENTER, &number);
    ui.painter().galley(pos2(r.left() + x, r.top()), g, ink);
}

/// What a block of this name is about, in a word or two.
fn uses_says(name: &str) -> &'static str {
    let block = name.split('@').next().unwrap_or_default();
    match kinds().into_iter().find(|k| k.1.contains(&block)) {
        Some((says, _)) => says,
        None if glyph_of(name) == icons::DISCORD_LOGO => "Discord", // i18n: not shown (a name)
        None if block.ends_with(".midi") => "MIDI", // i18n: not shown (a name)
        None if block.ends_with(".osc") => "OSC", // i18n: not shown (a name)
        None => tr("Something else"),
    }
}

/// The picture an automation is put in the store with: its first blocks, as a PNG 512 wide and high. Drawn apart from the window.
pub(super) fn thumbnail(flow: &Flow) -> anyhow::Result<Vec<u8>> {
    use egui::{RawInput, ViewportId, ViewportInfo};
    const SIDE: u32 = 512;
    const LARGE: f32 = 1.32;
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let mut painter = orbiters_ui::software::Software::new(SIDE, SIDE);
    let mut launcher = launcher::State::default();
    let side = SIDE as f32;
    // (Its letters are there from the second time on.)
    for _ in 0..2 {
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(side, side))), time: Some(0.0), ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() });
        orbiters_ui::follow(&ctx);
        let mut full = ctx.run_ui(input, |ui| {
            let p = ui.painter().clone();
            p.rect_filled(Rect::from_min_size(egui::Pos2::ZERO, vec2(side, side)), 0.0, theme::ink_950());
            let room = side - 72.0;
            let still = Still::within(ui, flow, room / LARGE, room / LARGE);
            let at = pos2(36.0, (side - still.size().y * LARGE) * 0.5);
            still.paint(&p, &mut launcher, at, LARGE);
        });
        painter.set_textures(&mut full.textures_delta);
        let shapes = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        painter.paint(&shapes, full.pixels_per_point, theme::ink_950());
        painter.free_textures(&mut full.textures_delta);
    }
    let image = image::RgbaImage::from_raw(SIDE, SIDE, painter.pixels().to_vec()).ok_or_else(|| anyhow::anyhow!("no picture"))?; // i18n: not shown (never happens)
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png)?;
    Ok(png.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automations_view::Own;
    use orbiters_core::automations_shared::{Access, Price};
    use orbiters_n4n0_core::flows::form::{Sort as Block, BLOCKS};
    use orbiters_n4n0_core::flows::{Start, Step};

    const DOCUMENT: &str = "6f0f3c1e-3c52-4c55-9a53-6b8d1f0f7a10";

    fn card(version: u64) -> Card {
        let uses = [("start.press@1".to_string(), "0.3.18".to_string())].into();
        Card { id: 41, name: "Karaoke night".into(), access: Access { state: "free".into(), scopes: vec!["public".into()] }, release: Some(Version { id: 5, version, document_id: DOCUMENT.into(), uses, ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn every_kind_asks_for_blocks_there_are() {
        for (name, blocks) in kinds() {
            assert!(blocks.len() <= shared::BLOCKS_MOST, "{name}");
            for b in blocks {
                let (sort, block) = b.split_once('.').unwrap();
                let there = BLOCKS.iter().any(|k| k.1 == block && matches!((k.0, sort), (Block::Start, "start") | (Block::Check, "check") | (Block::Step, "step")));
                assert!(there, "{b} is no block");
            }
        }
    }

    #[test]
    fn a_card_says_what_the_reader_has_of_it() {
        let lying = |release| Here { list: &[], came: &[], drafts: Vec::<Own>::new(), lying: vec![(DOCUMENT.to_string(), release)] };
        let none = Here { list: &[], came: &[], drafts: Vec::new(), lying: Vec::new() };
        assert_eq!(state_of(&card(3), &none), None);
        assert_eq!(state_of(&card(3), &lying(3)).unwrap().0, tr_ctx("automations", "Added"));
        assert_eq!(state_of(&card(3), &lying(2)).unwrap().0, tr("Update"));
        let mut newer = card(3);
        newer.release.as_mut().unwrap().uses.insert("step.from_tomorrow@1".into(), "9.1.0".into());
        assert!(state_of(&newer, &none).unwrap().0.contains("9.1.0"));
        let sold = Card { access: Access { state: "purchase".into(), scopes: Vec::new() }, price: Some(Price { cents: 450, currency: "EUR".into(), free: false }), ..card(3) };
        assert_eq!(state_of(&sold, &none).unwrap().0, "4.50 EUR");
        assert!(!sold.theirs());
    }

    /// The picture is drawn without a window: it has the blocks on it, not the ground alone.
    #[test]
    fn its_picture_is_drawn_apart_from_the_window() {
        let png = thumbnail(&Flow::new(Start::Press, vec![Step::Picture, Step::Invite])).unwrap();
        let image = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(image.dimensions(), (512, 512));
        let ground = *image.get_pixel(4, 4);
        let other = image.pixels().filter(|p| **p != ground).count();
        assert!(other > 512 * 512 / 8, "{other} pixels are not the ground");
    }
}
