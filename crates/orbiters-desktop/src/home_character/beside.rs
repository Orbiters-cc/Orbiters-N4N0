//! What the character does on the page round it: the cards beside it that it hangs crooked and puts right again
//! ([`orbiters_ui::turn`]), the red dot it chases, which is the person's pointer, and itself over a card its hand lies on.
use egui::{pos2, vec2, Color32, Context, Id, LayerId, Order, Pos2, Rect, TextureId, Ui};
use orbiters_character::ctx::Card;
use orbiters_character::frame::Frame;
use orbiters_character::glam::Vec2;
use orbiters_character::player::Player;
use orbiters_character::stage::Sight;
use orbiters_ui::turn::{self, Hang};

use super::view::Lane;

/// The animations that need to know of the page.
const CARDS: &str = "bit-crooked";
const DOT: &str = "red-dot";
/// It has two arms and little time.
const MOST: usize = 3;
/// A corner of a card is taken no further than this out of its place, points: next to it is another one.
const CORNER: f32 = 14.0;
/// Seconds in which a card that is newly its takes on how it hangs.
const TAKES: f64 = 0.4;

/// A card it plays with: since when, and how it hung then.
#[derive(Clone, Copy)]
struct Its {
    key: Id,
    since: f64,
    from: Hang,
    now: Hang,
}

/// Its picture as it lies on the page.
#[derive(Clone, Copy)]
pub struct Shown {
    pub id: TextureId,
    pub rect: Rect,
    pub uv: Rect,
    pub clip: Rect,
}
impl Shown {
    pub fn paint(&self, ui: &Ui, clip: Rect) {
        ui.painter().with_clip_rect(self.clip.intersect(clip)).image(self.id, self.rect, self.uv, Color32::WHITE);
    }
}

#[derive(Default)]
pub struct Beside {
    its: Vec<Its>,
    /// Those cards on the page, this frame.
    cards: Vec<turn::Card>,
    /// It is drawn after the page's cards in this frame.
    over: Option<Shown>,
    /// Where the page begins beside the side menu, as [`Beside::over`] last saw it: what of it reaches further left is always behind the menu.
    edge: f32,
}

/// How its places on the page and in the window go together.
pub struct Where<'a> {
    pub sight: &'a Sight,
    /// Where the page it is drawn on begins, points; and pixels a point.
    pub origin: Pos2,
    pub ppp: f32,
    /// Metres of a hip height.
    pub unit: f32,
}
impl Where<'_> {
    fn on_page(&self, p: Pos2) -> Vec2 {
        Vec2::new(p.x - self.origin.x, p.y - self.origin.y) * self.ppp
    }
    /// Points of a hip height where it stands.
    fn scale(&self, card: &turn::Card) -> f32 {
        let [l, r] = [card.rect.left_center(), card.rect.right_center()].map(|p| self.sight.place(self.on_page(p), self.unit).x);
        card.rect.width() / (l - r).abs().max(1e-4)
    }
}

/// How far a card may be turned, degrees.
fn most(r: Rect) -> f32 {
    (CORNER / (0.5 * r.width().max(r.height())).max(CORNER)).asin().to_degrees().min(turn::MOST)
}

/// The cards a hand of it can be thought to reach: in the first column beside its lane, wholly seen, between its ears and its feet;
/// from the top.
fn within_reach(cards: Vec<turn::Card>, lane: Lane) -> Vec<turn::Card> {
    let high = lane.floor - lane.height * 1.12..=lane.floor + lane.height * 0.06;
    let mut near: Vec<_> = cards.into_iter().filter(|c| c.clip.expand(1.0).contains_rect(c.rect) && c.rect.left() > lane.right - 40.0 && high.contains(&c.rect.top()) && high.contains(&c.rect.bottom())).collect();
    let first = near.iter().map(|c| c.rect.left()).fold(f32::MAX, f32::min);
    near.retain(|c| c.rect.left() < first + 40.0);
    near.sort_by(|a, b| a.rect.top().total_cmp(&b.rect.top()));
    near
}

impl Beside {
    /// What it knows of the page before its next picture.
    pub fn look(&mut self, ctx: &Context, player: &mut Player, lane: Lane, at: &Where, now: f64) {
        let act = player.act().id;
        player.ctx.around.dot = if act == DOT { turn::pointer(ctx).filter(|_| ctx.input(|i| i.pointer.has_pointer())).map(|p| at.sight.place(at.on_page(p), at.unit)) } else { None };
        if act != CARDS && player.frame.cards.is_empty() {
            self.leave(player);
            return;
        }
        self.choose(within_reach(turn::cards(ctx), lane), now);
        player.ctx.around.cards.clear();
        for c in &self.cards {
            let [a, b] = [c.rect.left_top(), c.rect.right_bottom()].map(|p| at.sight.place(at.on_page(p), at.unit).truncate());
            player.ctx.around.cards.push(Card { mid: (a + b) * 0.5, half: (a - b).abs() * 0.5, most: most(c.rect) });
        }
    }

    /// It has nothing to do with the page.
    fn leave(&mut self, player: &mut Player) {
        self.its.clear();
        self.cards.clear();
        player.ctx.around.cards.clear();
    }

