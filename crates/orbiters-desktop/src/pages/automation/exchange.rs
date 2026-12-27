//! On the list, under the member's own flows: what friends shared with them, and what they share themselves. Read while the list is on
//! show, and again when something arrives.

use super::share::server;
use super::travel::Here;
use super::{draw, Do, TEXT_X};
use crate::pages::{job_for, Cx, ForAccount, Job, Owner};
use draw::Tint;
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui};
use orbiters_core::automations_shared::{self as shared, Item, Whose};
use orbiters_core::shares::Unshare;
use orbiters_i18n::{tr, tr_ctx};
use orbiters_n4n0_core::automations::Person;
use orbiters_n4n0_core::flows;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::popup::{self, Item as Entry};
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};

/// The most pages of fifty read of each list.
const PAGES: usize = 4;

#[derive(Clone, Debug, Default)]
struct Read {
    with_me: Vec<Item>,
    mine: Vec<Item>,
}

#[derive(Default)]
pub struct Lists {
    /// Whose, in which visit, and the newest share there was: another one is read again.
    of: Option<(Owner, u64, u64)>,
    read: Read,
    job: Job<ForAccount<anyhow::Result<Read>>>,
    stopping: Job<ForAccount<anyhow::Result<Item>>>,
    failed: Option<String>,
    staged: bool,
}

/// All of `whose`, page after page.
fn all(api: &orbiters_core::account::Api, token: &str, whose: Whose) -> anyhow::Result<Vec<Item>> {
    let (mut out, mut cursor) = (Vec::new(), None::<String>);
    for _ in 0..PAGES {
        let page = api.shared_automations(token, whose, cursor.as_deref())?;
        out.extend(page.items);
        cursor = page.next;
        if cursor.is_none() {
            break;
        }
    }
    Ok(out)
}

impl Lists {
    /// They are read again: something was shared or taken back.
    pub fn again(&mut self) {
        if let Some(of) = &mut self.of {
            of.1 = u64::MAX;
        }
    }

    /// As Orbiters says them (screenshots, tests).
    pub fn stage(&mut self, with_me: Vec<Item>, mine: Vec<Item>) {
        self.staged = true;
        self.read = Read { with_me, mine };
    }

    fn follow(&mut self, ctx: &egui::Context, cx: &Cx, owner: &Owner) {
        if self.staged {
            return;
        }
        if self.of.as_ref().is_some_and(|o| o.0 != *owner) {
            *self = Lists::default();
        }
        match self.job.take().and_then(|a| a.take_for(Some(owner))) {
            Some(Ok(read)) => (self.read, self.failed) = (read, None),
            // (What was read before stays; that Orbiters is away is said elsewhere.)
            Some(Err(_)) | None => {}
        }
        match self.stopping.take().and_then(|a| a.take_for(Some(owner))) {
            Some(Ok(item)) => {
                if let Some(i) = self.read.mine.iter_mut().find(|i| i.id == item.id) {
                    *i = item;
                }
            }
            Some(Err(e)) => self.failed = Some(e.to_string()),
            None => {}
        }
        let now = (owner.clone(), cx.visit, cx.snap.shared_inbox.automations.latest);
        if owner.account.is_empty() || self.job.running() || self.of.as_ref() == Some(&now) {
            return;
        }
        let Some(member) = crate::member::reading(server(cx)) else { return };
        self.of = Some(now);
        self.job = job_for(ctx, owner, move || {
            let (api, token) = member.api();
            Ok(Read { with_me: all(&api, &token, Whose::SharedWithMe)?, mine: all(&api, &token, Whose::Mine)? })
        });
    }

