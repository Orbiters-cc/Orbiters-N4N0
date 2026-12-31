//! `b1310-cards-*` scenes (batch 1310): every card the desktop shows, beside each other, on the ground Windows' blur would give them over a
//! white page, a dark one, and with no blur; and `b1222-desktop-notify`, three of them in their corner. (The blur itself is Windows': it is
//! looked at in the real windows, `notify_card::host`'s look.)

use super::{Page, Scenario};
use crate::controller::notify_sounds::Cue;
use crate::desktop_notify::{self, group_route, social_user_route, DesktopNotice, NotifyKind, Person};
use crate::notify_card::{Card, Deck, Dress, Part, CANVAS, GAP, MARGIN, PAD};
use crate::parts::social_notice::{GroupPhotoCard, InviteAction, WantToPlayAction, WantToPlayCard};
use crate::state::Snapshot;
use egui::{emath::TSTransform, pos2, vec2, Color32, Id, LayerId, Order, Pos2, Rect, Ui};
use orbiters_core::launcher::{Game, LaunchMode, Status};
use orbiters_i18n::tr;
use orbiters_n4n0_core::watches::When;

/// Name, what is behind (none: no blur), and whether they are pointed at.
const SCENES: [(&str, Option<Color32>, bool); 4] = [
    ("b1310-cards-white", Some(Color32::WHITE), false),
    ("b1310-cards-dark", Some(Color32::from_rgb(12, 14, 19)), false),
    ("b1310-cards-plain", None, false),
    ("b1310-cards-pointed", Some(Color32::from_rgb(120, 60, 40)), true),
];
const NOW: i64 = 1_795_000_000;

pub(super) fn append(scenarios: &mut Vec<Scenario>) {
    let base = scenarios[0].snapshot.clone();
    for (name, ..) in SCENES {
        scenarios.push(Scenario { name, page: Page::Home, snapshot: base.clone(), frames: 40, open_detail: false, toasts: vec![], pointer: None, scroll: 0.0, world: None, home: None, library: None });
    }
}

fn id(n: u32) -> String {
    format!("usr_00000000-0000-4000-8000-{n:012}")
}

/// The sample's friends, the account in a world of its own, two social cards up.
fn snap() -> Snapshot {
    let mut s = Snapshot::new(Default::default());
    let mut list = orbiters_core::launcher::sample();
    list.game = Game::Running(LaunchMode::Desktop);
    let place = list.friends[0].whereabouts.clone();
    list.friends[3].whereabouts = place;
    list.friends[4].status = Status::JoinMe;
    s.launcher = list.into();
    s.vrchat.running = true;
    s.vrchat.world.in_world = true;
    s.vrchat.world.world_id = Some("wrld_00000000-0000-4000-8000-000000000009".into());
    s.vrchat.world.instance = Some("4~region(eu)".into());
    s.social_notice.group_photo = Some(GroupPhotoCard {
        id: 7,
        notification_id: "not_1".into(),
        group_id: "grp_1".into(),
        group_name: "Orbiters Crew".into(),
        group_icon: String::new(),
        title: String::new(),
        message: String::new(),
        author_id: id(1),
        author_name: "Nova Sample".into(),
        until_ms: u64::MAX,
        for_ms: 1,
        action: InviteAction::Idle,
    });
    s.social_notice.want_to_play = Some(WantToPlayCard { id: 8, from_id: id(3), from_name: "Mochi Byte".into(), from_icon: String::new(), subtitle: String::new(), can_invite: true, action: WantToPlayAction::Idle, until_ms: u64::MAX, for_ms: 1 });
    s
}

fn cases(s: &Snapshot) -> Vec<DesktopNotice> {
    let name = |n: u32| s.launcher.friend(&id(n)).map(|f| f.name.clone()).unwrap_or_default();
    let alert = |n: u32, when: When| DesktopNotice::alert(&id(n), &name(n), when, None);
    let from = |n: u32, cue: Cue, kind: NotifyKind, line: &str| DesktopNotice::new(cue, kind, name(n), line, social_user_route(&id(n))).of(Person::new(id(n), name(n)));
    let mut two = alert(1, When::Online);
    two.people.push(Person::new(id(4), name(4)));
    let mut five = alert(1, When::Online);
    five.people.extend([2, 3, 4, 5].map(|n| Person::new(id(n), name(n))));
    let photo = DesktopNotice::new(Cue::GroupPhoto, NotifyKind::GroupPhoto, "Orbiters Crew", tr(desktop_notify::STR_GROUP_PHOTO_ANNOUNCEMENT), group_route("grp_1")).numbered(7);
    vec![
        alert(1, When::Online),
        alert(2, When::AskMe),
        alert(5, When::JoinMe),
        two,
        five,
        alert(6, When::Offline),
        from(1, Cue::Message, NotifyKind::Message, "The new stage is up, come and see the lights before everybody else does. There is room for three more and the music starts at nine."),
        from(1, Cue::Boop, NotifyKind::Boop, tr(desktop_notify::STR_BOOPED_YOU)),
        from(3, Cue::Other, NotifyKind::Invite, &tr!("Invited you to {world}", world = "Quiet Café")),
        from(2, Cue::Other, NotifyKind::InviteRequest, tr(desktop_notify::STR_REQUESTED_INVITE)),
        photo,
        from(3, Cue::WantToPlay, NotifyKind::WantToPlay, tr(desktop_notify::STR_WANTS_TO_PLAY)).numbered(8),
        DesktopNotice::new(Cue::Sent, NotifyKind::SentInvite, tr("Invite sent"), tr!("Sent to {name}", name = name(2)), social_user_route(&id(2))).of(Person::new(id(2), name(2))),
        DesktopNotice::new(Cue::Other, NotifyKind::Automation, tr("Automation · N4N0"), "Three friends are in one world", "page:Automation"),
        DesktopNotice::failed(tr("That was done a moment ago. Try again shortly."), "page:Home".into()),
    ]
}