    /// The same ones as long as they are there, so that none is left crooked for another in the middle of it.
    fn choose(&mut self, near: Vec<turn::Card>, now: f64) {
        let before: Vec<Id> = self.its.iter().map(|i| i.key).collect();
        let mut keys: Vec<Id> = before.iter().copied().filter(|k| near.iter().any(|c| c.key == *k)).collect();
        for c in &near {
            if keys.len() < MOST && !keys.contains(&c.key) {
                keys.push(c.key);
            }
        }
        self.cards = near.into_iter().filter(|c| keys.contains(&c.key)).collect();
        // (Another place among them is another part in the play.)
        self.its = self.cards.iter().enumerate().map(|(i, c)| match self.its.iter().position(|o| o.key == c.key) {
            Some(was) if was == i => self.its[was],
            was => {
                let from = was.map_or(Hang::STRAIGHT, |w| self.its[w].now);
                Its { key: c.key, since: now, from, now: from }
            }
        }).collect();
    }

    /// Hangs the cards as the animation says. Not said, they go straight by themselves: it is said for every frame while it moves.
    pub fn hang(&mut self, ctx: &Context, frame: &Frame, at: &Where, now: f64) {
        for (i, (its, card)) in self.its.iter_mut().zip(&self.cards).enumerate() {
            let t = frame.cards.get(i).copied().unwrap_or_default();
            let scale = at.scale(card);
            let to = Hang { degrees: t.turn.clamp(-most(card.rect), most(card.rect)), push: vec2(-t.push.x, -t.push.y) * scale, dust: t.dust, shine: t.shine };
            let k = ((now - its.since) / TAKES).clamp(0.0, 1.0) as f32;
            let k = k * k * (3.0 - 2.0 * k);
            let mix = |a: f32, b: f32| a + (b - a) * k;
            let push = its.from.push + (to.push - its.from.push) * k;
            its.now = Hang { degrees: mix(its.from.degrees, to.degrees), push, dust: mix(its.from.dust, to.dust), shine: if k < 1.0 { 0.0 } else { to.shine } };
            turn::hang(ctx, its.key, its.now);
        }
    }

    /// Nothing of the page's is moved: every card is straight now.
    pub fn straighten(&mut self, ctx: &Context) {
        if !self.its.is_empty() {
            self.its.clear();
            self.cards.clear();
            turn::straighten(ctx);
        }
    }

    /// Its picture: behind what the page draws from here on, or kept for [`Beside::over`].
    pub fn paint(&mut self, ui: &Ui, shown: Shown, frame: &Frame) {
        self.over = (frame.front > 0.5).then_some(shown);
        let behind = if self.over.is_some() { Rect::everything_left_of(self.edge) } else { Rect::EVERYTHING };
        shown.paint(ui, behind);
    }

    /// After the page's cards: itself, where its hand lies on one of them.
    pub fn over(&mut self, ui: &Ui) {
        self.edge = ui.clip_rect().left();
        if let Some(shown) = self.over.take() {
            shown.paint(ui, Rect::everything_right_of(self.edge));
        }
    }
}

/// The red dot over everything of the window. It is only seen: what lies under it is pressed as ever.
pub fn dot(ctx: &Context, frame: &Frame, at: &Where) {
    let Some(light) = frame.dot.filter(|l| l.glow > 0.004) else { return };
    let Some(p) = at.sight.at(light.at * at.unit) else { return };
    let p = at.origin + vec2(p.x, p.y) / at.ppp;
    let painter = orbiters_ui::front::painter(ctx, LayerId::new(Order::Tooltip, Id::unique("home-character-dot")));
    let glow = light.glow.clamp(0.0, 1.0);
    let red = |a: f32| Color32::from_rgba_unmultiplied(255, 38, 48, (255.0 * a * glow) as u8);
    let mut mesh = egui::Mesh::default();
    // A small bright dot in its own soft light.
    let rings = [(0.0, red(0.42)), (5.0, red(0.34)), (9.0, red(0.13)), (15.0, red(0.03)), (22.0, Color32::TRANSPARENT)];
    disc(&mut mesh, p, &rings);
    disc(&mut mesh, p, &[(0.0, Color32::from_rgba_unmultiplied(255, 214, 210, (255.0 * glow) as u8)), (1.6, Color32::from_rgba_unmultiplied(255, 120, 120, (255.0 * glow) as u8)), (3.4, red(0.95)), (4.3, Color32::TRANSPARENT)]);
    painter.add(egui::Shape::mesh(mesh));
}

fn disc(mesh: &mut egui::Mesh, mid: Pos2, rings: &[(f32, Color32)]) {
    const N: u32 = 32;
    let first = mesh.vertices.len() as u32;
    mesh.colored_vertex(mid, rings[0].1);
    for (k, (r, c)) in rings[1..].iter().enumerate() {
        for i in 0..N {
            let (y, x) = (std::f32::consts::TAU * i as f32 / N as f32).sin_cos();
            mesh.colored_vertex(pos2(mid.x + r * x, mid.y + r * y), *c);
            let (a, b) = (first + 1 + k as u32 * N + i, first + 1 + k as u32 * N + (i + 1) % N);
            if k == 0 {
                mesh.add_triangle(first, a, b);
            } else {
                mesh.add_triangle(a - N, a, b);
                mesh.add_triangle(a - N, b, b - N);
            }
        }
    }
}
