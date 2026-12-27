//! What was just deleted from the list, and its Undo: a bar over the page's foot for a few seconds, longer while the pointer or
//! the keyboard is on it. The service keeps what it was ([`Command::BackFlow`]).

use crate::automations_view::Command;
use crate::controller::friend_watch;
use crate::osc_routes_view;
use crate::pages::Cx;
use egui::{pos2, vec2, Align2, Id, Rect, Sense, Ui, UiBuilder};
use orbiters_i18n::tr;
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::theme::{self, Txt};
use orbiters_ui::widgets::{self, Button, Variant};
use orbiters_ui::{icons, paint};

/// How long it stays, and at most with the pointer or the keyboard on it (seconds).
const SHOWN: f64 = 8.0;
const MOST: f64 = 60.0;
const H: f32 = 52.0;

/// What puts it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Flow(u64),
    Rule(u64),
    Alert(u64),
    /// The OSC route deleted last: the computer's, whoever is signed in.
    Route,
}

pub struct Gone {
    what: What,
    title: String,
    /// The account whose it was: nobody else's list offers it.
    account: String,
    serial: u64,
    /// The interface's clock when it was first drawn, and when it goes.
    since: Option<(f64, f64)>,
    /// Pressed, or its time is over: it only leaves the page.
    over: bool,
    /// Deleted by key: the keyboard goes to Undo, its row being gone.
    by_key: bool,
}

impl Gone {
    pub fn new(what: What, title: String, account: String, serial: u64, by_key: bool) -> Self {
        Gone { what, title, account, serial, since: None, over: false, by_key }
    }

    /// Draws it over the foot of `page`. False once it is gone.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx, page: Rect, account: Option<&str>) -> bool {
        let ctx = ui.ctx().clone();
        let id = Id::unique(("automation-undo", self.serial));
        let now = anim::time(&ctx);
        let (since, until) = *self.since.get_or_insert((now, now + SHOWN));
        self.over |= now >= until || (self.what != What::Route && account != Some(self.account.as_str()));
        let k = anim::spring_from(&ctx, id.with("in"), [0.0], [if self.over { 0.0 } else { 1.0 }], if self.over { Spring::SNAPPY } else { Spring::BOUNCY })[0];
        if self.over && k < 0.02 {
            return false;
        }
        let undo = Button::new(tr("Undo")).icon(icons::ARROW_COUNTER_CLOCKWISE).variant(Variant::Secondary).id_salt("automation-undo");
        let undo_w = undo.desired_width(ui);
        let says = Txt::new(tr!("Deleted: {name}", name = self.title), 13.5).color(theme::fg_2());
        let fixed = 20.0 + 16.0 + 12.0 + 18.0 + undo_w + 6.0;
        let w = (fixed + widgets::text_size(ui, &says).x + 1.0).min(620.0).min(page.width() - 32.0);
        let at = Rect::from_center_size(pos2(page.center().x, page.bottom() - 24.0 - H * 0.5 + 36.0 * (1.0 - k)), vec2(w * (0.9 + 0.1 * k.min(1.0)), H));
        let mut bu = ui.new_child(UiBuilder::new().max_rect(at).id_salt(id));
        bu.multiply_opacity(k.clamp(0.0, 1.0));
        // What lies under it is not pressed through it.
        let body = bu.interact(at, id.with("body"), Sense::click());
        let p = bu.painter();
        paint::shadow(p, at, H * 0.5, vec2(0.0, 14.0), 34.0, -6.0, theme::black(0.5));
        orbiters_ui::surface::cover_rounded(p, at, H * 0.5, theme::surface_strong());
        p.rect_stroke(at, theme::radius(H * 0.5), theme::hairline(), egui::StrokeKind::Inside);
        widgets::icon(p, pos2(at.left() + 28.0, at.center().y), icons::TRASH, 15.0, theme::fg_3());
        widgets::text_truncated(p, pos2(at.left() + 48.0, at.center().y), Align2::LEFT_CENTER, &says, at.width() - fixed);
        let resp = undo.show_at(&mut bu, Rect::from_min_size(pos2(at.right() - 6.0 - undo_w, at.center().y - 20.0), vec2(undo_w, 40.0)));
        // Until it has it: the menu it was deleted from holds the keyboard for one frame more.
        self.by_key &= !resp.has_focus();
        if self.by_key {
            resp.request_focus();
        }
        if self.over {
            return true;
        }
        if widgets::activated(&resp) {
            self.over = true;
            match self.what {
                What::Flow(id) => cx.ctl.automations(Command::BackFlow { id }),
                What::Rule(id) => cx.ctl.automations(Command::Back { id }),
                What::Route => cx.ctl.osc_routes(osc_routes_view::Command::Back),
                What::Alert(id) => cx.ctl.friend_watch(friend_watch::Command::Back { id }),
            }
        } else if resp.hovered() || resp.has_focus() || body.hovered() {
            // Two seconds more from when it is left.
            self.since = Some((since, until.max((now + 2.0).min(since + MOST))));
        }
        crate::pages::frame_in(&ctx, self.since.map_or(0.0, |(_, until)| until) - now);
        true
    }
}