/// `card` as it stands after a while, its canvas' bottom right corner at `at`.
fn put(ui: &Ui, n: usize, deck: &mut Deck, i: usize, d: &Dress, behind: Option<Color32>, at: Pos2) {
    let layer = LayerId::new(Order::Tooltip, Id::unique(("b1310-card", n)));
    ui.ctx().set_transform_layer(layer, TSTransform::from_translation(at - CANVAS.to_pos2()));
    let p = orbiters_ui::front::painter(ui.ctx(), layer).with_clip_rect(Rect::from_min_size(Pos2::ZERO, CANVAS));
    let card: &mut Card = &mut deck.cards[i];
    if let (Some(tone), Some(behind)) = (&d.tone, behind) {
        // What Windows draws there.
        let [r, g, b] = tone.seen([behind.r(), behind.g(), behind.b()].map(|c| f32::from(c) / 255.0)).map(|x| (x * 255.0).round() as u8);
        orbiters_ui::paint::fill_convex(&p, &d.outline(card.plan.plate, card.plan.corners), |_| Color32::from_rgb(r, g, b));
    }
    card.paint(&p, d);
}

/// The cards of `all`, one deck each so that none makes room for another, after `seconds`.
fn after(ui: &Ui, all: Vec<DesktopNotice>, s: &Snapshot, d: &Dress, pointed: bool) -> Vec<Deck> {
    let mut unseen = ui.painter().clone();
    unseen.set_opacity(0.0);
    let stand = |notice: DesktopNotice| {
        let mut deck = Deck::default();
        deck.push(notice, s, NOW);
        for k in 0..150 {
            if k % 30 == 1 {
                // (Laid out: how large it is.)
                deck.cards[0].paint(&unseen, d);
            }
            if k == 60 && pointed {
                deck.point(Some((0, Part::Handle)));
            }
            deck.step(1.0 / 60.0, d.still);
        }
        deck.cards[0].paint(&unseen, d);
        deck
    };
    all.into_iter().map(stand).collect()
}

/// Over the page, once it is drawn.
pub(super) fn paint_overlay(ui: &mut Ui, name: &str) {
    let screen = ui.ctx().content_rect();
    let ground = orbiters_ui::front::painter(ui.ctx(), LayerId::new(Order::Foreground, Id::unique("b1310-ground")));
    let s = snap();
    let look = orbiters_core::appearance::AppearanceSettings::default();
    if name == "b1222-desktop-notify" {
        // The bottom right corner of a screen, over its taskbar.
        let dark = Color32::from_rgb(12, 14, 19);
        ground.rect_filled(screen, 0.0, dark);
        let bar = Rect::from_min_max(pos2(screen.left(), screen.bottom() - 44.0), screen.max);
        ground.rect_filled(bar, 0.0, Color32::from_rgb(20, 23, 30));
        ground.hline(bar.x_range(), bar.top(), egui::Stroke::new(1.0, Color32::from_white_alpha(18)));
        let d = Dress::of(&look, true, false);
        let all = cases(&s);
        let mut decks = after(ui, vec![all[6].clone(), all[7].clone(), all[0].clone()], &s, &d, false);
        let mut foot = bar.top() - MARGIN;
        for (n, deck) in decks.iter_mut().enumerate() {
            let high = deck.cards[0].plan.plate.height();
            put(ui, n, deck, 0, &d, Some(dark), pos2(screen.right() - MARGIN + PAD, foot + PAD));
            foot -= high + GAP;
        }
        return;
    }
    let Some((_, behind, pointed)) = SCENES.into_iter().find(|s| s.0 == name) else { return };
    ground.rect_filled(screen, 0.0, behind.unwrap_or(Color32::from_rgb(70, 90, 120)));
    let d = Dress::of(&look, behind.is_some(), false);
    let (columns, high) = (3, if pointed { 158.0 } else { 104.0 });
    for (n, mut deck) in after(ui, cases(&s), &s, &d, pointed).into_iter().enumerate() {
        let cell = vec2(screen.width() / columns as f32, high);
        let at = screen.min + vec2((n % columns + 1) as f32 * cell.x - 12.0, (n / columns + 1) as f32 * cell.y);
        put(ui, n, &mut deck, 0, &d, behind, at + vec2(PAD, PAD));
    }
}