    /// The two lists, each only while something is on it, from the page's card `index` on.
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &mut Cx, owner: &Owner, index: usize, here: &Here<'_>, todo: &mut Vec<Do>) {
        let ctx = ui.ctx().clone();
        self.follow(&ctx, cx, owner);
        if !self.read.with_me.is_empty() {
            crate::pages::card_up_to(ui, cx, f32::INFINITY, index, |ui| {
                title(ui, tr_ctx("automations", "Shared with me"));
                for (n, item) in self.read.with_me.iter().enumerate() {
                    let sub = [item.sender().shown_name().to_string(), orbiters_i18n::tr!("version {number}", number = item.release)].join(" · ");
                    let state = match here.release(&item.document_id) {
                        Some(have) if have < item.release => (tr("Update"), theme::accent()),
                        Some(_) => (tr_ctx("automations", "Added"), theme::fg_3()),
                        None => (tr("Take a look"), theme::fg_2()),
                    };
                    let (r, pressed) = row(ui, item, &sub, state, 0.0, n > 0);
                    if pressed {
                        todo.push(Do::Look { document: item.document_id.clone(), at: r });
                    }
                }
                ui.add_space(-8.0);
            });
        }
        // (One only registered, or taken back from everyone, is nobody's business but theirs.)
        let mine: Vec<Item> = self.read.mine.iter().filter(|i| i.public || !i.grants.is_empty()).cloned().collect();
        if mine.is_empty() {
            return;
        }
        let (mut stop, mut copied) = (None, false);
        crate::pages::card_up_to(ui, cx, f32::INFINITY, index + 1, |ui| {
            title(ui, tr("Shared by me"));
            if let Some(why) = &self.failed {
                crate::pages::auto_accept::para(ui, why, 12.5, theme::DANGER);
                ui.add_space(6.0);
            }
            for (n, item) in mine.iter().enumerate() {
                let (r, pressed) = row(ui, item, &who(item), ("", theme::fg_3()), 44.0, n > 0);
                if pressed {
                    todo.push(Do::Mine { document: item.document_id.clone(), at: r });
                }
                let menu = Rect::from_center_size(pos2(r.right() - 16.0, r.center().y), vec2(32.0, 32.0));
                let mut items = Vec::new();
                if item.public {
                    items.push((0, Entry::new(tr("Copy public link")).icon(icons::LINK_SIMPLE)));
                }
                items.push((1, Entry::new(tr("Stop sharing")).icon(icons::X_CIRCLE).danger()));
                let (what, items): (Vec<u8>, Vec<Entry>) = items.into_iter().unzip();
                match popup::menu_button(ui, ("automation-shared", item.id), menu, icons::DOTS_THREE, tr("More"), &items).map(|i| what[i]) {
                    Some(0) => {
                        ctx.copy_text(shared::public_page(&item.document_id, cx.snap.settings.development));
                        copied = true;
                    }
                    Some(_) => stop = Some(item.id),
                    None => {}
                }
            }
            ui.add_space(-8.0);
        });
        if copied {
            cx.toasts.push(&ctx, orbiters_ui::toast::Kind::Info, tr("Link copied"));
        }
        if let Some(id) = stop.filter(|_| !self.stopping.running()) {
            self.failed = None;
            match crate::member::now(server(cx)) {
                Some(member) => {
                    self.stopping = job_for(&ctx, owner, move || {
                        let (api, token) = member.api();
                        api.unshare_automation(&token, id, &Unshare { all: true, public: true, ..Default::default() })
                    });
                }
                None => self.failed = Some(tr("Sign in to Orbiters in Settings first.").into()),
            }
        }
    }
}

/// "Everyone, Moss and 2 others".
fn who(item: &Item) -> String {
    let people = item.grants.iter().map(|g| Person::new("", g.display_name.as_deref().unwrap_or(tr("Someone"))));
    let everyone = item.public.then(|| Person::new("", tr("Everyone")));
    flows::all_of(&everyone.into_iter().chain(people).collect::<Vec<_>>())
}

fn title(ui: &mut Ui, says: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    widgets::text(ui.painter(), pos2(r.left(), r.top() + 10.0), Align2::LEFT_CENTER, &Txt::new(orbiters_ui::retro::caps(says), 16.0).weight(weight::SEMIBOLD));
}

/// One of them: its name, whose it is or who has it, and `state` at the right with `room` kept for a menu. Where it is, and whether it was
/// pressed.
fn row(ui: &mut Ui, item: &Item, sub: &str, state: (&str, egui::Color32), room: f32, line: bool) -> (Rect, bool) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
    if !ui.is_rect_visible(r) {
        return (r, false);
    }
    let ctx = ui.ctx().clone();
    let id = Id::unique(("automation-shared-row", item.id));
    let resp = ui.interact(r.with_max_x(r.right() - room), id, Sense::click());
    let name = if item.title.trim().is_empty() { tr("Automation") } else { item.title.trim() };
    widgets::note_control(&ctx, name, r, true);
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered() || resp.has_focus(), Spring::SNAPPY);
    let p = ui.painter();
    if hover > 0.01 {
        widgets::frame(p, r.expand2(vec2(12.0, -2.0)), 16.0, theme::white(0.035 * hover));
    }
    if line {
        p.hline((r.left() + TEXT_X)..=r.right(), r.top(), egui::Stroke::new(1.0, theme::white(0.05 * (1.0 - hover))));
    }
    draw::tile(p, Rect::from_min_size(pos2(r.left(), r.center().y - draw::TILE * 0.5), vec2(draw::TILE, draw::TILE)), icons::MAGIC_WAND, Tint::Plain);
    let at = widgets::text_truncated(p, pos2(r.right() - room, r.center().y), Align2::RIGHT_CENTER, &Txt::new(state.0, 12.5).weight(weight::SEMIBOLD).color(state.1), 140.0);
    let wide = at.left() - 16.0 - r.left() - TEXT_X;
    widgets::text_truncated(p, pos2(r.left() + TEXT_X, r.center().y - 10.0), Align2::LEFT_CENTER, &Txt::new(name, 14.5), wide);
    widgets::text_truncated(p, pos2(r.left() + TEXT_X, r.center().y + 11.0), Align2::LEFT_CENTER, &Txt::new(sub, 12.5).color(theme::fg_3()), wide);
    let pressed = widgets::activated(&resp);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    (r, pressed)
}
