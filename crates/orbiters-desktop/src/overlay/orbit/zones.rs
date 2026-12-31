//! Where VRChat's menus are in its window, measured from the real game on 2026-11-06, and where Orbiters' parts go around them, in the menu's own units so that
//! one set of numbers serves every window size (and, as metres, the headset's plane: [`super::vr`]).
//!
//! **The wheel** scales with the window's height alone. At 1280 x 720, 1920 x 1080, 960 x 540, 1000 x 900, 1000 x 1000, 800 x 800, 900 x 720, 1100 x 800, 1400 x 1050
//! and 1700 x 600 its centre is 0.1556 of the height right of the window's middle and 0.1583 below it, and its radius 0.139 of the height: all ten came out with an
//! unbroken rim (`detect::wheel_seen` on those frames). So 2.46 radii are free below it in any window, and sideways at any shape from square up.
//!
//! (All of that with VRChat's own field of view, 60 degrees. Another one moves both menus: on a screen they are looked for, and ours laid round where they are found:
//! [`super::find_menu`], [`layout_at`].)
//!
//! **Around the wheel Orbiters is a second wheel:** one ring of six equal cells, each as wide as a slice of VRChat's and on the same angles, so that VRChat's spokes run on
//! through its gaps (Enzo: "more circular [...] so it feels more like an extension of it"; the first judges: capture must not own it). A cell can bloom a second, outer ring
//! ([`Group`]): the 3D pictures' choices, the music's controls.
//!
//! **The Quick Menu** is a canvas that scales with the height down to 16:9 and, narrower than that, somewhat less: `height / 720 * min(1, aspect / (16/9)) ^ 0.28` (fitted
//! on 900 x 720, 1000 x 900, 800 x 800: within 1%), centred on the window's width and at 0.55 of its height. Its units here are pixels of a 1280 x 720 window from that centre.
//! Orbiters is **one wing docked to My Profile's outer edge**, of its height and width, as VRChat's own wings are. Where the window has no room for it, it lies in My Profile's
//! place, as another wing would.

use egui::{pos2, vec2, Pos2, Rect, Vec2};

/// The two menus with a place around them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Around {
    Wheel,
    QuickMenu,
    /// VRChat's camera panel, where it is seen: in a headset (`camera_track`), and on the desktop in the middle of VRChat's window
    /// (`detect::camera_panel`, [`camera_on_screen`]).
    Camera,
}

/// The wheel in a window of this client size: its centre and radius, in pixels.
pub fn wheel(client: Vec2) -> (Pos2, f32) {
    let (w, h) = (client.x, client.y);
    (pos2(w / 2.0 + 0.1556 * h, h / 2.0 + 0.1583 * h), 0.139 * h)
}

/// What one Quick Menu unit is in pixels, and where its centre is.
pub fn quick_menu(client: Vec2) -> (Pos2, f32) {
    let (w, h) = (client.x, client.y);
    let aspect = w / h.max(1.0);
    let scale = (h / 720.0) * (aspect / (16.0 / 9.0)).min(1.0).powf(0.28);
    (pos2(w / 2.0, 0.55 * h), scale)
}

/// The Quick Menu's bottom row of icons, in its units from its centre: rocket, bell, pin, camera, sound, chat, gear. They are on every page of it and nowhere else: what
/// tells it from the Main Menu and from anything in a world.
pub const QM_ICONS_Y: f32 = 224.0;
pub const QM_ICONS_X: [f32; 7] = [-132.0, -88.0, -44.0, 0.0, 44.0, 88.0, 132.0];

/// Where the ring starts and ends, in hundredths of the wheel's radius: just off VRChat's rim, a band about as deep as VRChat's own slices are long.
pub const RING_INNER: f32 = 106.0;
pub const RING_OUTER: f32 = 172.0;
/// The ring that blooms outside it.
pub const BLOOM_INNER: f32 = 176.0;
// Nearly as deep as the first ring and a little more: its cells are half as wide, and a name, an icon and a laser want the room (round 19's judges).
pub const BLOOM_OUTER: f32 = 250.0;
/// What separates two cells, and the cells' corners, in those units.
// Gaps of the tiles' kind: cells that read as Orbiters' tiles round the wheel, not as a second VRChat ring (round 14's judges).
const RING_GAP: f32 = 6.0;
const RING_CORNER: f32 = 9.0;

/// Where the wheel's "Show Orbiters" lies while its ring is hidden (batch 1213, Enzo: "with smaller text and bending a bit around the top of the wheel"): a short
/// band along the top of VRChat's wheel, just off its rim where the ring's own cells start, as the ring's cells are attached to it. The band drawn is as long as
/// its words need ([`super::panels`]), centred on the top; this is the most it may take.
pub const WHEEL_SHOW: Ring = Ring { from: -42.0, to: 42.0, inner: RING_INNER, outer: RING_INNER + 24.0 };

/// The wheel's "Show Orbiters" while its ring is hidden ([`WHEEL_SHOW`]): around VRChat's window of `client` pixels on a screen, or in the wheel's units (a headset).
pub fn wheel_show(client: Option<Vec2>) -> Option<Placed> {
    wheel_show_at(client.map(|client| (client, frame(Around::Wheel, client))))
}

/// The same round a wheel whose centre and unit in the window are these.
pub fn wheel_show_at(on_screen: Option<(Vec2, (Pos2, f32))>) -> Option<Placed> {
    let bounds = WHEEL_SHOW.bounds();
    match on_screen {
        None => Some(Placed { zone: Zone::WheelHide, rect: bounds, center: pos2(0.0, 0.0), unit: 1.0 }),
        Some((client, (center, unit))) => {
            let rect = Rect::from_min_max(center + bounds.min.to_vec2() * unit, center + bounds.max.to_vec2() * unit);
            let rect = Rect::from_min_max(rect.min.round(), rect.max.round());
            Rect::from_min_size(pos2(0.0, 0.0), client).shrink(EDGE).contains_rect(rect).then_some(Placed { zone: Zone::WheelHide, rect, center, unit })
        }
    }
}

/// Whether `placed` is the wheel's Show bent along its top ([`wheel_show`]), not its Hide.
pub fn is_wheel_show(placed: &Placed) -> bool {
    placed.zone == Zone::WheelHide && (placed.logical() - WHEEL_SHOW.bounds().size()).length() < 3.0
}

/// A cell of a ring: from and to, in degrees clockwise from straight up, and its radii.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    pub from: f32,
    pub to: f32,
    pub inner: f32,
    pub outer: f32,
}

/// A point at a radius and an angle (degrees clockwise from straight up), y down.
pub fn polar(radius: f32, degrees: f32) -> Vec2 {
    let (s, c) = degrees.to_radians().sin_cos();
    vec2(radius * s, -radius * c)
}

impl Ring {
    const fn cell(from: f32, to: f32) -> Self {
        Self { from, to, inner: RING_INNER, outer: RING_OUTER }
    }

    const fn bloom(from: f32, to: f32) -> Self {
        Self { from, to, inner: BLOOM_INNER, outer: BLOOM_OUTER }
    }

    pub fn middle(&self) -> f32 {
        (self.from + self.to) / 2.0
    }

    /// Where its content centres: a little outside its middle radius, where it is wider.
    pub fn anchor(&self) -> Vec2 {
        polar(self.inner + (self.outer - self.inner) * 0.52, self.middle())
    }

    /// How wide it is across, at its anchor.
    pub fn room(&self) -> f32 {
        let radius = self.inner + (self.outer - self.inner) * 0.52;
        2.0 * radius * ((self.to - self.from) / 2.0).to_radians().sin() - RING_GAP - 12.0
    }

    /// The rectangle holding it.
    pub fn bounds(&self) -> Rect {
        let mut points = vec![polar(self.inner, self.from), polar(self.inner, self.to), polar(self.outer, self.from), polar(self.outer, self.to)];
        let mut at = (self.from / 90.0).ceil() * 90.0;
        while at <= self.to {
            points.push(polar(self.outer, at));
            points.push(polar(self.inner, at));
            at += 90.0;
        }
        let mut rect = Rect::NOTHING;
        for p in points {
            rect.extend_with(p.to_pos2());
        }
        rect
    }

    /// How much of a pixel at `p` (from the wheel's centre, in units) is on the cell: 0 to 1 over `soft` units at its edge, with rounded corners and a gap to its
    /// neighbours of the same width all along.
    pub fn coverage(&self, p: Vec2, soft: f32) -> f32 {
        let r = p.length();
        let angle = p.x.atan2(-p.y).to_degrees();
        let half = (self.to - self.from) / 2.0;
        let off = (angle - self.middle() + 540.0).rem_euclid(360.0) - 180.0;
        let along = r * (half - off.abs()).to_radians().sin() - RING_GAP / 2.0;
        let across = (r - self.inner).min(self.outer - r);
        let (x, y) = (RING_CORNER - across, RING_CORNER - along);
        let distance = if x > 0.0 && y > 0.0 { RING_CORNER - (x * x + y * y).sqrt() } else { across.min(along) };
        (distance / soft + 0.5).clamp(0.0, 1.0)
    }

    pub fn contains(&self, p: Vec2) -> bool {
        self.coverage(p, 0.001) >= 0.5
    }
}

/// A second ring blooming out of a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Pictures,
    Playing,
}

impl Group {
    /// The cell it blooms from.
    pub fn parent(self) -> Zone {
        match self {
            Group::Pictures => Zone::WheelPictures,
            Group::Playing => Zone::WheelPlaying,
        }
    }

    pub fn cells(self) -> &'static [Zone] {
        match self {
            // Its two 3D pictures: a recording starts beside VRChat's camera alone (Enzo, F15).
            Group::Pictures => &[Zone::BloomPeople, Zone::BloomWorld],
            Group::Playing => &[Zone::BloomPrevious, Zone::BloomNext],
        }
    }
}

/// Orbiters' parts. Around the wheel: the ring's cells clockwise from straight up. Around the Quick Menu: its wing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zone {
    /// Over a corner, while a sheet is up: takes the sheet and all with it away for a moment, to reach VRChat's own menus, and brings them back as they were.
    SheetPeek,
    /// In a headset, over All tools' top edge at its right end, with nothing around them: VRChat's servers' status and what Orbiters uses, out of its head,
    /// which says what is pointed at (Enzo, batch 1205: "put the status and resources usage buttons floating above the window to remove the clipping").
    /// Placed from the sheet's head as [`Zone::SheetPeek`] is ([`super::panels::corner_place`]), it goes wherever the sheet goes.
    SheetCorner,
    /// Around VRChat's camera panel, in its plane: a column of tiles beside it on the side with room (two 3D pictures, Record, the QR code), what they have to say
    /// under it with a button when there is one to press, four corners round its picture while it looks for a code, and the page a code opened, over its top edge.
    CameraPeople,
    CameraWorld,
    CameraRecord,
    /// Quick `.mp4` video recording button (Windows only, hidden where unsupported).
    CameraVideo,
    /// "Record 1st person video" (batch 1233): what the player sees, over Video; on a screen, beside Links.
    CameraFirstPerson,
    CameraQr,
    /// The camera's Links button (batch 1215): in a headset a small round button up beside the QR code's, an icon alone; on the desktop a
    /// tile of its own under the QR code's (Enzo: next to it, not in it). A press reads the text the camera sees once and lists its links.
    CameraLinks,
    /// In a headset, a small round button at the cluster's top right corner (batch 1218, the owner: the tools once stayed after the camera
    /// closed): hides the camera's tools until VRChat's camera opens again. Not on the desktop, whose window closes with the camera.
    CameraClose,
    /// The links the camera read, to pick one: over the camera's top edge in a headset, where a code's page then opens; on a screen right of
    /// the panel, where the framing picker goes.
    CameraLinkList,
    /// Framing guide control: opens [`Zone::CameraFramingPicker`].
    CameraFraming,
    /// Framing guide choice panel (Social media + Broadcast and film + Crop video to guide).
    CameraFramingPicker,
    /// Framing guide overlay drawn directly over VRChat's camera viewfinder (click-through).
    CameraGuide,
    /// Translate, in a headset: beside the QR code, out from the column (both read what the camera shows); the column has no room for a fifth tile
    /// down VRChat's panel (batch 1130 M round 10).
    CameraTranslate,
    /// Only while the avatar worn is known to have no capture kit (Enzo, batch 1209): beside the two locked 3D pictures, where nothing else is,
    /// the way to take one now (the public N4N0 demo avatar) and the way to have one's own avatar take them (Orbiters' window on Unity
    /// projects, its dialog that adds N4N0 open). On the desktop the column's outer slots by the 3D pictures; in a headset between them,
    /// where the length's arc is with the kit.
    CameraKitDemo,
    CameraKitAdd,
    CameraCaption,
    CameraAct,
    CameraScan,
    /// A 3D picture's timer, over the column: off, 3, 5 or 10 s (Enzo 2026-12-03). In a headset (batch 1206, Enzo's draft) an arc of chips
    /// between the two 3D pictures, with "…" for the rest (Off, and Record).
    CameraTimer,
    /// In a headset (batch 1206): the 3D pictures' length ("Quality", a duration of 1, 4 or 8 s), an arc of three chips under the timer's.
    CameraLength,
    /// In a headset (batch 1206): where the camera's tools float. On the camera: Left hand, Reposition (a little higher, between them), Right
    /// hand. Above a hand: Center (the way back, in Reposition's part) and the other hand.
    CameraLeftHand,
    CameraReposition,
    CameraRightHand,
    /// In a headset (batch 1235), a small round button beside Translation, as Links is beside the QR code: "Grab to drag", all the tools with the
    /// hand that holds it. Where the avatar has no N4N0 it takes Reposition's part, and "Update" is here.
    CameraDrag,
    /// The timer's seconds, large, over the camera's top edge: read from the lens side as well while posing.
    CameraCount,
    /// While the person lines our tools up with VRChat's camera (batch 1129 J): the corners round where we have its picture, which a laser drags.
    CameraLineUp,
    /// A press of Reposition (`camera_reposition`): four markers just off VRChat's panel's corners, on the plane where the tools have it, for under
    /// a second. The eye's picture of them against VRChat's panel says where the panel really is. Nothing here is pressed.
    CameraPattern,
    CameraWebBar,
    CameraWeb,
    /// Right after a 3D picture, under what the tiles say (REQUEST13): "Share to …" and "Share publicly", then how each share
    /// goes and what it earned. Never on the camera's picture or its buttons.
    CameraShare,
    /// The same on a screen, as a column at the panel's right: under the panel is VRChat's row of buttons, the caption
    /// and the window's foot (no room at 720 tall), and where the add-on clicks.
    CameraShareDesk,
    /// "Share to …" in a headset: the friends to choose, over the camera's top edge where a code's page goes (never both).
    CameraChooser,
    /// While a recording runs: its clock and Stop, under the wheel and under the wing (Enzo, F13). Nothing here starts one.
    WheelStop,
    QmStop,
    /// "Share 3D capture" under the wing's foot (REQUEST18 3), where Stop is while a recording runs (never both): the world
    /// the person is in has a capture on this computer and none shared publicly. Its picture, its share's progress, and the
    /// first time's question.
    QmShare,
    /// In a headset, Quit everything (batch 1214 item 22, the owner's img 07): over the wing's tiles at their outer end, in the row of the
    /// beta's chip, under the caption's card when one shows; one press from the Quick Menu where it was a press of All tools and one in
    /// its head. A round power button, red when it waits for its
    /// second press; pointed at, the caption under it says what it does, and while it runs the view darkens with what goes on
    /// (`overlay::quit_veil`). Never on a screen (nothing of SteamVR's to close there).
    QmQuit,
    /// The update button (batch 1264, the owner's words: "a button like the one we have at the top left of the desktop window when an
    /// update is available"), only while there is one: over the wing's tiles. On a screen in the row of the wing's name, beside N4N0's
    /// mark; in a headset a row of its own right over the beta's chip and Quit everything. The caption stands over it. The strip has it in
    /// its first column instead.
    QmUpdate,
    /// Straight up, where the eyes go first: 3D world search.
    WheelWorlds,
    WheelYouTube,
    WheelPlaying,
    /// Everything Orbiters has, on one sheet.
    WheelAll,
    WheelInstances,
    /// 3D pictures: its second ring holds what it takes.
    WheelPictures,
    BloomPeople,
    BloomWorld,
    BloomPrevious,
    BloomNext,
    /// What is pointed at, in words, above the ring. Nothing presses here.
    WheelCaption,
    /// A dark veil over VRChat's own wheel while the mouse points at the ring: only one menu then looks active. Nothing presses here.
    WheelVeil,
    /// In VR only: the ring's close, for when VRChat's wheel closed without its button.
    WheelHide,
    /// Our own wheel where VRChat's would stand, and the row under the page of our own Quick Menu: only while the avatar is worn before
    /// VRChat has an instance ([`super::before`]), when neither of VRChat's is there.
    WheelMenu,
    QmBefore,
    /// The wing docked to the Quick Menu, each tile a part of its own with nothing behind them, so that each can move by itself in VR (Enzo). Its name, its six tiles, what plays.
    WingName,
    WingWorlds,
    WingYouTube,
    WingInstances,
    WingPictures,
    WingTalk,
    WingAll,
    WingPlaying,
    /// Over Now playing (batch 1201 D, Enzo: "Above the 'Now playing' tile, put a new text input where the user can either
    /// message the assistant or a friend"): N4N0 and three people as faces, More, the field and its microphone.
    WingSocial,
    /// The wing's tiles in a row under the Quick Menu's tabs, where the window has no room beside it: VRChat's own panels stay uncovered.
    QmStrip,
    /// What is pointed at, in words, right above the wing.
    QmCaption,
    /// The sheet's back: over the Quick Menu's panels down to the main panel's own bottom edge, so that VRChat's tabs stay, with a head.
    SheetBack,
    /// Under a sheet on the desktop: says what is pointed at, over VRChat's tooltip for what the sheet hides.
    SheetHint,
    /// The page on the sheet. Input to VRChat is blocked while pointing here.
    Takeover,
}

/// The foot of "Share 3D capture" under the wing ([`Zone::QmShare`]): one compact row since batch 1201 B round 2 (Enzo: "smaller ... so
/// it takes less vertical space"), 42 units tall where it was 102 (its foot at 315), still a laser's size.
pub const QM_SHARE_FOOT: f32 = 255.0;

/// Quit everything's round button over the wing ([`Zone::QmQuit`]), across: a little more than the beta chip's row, whose middle it
/// shares, clear of the Hide pill under it.
pub const QM_QUIT: f32 = 26.0;

/// How far above its place the wing's caption lies in a headset, where the wing's name pill (with Hide tiles) is under it.
pub const QM_CAPTION_OVER_THE_NAME: f32 = 34.0;

/// The update button's row ([`Zone::QmUpdate`]), and the gap from it to what stands over or under it.
pub const QM_UPDATE: f32 = 32.0;
pub const QM_UPDATE_GAP: f32 = 5.0;

impl Zone {
    pub const WHEEL: [Zone; 13] = [
        Zone::WheelVeil,
        Zone::WheelWorlds,
        Zone::WheelYouTube,
        Zone::WheelPlaying,
        Zone::WheelAll,
        Zone::WheelInstances,
        Zone::WheelPictures,
        Zone::BloomPeople,
        Zone::BloomWorld,
        Zone::BloomPrevious,
        Zone::BloomNext,
        Zone::WheelCaption,
        Zone::WheelStop,
    ];
    pub const WING: [Zone; 9] = [Zone::WingName, Zone::WingWorlds, Zone::WingYouTube, Zone::WingInstances, Zone::WingPictures, Zone::WingTalk, Zone::WingAll, Zone::WingSocial, Zone::WingPlaying];
    pub const QUICK_MENU: [Zone; 14] = [
        Zone::WingName,
        Zone::WingWorlds,
        Zone::WingYouTube,
        Zone::WingInstances,
        Zone::WingPictures,
        Zone::WingTalk,
        Zone::WingAll,
        Zone::WingSocial,
        Zone::WingPlaying,
        Zone::QmCaption,
        Zone::QmStop,
        Zone::QmShare,
        Zone::QmQuit,
        Zone::QmUpdate,
    ];

    /// The zones around a menu.
    pub const CAMERA: [Zone; 32] = [
        Zone::CameraScan,
        Zone::CameraGuide,
        Zone::CameraTimer,
        Zone::CameraLength,
        Zone::CameraLeftHand,
        Zone::CameraReposition,
        Zone::CameraRightHand,
        Zone::CameraDrag,
        Zone::CameraCount,
        Zone::CameraLineUp,
        Zone::CameraPattern,
        Zone::CameraPeople,
        Zone::CameraWorld,
        Zone::CameraRecord,
        Zone::CameraVideo,
        Zone::CameraFirstPerson,
        Zone::CameraQr,
        Zone::CameraFraming,
        Zone::CameraFramingPicker,
        Zone::CameraTranslate,
        Zone::CameraKitDemo,
        Zone::CameraKitAdd,
        Zone::CameraCaption,
        Zone::CameraAct,
        Zone::CameraWebBar,
        Zone::CameraWeb,
        Zone::CameraShare,
        Zone::CameraShareDesk,
        Zone::CameraChooser,
        Zone::CameraLinks,
        Zone::CameraLinkList,
        Zone::CameraClose,
    ];

    pub fn around(around: Around) -> &'static [Zone] {
        match around {
            Around::Wheel => &Self::WHEEL,
            Around::QuickMenu => &Self::QUICK_MENU,
            Around::Camera => &Self::CAMERA,
        }
    }

    /// Which menu its place is measured from.
    pub fn menu(self) -> Around {
        if Self::CAMERA.contains(&self) {
            Around::Camera
        } else if Self::WHEEL.contains(&self) || matches!(self, Zone::WheelHide | Zone::WheelMenu) {
            Around::Wheel
        } else {
            Around::QuickMenu
        }
    }

    /// Its cell, when it is one of a ring's.
    pub fn ring(self) -> Option<Ring> {
        Some(match self {
            Zone::WheelWorlds => Ring::cell(-30.0, 30.0),
            Zone::WheelYouTube => Ring::cell(30.0, 90.0),
            Zone::WheelPlaying => Ring::cell(90.0, 150.0),
            Zone::WheelAll => Ring::cell(150.0, 210.0),
            Zone::WheelInstances => Ring::cell(210.0, 270.0),
            Zone::WheelPictures => Ring::cell(270.0, 330.0),
            // One arc beside its parent, of one depth, as the ring is: short of the top, where the caption right over the ring lies.
            Zone::BloomPeople => Ring::bloom(285.0, 315.0),
            Zone::BloomWorld => Ring::bloom(255.0, 285.0),
            Zone::BloomPrevious => Ring::bloom(90.0, 120.0),
            Zone::BloomNext => Ring::bloom(120.0, 150.0),
            _ => return None,
        })
    }

    /// The second ring it belongs to.
    pub fn group(self) -> Option<Group> {
        match self {
            Zone::BloomPeople | Zone::BloomWorld => Some(Group::Pictures),
            Zone::BloomPrevious | Zone::BloomNext => Some(Group::Playing),
            _ => None,
        }
    }

    /// The second ring it opens, when it is a cell that blooms.
    pub fn blooms(self) -> Option<Group> {
        match self {
            Zone::WheelPictures => Some(Group::Pictures),
            Zone::WheelPlaying => Some(Group::Playing),
            _ => None,
        }
    }

    /// Takes 3D pictures: there only where VRChat's stream camera can be read (Spout, which a Mac has not).
    pub fn needs_the_camera_s_frames(self) -> bool {
        self == Zone::WheelPictures || self.group() == Some(Group::Pictures) || Self::CAMERA.contains(&self)
    }

    /// Nothing is pressed here: the pointer and a click pass through to what is under it.
    pub fn passes_clicks(self) -> bool {
        matches!(self, Zone::WheelCaption | Zone::QmCaption | Zone::CameraCaption | Zone::CameraScan | Zone::CameraGuide | Zone::CameraCount | Zone::CameraPattern | Zone::WheelVeil | Zone::SheetHint)
    }

    /// A part that shows only while it has something to do (a recording to stop, a code being looked for, a page opened, a button to offer): it joins the menu's
    /// parts and leaves them as that changes ([`super::Panels::set_open`]).
    pub fn only_while_needed(self) -> bool {
        matches!(self, Zone::WheelStop | Zone::QmStop | Zone::QmShare | Zone::QmQuit | Zone::QmUpdate | Zone::CameraTranslate | Zone::CameraAct | Zone::CameraScan | Zone::CameraGuide | Zone::CameraFramingPicker | Zone::CameraTimer | Zone::CameraCount | Zone::CameraLineUp | Zone::CameraPattern | Zone::CameraWebBar | Zone::CameraWeb | Zone::CameraShare | Zone::CameraShareDesk | Zone::CameraChooser | Zone::CameraLinkList)
            // The headset's cluster over the camera (batch 1206): each part steps away while a page stands where it is, and Record is the desktop's.
            || self.in_camera_cluster()
            || self == Zone::CameraRecord
    }

    /// Two parts that never show together, which may share a place: the length's arc needs the capture kit, the kit's two buttons its
    /// absence (batch 1209).
    pub fn never_with(self, other: Zone) -> bool {
        let kit = |z: Zone| matches!(z, Zone::CameraKitDemo | Zone::CameraKitAdd);
        (self == Zone::CameraLength && kit(other)) || (kit(self) && other == Zone::CameraLength)
    }

    /// One of the round buttons and arcs that float together over VRChat's camera in a headset, or above a hand (batch 1206, Enzo's draft): each
    /// a part of its own on its own spring.
    pub fn in_camera_cluster(self) -> bool {
        matches!(
            self,
            Zone::CameraWorld
                | Zone::CameraPeople
                | Zone::CameraTimer
                | Zone::CameraLength
                | Zone::CameraQr
                | Zone::CameraLinks
                | Zone::CameraClose
                | Zone::CameraVideo
                | Zone::CameraFirstPerson
                | Zone::CameraFraming
                | Zone::CameraTranslate
                | Zone::CameraLeftHand
                | Zone::CameraReposition
                | Zone::CameraRightHand
                | Zone::CameraDrag
                | Zone::CameraKitDemo
                | Zone::CameraKitAdd
        )
    }

    /// Its place in the menu's units from the menu's centre, y down: around the wheel in hundredths of its radius (a 1280 x 720 window's pixels, nearly), around the Quick
    /// Menu in its units.
    pub fn units(self) -> Rect {
        if let Some(ring) = self.ring() {
            return ring.bounds();
        }
        let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
        match self {
            // Right over the ring: what to do with it is said where the eyes are.
            // Clear of the ring's top and its curved names (round 11's judges found it against them).
            Zone::WheelCaption => r(-220.0, -254.0, 220.0, -196.0),
            Zone::WheelVeil => r(-109.0, -109.0, 109.0, 109.0),
            // Level with the caption over the ring, past its right end: clear of the ring and of either second ring (a judge found it sitting on the rim), and still beside them.
            // Nearer the ring than it was (round 12's judges found it detached), still clear of the second rings and the caption.
            // Level with the caption's pill, in its row, as the wing's Hide sits beside its name (round 14's judges saw it lower and off to the side).
            // In a headset the caption's pill ends at its zone's right edge, so this follows it at once (round 15's judges).
            // Over the caption, on the ring's axis: the caption's pill centred over the ring's top and this right over it (rounds 14 and 16 to 18: both hung off to the
            // ring's upper right, whatever was tried beside the caption).
            Zone::WheelHide => r(-56.0, -306.0, 56.0, -268.0),
            // VRChat's wheel, rim and all.
            Zone::WheelMenu => r(-102.0, -102.0, 102.0, 102.0),
            // Where VRChat's tabs would be, clear of the page's foot.
            Zone::QmBefore => r(-280.0, 206.0, 280.0, 242.0),
            // As tall as My Profile and as wide, beside it.
            // As tall as My Profile and as wide, beside it.
            Zone::WingName => r(362.0, -150.0, 524.0, -120.0),
            Zone::WingWorlds => wing_tile(0.0, 0.0),
            Zone::WingYouTube => wing_tile(1.0, 0.0),
            Zone::WingInstances => wing_tile(0.0, 1.0),
            Zone::WingPictures => wing_tile(1.0, 1.0),
            Zone::WingTalk => wing_tile(0.0, 2.0),
            Zone::WingAll => wing_tile(1.0, 2.0),
            // Its foot level with VRChat's main panel's (round 15's judges, mockup-sonnet-1): the sheet ends there too.
            Zone::WingPlaying => r(362.0, 144.0, 524.0, 205.5),
            // Between the tiles and Now playing (batch 1201 D): the tiles are lower for it, the wing as tall as it was.
            Zone::WingSocial => r(362.0, 72.0, 524.0, 138.0),
            Zone::QmStrip => r(-300.0, 266.0, 300.0, 318.0),
            // On the wing, as wide as it, right over its name: its words wrap, and it is as high as they take.
            // Its foot where the wing's name pill is: on a screen the name heads it (the pill is not there); a headset keeps it above that pill ([`QM_CAPTION_OVER_THE_NAME`]).
            // As high as its card can be (Request16 2: at 108 the card with the name's row and a three-line hint lost its top, the panel ending under it): the name's
            // row, two lines of what it is and three of what it says, in any of the five languages ([`super::panels::WING_WORDS_HIGH`]). The card is laid from the
            // foot, so a shorter one sits where it did; what is over it is clear and takes no press.
            Zone::QmCaption => r(362.0, -120.0 - super::panels::WING_WORDS_HIGH, 524.0, -120.0),
            // The Quick Menu's panels and the FPS line over them, ending where its main panel ends: its tab row and badge stay VRChat's.
            // Clear of what VRChat has over its menu, down over its main panel's foot.
            Zone::SheetBack => r(-352.0, -240.0, 352.0, 205.5),
            // Under the tab row, where VRChat's own tooltip for what lies under the pointer appears.
            Zone::SheetHint => r(-300.0, 268.0, 300.0, 302.0),
            Zone::SheetPeek => show_pill_units(180.0, 30.0),
            // Its real place is the sheet's head's ([`super::panels::corner_place`]): this one is never used as it is.
            Zone::SheetCorner => r(0.0, -290.0, 352.0, -248.0),
            // In the panel's own units (its picture 410 x 220, from its middle, y down; VRChat's row of buttons hangs under it from about x -165 to 150, y 113 to 158).
            // In a headset (batch 1206, Enzo's draft): one cluster over its top edge, round buttons each with its name under it and nothing behind them, a
            // little wider than the camera. World picture left and People picture right, the timer's arc and the length's between them; then the QR code,
            // Left hand, Reposition (a little higher), Right hand, Translation. Read from the draft at 0.78 units a pixel. The desktop's column is
            // [`camera_on_screen`]'s ([`camera_tile`]); Record is only there (in a headset it is behind the timer's "…").
            Zone::CameraWorld => cluster(-274.0, -262.0, -134.0, -136.0),
            Zone::CameraPeople => cluster(134.0, -262.0, 274.0, -136.0),
            Zone::CameraTimer => cluster(-128.0, -298.0, 128.0, -206.0),
            Zone::CameraLength => cluster(-72.0, -204.0, 72.0, -96.0),
            // The second row by its circles' feet (batch 1206 round 2, Enzo: names "at three different heights"): the QR code, the hands and
            // Translation on one baseline, Reposition 14 higher, the keystone of the middle three's arch; mirrored. (Hands 6 higher read as
            // a near miss to both critics.)
            Zone::CameraQr => cluster(-222.0, -102.0, -112.0, 0.0),
            // Smaller, up beside the QR code's circle toward the middle (batch 1215): clear of the World picture's name over it, of the kit's
            // buttons and of the length's arc beside it, nearer the QR code than anything else.
            Zone::CameraLinks => cluster(-148.0, -135.0, -114.0, -103.0),
            // The cluster's top right corner, over Framing and right of the People picture's name: nothing else reaches it, with the kit or
            // without, over the camera or above a hand.
            Zone::CameraClose => cluster(302.0, -298.0, 336.0, -264.0),
            Zone::CameraLinkList => r(-CAMERA_HALF[0], CAMERA_WEB_BAR[1] - super::panels::links_picker::VR_TALL, CAMERA_HALF[0], CAMERA_WEB_BAR[1]),
            Zone::CameraVideo => cluster(-336.0, -102.0, -226.0, 0.0),
            // Over Video, left of the World picture: the cluster stays as wide as it was, or this one alone would step away with the camera
            // held beside the Quick Menu.
            Zone::CameraFirstPerson => cluster(-336.0, -190.0, -276.0, -106.0),
            Zone::CameraTranslate => cluster(112.0, -102.0, 222.0, 0.0),
            Zone::CameraFraming => cluster(226.0, -102.0, 336.0, 0.0),
            Zone::CameraFramingPicker => r(-CAMERA_HALF[0], CAMERA_WEB_BAR[1] - super::panels::framing_picker::VR_PICKER_TALL, CAMERA_HALF[0], CAMERA_WEB_BAR[1]),
            Zone::CameraGuide => r(-CAMERA_HALF[0], -CAMERA_HALF[1], CAMERA_HALF[0], CAMERA_HALF[1]),
            Zone::CameraLeftHand => cluster(-108.0, -66.0, -40.0, 0.0),
            Zone::CameraReposition => cluster(-36.0, -80.0, 36.0, -14.0),
            Zone::CameraRightHand => cluster(40.0, -66.0, 108.0, 0.0),
            // Links' place, mirrored: up beside Translation's circle.
            Zone::CameraDrag => cluster(114.0, -135.0, 148.0, -103.0),
            Zone::CameraRecord => camera_tile(2),
            // Without the capture kit (batch 1209): between the locked 3D pictures, under the timer's arc, where the length's arc is with
            // the kit (it never shows without: [`super::panels::needed`]); side by side, inside the cluster's width.
            // As wide as their names need (their circles are as tall as the part leaves): clear of the Links button by the QR code (batch 1215).
            Zone::CameraKitDemo => cluster(-110.0, -202.0, -6.0, -106.0),
            Zone::CameraKitAdd => cluster(6.0, -202.0, 110.0, -106.0),
            // Under VRChat's row of buttons, from the column's outer edge: what the tiles have to say, and a button for it at its end.
            Zone::CameraCaption => r(CAMERA_COLUMN_OUT, CAMERA_UNDER[0], 64.0, CAMERA_UNDER[1]),
            Zone::CameraAct => r(72.0, CAMERA_UNDER[0], 296.0, CAMERA_UNDER[0] + 34.0),
            // Corners just off the picture's own while a code is looked for: outside it, clear of the column and of VRChat's buttons.
            Zone::CameraScan => r(-CAMERA_HALF[0] - CAMERA_SCAN_OUT, -CAMERA_HALF[1] - CAMERA_SCAN_OUT, CAMERA_HALF[0] + CAMERA_SCAN_OUT, CAMERA_HALF[1] + CAMERA_SCAN_OUT),
            // Over the camera's middle, above its top edge (never on its picture): as tall as a hand, for the person posing a few steps off. With the
            // cluster over the camera it takes the two arcs' place between the 3D pictures, which step away while it counts ([`super::panels::needed`]);
            // with the cluster above a hand, [`camera_count_alone`].
            Zone::CameraCount => cluster(-128.0, -298.0, 128.0, -96.0),
            // The same corners, while they are lined up by hand: the person matches them to VRChat's picture.
            Zone::CameraLineUp => r(-CAMERA_HALF[0] - CAMERA_SCAN_OUT, -CAMERA_HALF[1] - CAMERA_SCAN_OUT, CAMERA_HALF[0] + CAMERA_SCAN_OUT, CAMERA_HALF[1] + CAMERA_SCAN_OUT),
            // Reposition's markers, just off the picture's corners ([`super::camera_reposition::PATTERN_HALF`]).
            Zone::CameraPattern => r(-super::camera_reposition::PATTERN_HALF[0], -super::camera_reposition::PATTERN_HALF[1], super::camera_reposition::PATTERN_HALF[0], super::camera_reposition::PATTERN_HALF[1]),
            // Over the camera's top edge, never in front of it: its bar nearest the camera, the page above. Stood up on that edge in a headset ([`super::vr`]).
            Zone::CameraWebBar => r(-CAMERA_HALF[0], CAMERA_WEB_BAR[0], CAMERA_HALF[0], CAMERA_WEB_BAR[1]),
            Zone::CameraWeb => r(-CAMERA_HALF[0], CAMERA_WEB_BAR[0] - 6.0 - CAMERA_WEB_TALL, CAMERA_HALF[0], CAMERA_WEB_BAR[0] - 6.0),
            // Under what the tiles say, from the column's outer edge to the picture's right edge: in reach of the hand that
            // holds the camera, clear of VRChat's row of buttons and of the caption.
            Zone::CameraShare => r(CAMERA_COLUMN_OUT, CAMERA_SHARE[0], CAMERA_HALF[0], CAMERA_SHARE[1]),
            // On a screen: right of the picture with the column's gap, from its top, two buttons over each other.
            Zone::CameraShareDesk => r(CAMERA_HALF[0] + CAMERA_GAP, -CAMERA_HALF[1], CAMERA_HALF[0] + CAMERA_GAP + 190.0, -CAMERA_HALF[1] + 308.0),
            // Where a code's page goes, as tall as it and its bar: stood up on the camera's top edge in a headset.
            Zone::CameraChooser => r(-CAMERA_HALF[0], CAMERA_WEB_BAR[1] - CAMERA_CHOOSER_TALL, CAMERA_HALF[0], CAMERA_WEB_BAR[1]),
            // Right under the ring, whose foot is free in any window: in reach, and over nothing of VRChat's.
            Zone::WheelStop => r(-78.0, 188.0, 78.0, 228.0),
            // Under the wing's foot, as wide as it.
            Zone::QmStop => r(362.0, 213.0, 524.0, 249.0),
            // The same place, as wide as the wing: one row, its thumbnail, its words, its cross (batch 1201 B round 2).
            Zone::QmShare => r(362.0, 213.0, 524.0, QM_SHARE_FOOT),
            // At the wing's outer end, in the beta chip's row at the caption's foot (batch 1214, img 07), lifted with the caption in a headset.
            Zone::QmQuit => {
                let middle = -120.0 - super::panels::BETA_ROW / 2.0;
                r(524.0 - QM_QUIT, middle - QM_QUIT / 2.0, 524.0, middle + QM_QUIT / 2.0)
            }
            // Where the wing's name is on a screen; lifted over the beta's row in a headset ([`super::vr::quick_menu_places`]).
            Zone::QmUpdate => r(362.0, -120.0 - QM_UPDATE, 524.0, -120.0),
            // N4N0's pages' own shape, 704 wide.
            Zone::Takeover => r(-352.0, -196.0, 352.0, 200.0),
            _ => unreachable!("the rings' cells return above"),
        }
    }

/// Where it lies where its first place does not fit: the caption, under the strip.
    fn fallback(self) -> Option<Rect> {
        let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
        match self {
            // One line, close under the strip: two were squeezed against the window's foot.
            // Clear of the strip by about 8 px (round 16's judges found them touching).
            Zone::QmCaption => Some(r(-300.0, 330.0, 300.0, 360.0)),
            Zone::SheetPeek => Some(show_pill_units(180.0, 30.0)),
            _ => None,
        }
    }
}

/// Half VRChat's camera's picture, in its units (`camera_track::PANEL_SIZE`).
pub const CAMERA_HALF: [f32; 2] = [205.0, 110.0];
/// The gap between the picture's edge and the column: about 13 mm at the panel's usual size, so that they never touch as tracking moves them a little.
pub const CAMERA_GAP: f32 = 18.0;
const CAMERA_TILE: [f32; 2] = [92.0, 60.0];
/// The desktop's timer over the column: its gap to the column's top, and how tall it is.
const CAMERA_TIMER: [f32; 2] = [8.0, 34.0];
/// The headset's cluster's foot (batch 1206): this far over the camera's top edge, about 11 mm, so that tracking never brings it onto the picture.
pub const CAMERA_CLUSTER_GAP: f32 = 16.0;
/// Where the cluster's foot is, in the panel's units (y down): its parts are laid from it ([`cluster`]).
pub const CAMERA_CLUSTER_FOOT: f32 = -CAMERA_HALF[1] - CAMERA_CLUSTER_GAP;

/// A part of the cluster, from the middle of its foot (y up is negative), as a rectangle in the panel's units.
fn cluster(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(pos2(x0, y0 + CAMERA_CLUSTER_FOOT), pos2(x1, y1 + CAMERA_CLUSTER_FOOT))
}

/// The cluster above a hand (batch 1206): the same parts, in the same units from the same foot, but for the row under the QR code and
/// Translation, which holds Center (the way back to the camera, in Reposition's part) and the other hand's button, side by side and level
/// (Enzo's draft, its left half). What the tools say goes under that row, between it and the hand. `hand`: 0 left, 1 right.
pub fn camera_cluster_on_hand(hand: usize) -> Vec<Placed> {
    let other = if hand == 0 { Zone::CameraRightHand } else { Zone::CameraLeftHand };
    let mut out: Vec<Placed> = Zone::CAMERA
        .iter()
        .filter(|z| z.in_camera_cluster() && !matches!(z, Zone::CameraLeftHand | Zone::CameraRightHand | Zone::CameraReposition))
        .map(|z| in_units(*z))
        .collect();
    out.push(Placed { rect: cluster(-76.0, -66.0, -4.0, 0.0), ..in_units(Zone::CameraReposition) });
    out.push(Placed { rect: cluster(4.0, -66.0, 76.0, 0.0), ..in_units(other) });
    out.push(Placed { rect: cluster(-200.0, 8.0, 200.0, 60.0), ..in_units(Zone::CameraCaption) });
    out
}

/// The large count where the cluster is not over the camera (it floats above a hand): over the camera's top edge, as before batch 1206.
pub fn camera_count_alone() -> Placed {
    Placed { rect: Rect::from_min_max(pos2(-CAMERA_COUNT[0] / 2.0, -CAMERA_HALF[1] - 16.0 - CAMERA_COUNT[1]), pos2(CAMERA_COUNT[0] / 2.0, -CAMERA_HALF[1] - 16.0)), ..in_units(Zone::CameraCount) }
}
/// The timer's seconds over the camera: wide and tall (about 17 by 12 cm at the panel's usual size).
const CAMERA_COUNT: [f32; 2] = [240.0, 160.0];
/// The column's outer edge.
pub const CAMERA_COLUMN_OUT: f32 = -CAMERA_HALF[0] - CAMERA_GAP - CAMERA_TILE[0];
/// VRChat's row of buttons under its picture, in the panel's units, measured on Enzo's headset pictures of 2026-11-20 (Request 18; within about 10
/// units): how far it reaches left of the middle, how far its arrow reaches right of it, and its lower edge. That edge measured again on the
/// sandbox's pictures of 2026-12-06 with the tools on the panel (o11, H1100): the labels of Anchor and Behavior reach about 185, where the
/// Reposition pill and the caption covered them.
pub const VRCHAT_CAMERA_ROW: [f32; 3] = [180.0, 225.0, 188.0];
/// The line under VRChat's row of buttons (from, to): clear of the row's labels.
const CAMERA_UNDER: [f32; 2] = [196.0, 256.0];
/// The share row's line (from, to): right under VRChat's row of buttons, where the caption is the rest of the time
/// (Enzo: "right under the camera UI"). While the row is up the caption goes under it ([`caption_under_share`]).
pub const CAMERA_SHARE: [f32; 2] = [CAMERA_UNDER[0], CAMERA_UNDER[0] + 104.0 + 8.0 + 58.0];

/// While the share row is up, the camera's caption (what the tiles say: a pointed tile, a QR code's state, a recording's
/// clock…) lies under the row instead of where the row is: in a headset's places (in units), moved down by the row's height.
/// `row`: how tall the row is drawn now (its buttons, or a share's outcome).
pub fn caption_under_share(places: &mut [Placed], row: f32) {
    for placed in places.iter_mut().filter(|p| p.zone == Zone::CameraCaption) {
        placed.rect = placed.rect.translate(egui::vec2(0.0, caption_under_share_by(row)));
    }
}

/// The top of the headset's cluster over the camera, in the panel's units (y down): its highest parts (the timer, and the count in its
/// place) end here.
pub const CAMERA_CLUSTER_TOP: f32 = CAMERA_CLUSTER_FOOT - 298.0;

/// While the tools are lined up by hand, and while what its Done did is said (batch 1207i): the caption stands over the cluster, centred,
/// a gap above its top. A person lines up exactly when the tools sit off VRChat's camera, and the words under them then lay across VRChat's
/// own picture (sandbox film 1207i, a fit 28 cm off). Over the cluster they are clear of our tools, of the corners the laser works in, and of
/// VRChat's camera, which is under the tools when they sit right.
pub fn caption_over_cluster(places: &mut [Placed]) {
    for placed in places.iter_mut().filter(|p| p.zone == Zone::CameraCaption) {
        let (w, h) = (placed.rect.width(), placed.rect.height());
        placed.rect = Rect::from_min_size(pos2(-w / 2.0, CAMERA_CLUSTER_TOP - CAMERA_CLUSTER_GAP - h), vec2(w, h));
    }
}

/// How far down the caption goes while the share row is up, `row` tall: right under it, with the gap it has otherwise.
pub fn caption_under_share_by(row: f32) -> f32 {
    row.min(CAMERA_SHARE[1] - CAMERA_SHARE[0]) + 8.0
}
/// How tall the friends' chooser over the camera is.
pub const CAMERA_CHOOSER_TALL: f32 = 516.0;
/// How far the scanning corners stand off the picture.
pub const CAMERA_SCAN_OUT: f32 = 8.0;
/// The page's bar over the camera's top edge (from, to), and how tall the page over it is: a phone's page, about 30 cm wide.
pub const CAMERA_WEB_BAR: [f32; 2] = [-CAMERA_HALF[1] - 16.0 - 40.0, -CAMERA_HALF[1] - 16.0];
const CAMERA_WEB_TALL: f32 = 470.0;

/// On the desktop, VRChat's camera panel's own row of buttons (Take Photo to Anchor or Focus), against the outside of its rim, in its heights (350 at 720 tall): from
/// the rim's foot down, from its left edge in, from its right edge in. Its arrow to the next buttons hangs past the right edge. Measured on `p1-stream-camera` and
/// `07-after-walk` (1280 x 720): the row is 383 to 895 across, 535 to 620 down, under a rim 332 to 948, 185 to 535.
pub const DESK_CAMERA_BUTTONS: [f32; 3] = [86.0, 51.0, 53.0];
/// How far VRChat's arrow to its next camera buttons hangs past the panel's right edge, at 720 tall.
pub const DESK_CAMERA_ARROW: f32 = 25.0;
/// VRChat's own bar in the window's top left corner (menu, wheel, pointer, chat): how far right and down it reaches, at 720 tall. Beside an upright camera our column
/// begins as high as it, and its outer buttons lay on it (measured on `testdata_camera/desktop_portrait`: 267 x 83 at 956 tall).
#[cfg(target_os = "macos")]
const DESK_VRCHAT_BAR: [f32; 2] = [202.0, 64.0];
/// How large Orbiters' tiles are beside it, in pixels a unit at 720 tall: a tile of 92 x 60 is 124 x 81, as tall as VRChat's own buttons (80), the column of four
/// about the panel's height, as Enzo drew it (2026-11-15).
pub const DESK_CAMERA_UNIT: f32 = 1.35;

/// Where the camera's parts go on the desktop, around VRChat's camera panel whose rim's outside is `panel` (window pixels, [`super::detect::camera_panel`]): the
/// column at its left with the gap of the headset's, its top level with the panel's; their words under VRChat's row of buttons from the column's outer edge, with
/// the demo avatar's button after them; the corners just off the rim while a code is looked for. No page over it: on the desktop a code's page opens in the browser
/// (`Panels::follow`). Nothing lies on the panel's picture or on its buttons. Each part shows whole or not at all.
pub fn camera_on_screen(panel: Rect, client: Vec2) -> Vec<Placed> {
    let window = Rect::from_min_size(pos2(0.0, 0.0), client).shrink(EDGE);
    // Turned upright (a Mac alone looks for it so, `detect::camera_look`): VRChat's buttons are in a column at its right, and nothing is under it.
    let upright = cfg!(target_os = "macos") && panel.height() > panel.width();
    let k = if upright { panel.width() } else { panel.height() } / CAMERA_PANEL_TALL;
    let pitch = CAMERA_TILE[0] + 6.0;
    let tools = CAMERA_GAP + CAMERA_TILE[0] + pitch;
    let picker = Vec2::from(super::panels::framing_picker::DESK_PICKER_SIZE);
    let extra = CAMERA_GAP + picker.x;
    let arrow = panel.right() + if upright { DESK_CAMERA_BUTTONS[0] } else { DESK_CAMERA_ARROW } * k;
    let left = panel.left() - window.left();
    let right = window.right() - arrow;
    let mut unit = (DESK_CAMERA_UNIT * k).min(left / (CAMERA_TILE[0] + CAMERA_GAP));
    let mut top = panel.top();
    let mut picker_at = pos2(arrow + CAMERA_GAP * unit, top);
    let mut on_right = false;
    let timer_height = CAMERA_TIMER[0] + CAMERA_TIMER[1];
    let under = panel.bottom() + (DESK_CAMERA_BUTTONS[0] + 8.0) * k;
    if cfg!(target_os = "macos") {
        let opposite = (left / tools).min(right / extra);
        let together = left.max(right) / (tools + extra);
        let foot = camera_tile(4).bottom() + CAMERA_HALF[1];
        let height = window.bottom().min(under) - window.top();
        let same_side = together > opposite;
        on_right = same_side && right > left;
        // The column's foot (the Links tile) may go down past the words' line beside them, as on Windows, wherever the words start past
        // the column (batch 1215): its top then stays level with the panel's. Only where the window pushes the words back under the column
        // (a narrow window, or the column right of the panel) does the column end above them, as it did for every case before
        // (mac/b1221-column: that clamp lifted the column 4 px over the panel's top at 1280 x 720 and 6 at 1920 x 1080; on a Retina window the
        // column is sized by the framing picker's room and was level already).
        let sized = |column: f32| (DESK_CAMERA_UNIT * k).min(opposite.max(together)).min(height / picker.y).min(column / (timer_height + foot));
        let placed = |unit: f32, column: f32| top.max(window.top() + timer_height * unit).min(window.top() + column - foot * unit);
        let whole = window.bottom() - window.top();
        let (open_unit, open_top) = (sized(whole), placed(sized(whole), whole));
        let beside = {
            let column_left = if on_right { arrow + CAMERA_GAP * open_unit } else { panel.left() - (CAMERA_GAP + CAMERA_TILE[0]) * open_unit };
            let line = (Zone::CameraCaption.units().width() + 8.0 + 224.0) * open_unit;
            let past_links = column_left + (CAMERA_TILE[0] + 8.0) * open_unit;
            let start = past_links.min(window.right() - line).max(window.left());
            let words = Rect::from_min_size(pos2(start, under), vec2(line, Zone::CameraCaption.units().height() * open_unit));
            let pitch = if on_right { pitch } else { -pitch } * open_unit;
            (0..5).all(|row| {
                let tile = Rect::from_min_size(pos2(column_left, open_top + (camera_tile(row).top() + CAMERA_HALF[1]) * open_unit), vec2(CAMERA_TILE[0], CAMERA_TILE[1]) * open_unit);
                !tile.intersects(words) && !tile.translate(vec2(pitch, 0.0)).intersects(words)
            })
        };
        (unit, top) = if upright {
            // Upright, the words are under the column, between the window's edge and the panel: the column leaves them their height, and both fit beside it.
            let words = Zone::CameraCaption.units().size();
            let most = DESK_CAMERA_UNIT * k;
            // Under VRChat's own bar in the corner too, whatever the panel's top.
            #[cfg(target_os = "macos")]
            let bar = DESK_VRCHAT_BAR[1] * client.y / 720.0;
            #[cfg(not(target_os = "macos"))]
            let bar = window.top();
            let column = window.bottom() - bar - (words.y + 34.0 + 3.0 * 8.0) * most;
            let unit = sized(column).min((if on_right { right } else { left } - 4.0) / words.x);
            (unit, top.max(bar + timer_height * unit))
        } else if beside {
            (open_unit, open_top)
        } else {
            (sized(height), placed(sized(height), height))
        };
        picker_at.x = if same_side && !on_right {
            panel.left() - (tools + extra) * unit
        } else {
            arrow + (CAMERA_GAP + if same_side { tools } else { 0.0 }) * unit
        };
        picker_at.y = panel.top().max(window.top()).min(window.top() + height - picker.y * unit);
    }
    if unit <= 0.0 {
        return Vec::new();
    }
    let center = panel.center();
    let column_left = if on_right { arrow + CAMERA_GAP * unit } else { panel.left() - (CAMERA_GAP + CAMERA_TILE[0]) * unit };
    let outward = vec2(if on_right { pitch } else { -pitch } * unit, 0.0);
    let tile = |row: usize| {
        let top = top + (camera_tile(row).top() + CAMERA_HALF[1]) * unit;
        Rect::from_min_size(pos2(column_left, top), vec2(CAMERA_TILE[0], CAMERA_TILE[1]) * unit)
    };
    let caption_size = Zone::CameraCaption.units().size() * unit;
    let line = caption_size.x + (8.0 + 224.0) * unit;
    // The words start past the Links tile under the QR code's (batch 1215), whose foot reaches theirs: beside it, never under it.
    let past_links = column_left + (CAMERA_TILE[0] + 8.0) * unit;
    let start = if cfg!(target_os = "macos") { past_links.min(window.right() - line).max(window.left()) } else { past_links };
    let caption = Rect::from_min_size(pos2(start, under), caption_size);
    let act = Rect::from_min_size(pos2(caption.right() + 8.0 * unit, under), vec2(224.0, 34.0) * unit);
    let (caption, act) = if upright {
        let start = if on_right { column_left } else { (panel.left() - 4.0 - caption_size.x).max(window.left()).min(column_left - pitch * unit) };
        let caption = Rect::from_min_size(pos2(start, tile(4).bottom() + 8.0 * unit), caption_size);
        (caption, Rect::from_min_size(pos2(start, caption.bottom() + 8.0 * unit), act.size()))
    } else {
        (caption, act)
    };
    let scan = panel.expand(CAMERA_SCAN_OUT * k);
    let timer = Rect::from_min_size(pos2(column_left, top - timer_height * unit), vec2(CAMERA_TILE[0], CAMERA_TIMER[1]) * unit);
    let framing = timer.translate(outward);
    let share = Rect::from_min_size(picker_at, Zone::CameraShareDesk.units().size() * unit);
    let framing_picker = Rect::from_min_size(picker_at, picker * unit);
    let link_list = Rect::from_min_size(picker_at, Vec2::from(super::panels::links_picker::DESK_SIZE) * unit);
    [
        (Zone::CameraPeople, tile(0)),
        (Zone::CameraWorld, tile(1)),
        (Zone::CameraRecord, tile(2)),
        (Zone::CameraVideo, tile(2).translate(outward)),
        (Zone::CameraQr, tile(3)),
        // Translate beside the QR code, outward, as in a headset (batch 1206).
        (Zone::CameraTranslate, tile(3).translate(outward)),
        // The Links tile under the QR code's (batch 1215, Enzo's drawing): the cell under it was empty, nothing under Translate.
        (Zone::CameraLinks, tile(4)),
        (Zone::CameraFirstPerson, tile(4).translate(outward)),
        #[cfg(target_os = "macos")]
        (Zone::CameraClose, close_by_the_timer(timer, framing, panel, unit)),
        // Without the capture kit (batch 1209): the slots outward of the two 3D pictures, the column's left, empty otherwise.
        (Zone::CameraKitDemo, tile(0).translate(outward)),
        (Zone::CameraKitAdd, tile(1).translate(outward)),
        (Zone::CameraCaption, caption),
        (Zone::CameraAct, act),
        (Zone::CameraScan, scan),
        (Zone::CameraGuide, panel.shrink(panel.width().max(panel.height()) * super::detect::CAMERA_RIM)),
        (Zone::CameraTimer, timer),
        (Zone::CameraFraming, framing),
        (Zone::CameraFramingPicker, framing_picker),
        (Zone::CameraShareDesk, share),
        (Zone::CameraLinkList, link_list),
    ]
    .into_iter()
    .map(|(zone, rect)| Placed { zone, rect: Rect::from_min_max(rect.min.round(), rect.max.round()), center, unit })
    .filter(|p| window.contains_rect(p.rect))
    .collect()
}

/// A Mac's Close, in the timer's row: at its end by the panel, over the panel's top edge. Where the row is lower than that edge (the camera
/// turned upright, whose column begins under VRChat's bar), at its other end, past the framing.
#[cfg(target_os = "macos")]
fn close_by_the_timer(timer: Rect, framing: Rect, panel: Rect, unit: f32) -> Rect {
    let size = Zone::CameraClose.units().size() * unit;
    let gap = 6.0 * unit;
    let (left, right) = (timer.left().min(framing.left()) - gap - size.x, timer.right().max(framing.right()) + gap);
    let (inner, outer) = if framing.left() < timer.left() { (right, left) } else { (left, right) };
    let at = |x: f32| Rect::from_min_size(pos2(x, timer.top()), size);
    if at(inner).intersect(panel).is_positive() { at(outer) } else { at(inner) }
}

/// The panel's height at 720 tall ([`super::detect::CAMERA_PANEL`]).
pub(crate) const CAMERA_PANEL_TALL: f32 = 350.0;

/// One of the camera's tiles, from the top: the 3D pictures and Record together, the QR code a little apart, the desktop's Links under it.
fn camera_tile(row: usize) -> Rect {
    const GAP: f32 = 6.0;
    let apart = if row >= 3 { 14.0 - GAP } else { 0.0 };
    let top = -CAMERA_HALF[1] + row as f32 * (CAMERA_TILE[1] + GAP) + apart;
    Rect::from_min_size(pos2(CAMERA_COLUMN_OUT, top), vec2(CAMERA_TILE[0], CAMERA_TILE[1]))
}

/// A tile of the wing, in its column and row.
fn wing_tile(column: f32, row: f32) -> Rect {
    const WIDTH: f32 = 78.0;
    // 80 until batch 1201 D: the row over Now playing (`Zone::WingSocial`) takes what they gave.
    const HEIGHT: f32 = 56.0;
    const GAP: f32 = 6.0;
    let min = pos2(362.0 + column * (WIDTH + GAP), -114.0 + row * (HEIGHT + GAP));
    Rect::from_min_size(min, vec2(WIDTH, HEIGHT))
}

/// What a panel keeps clear of the window's edge, in pixels.
const EDGE: f32 = 4.0;

/// On a screen, how far each of the wing's tiles reaches into the gaps round it, in units: half a gap, so that the tiles lie on one continuous backing and
/// nothing of VRChat's shows between them (round 14's judges saw a dark VRChat element there). In a headset the tiles stay apart with nothing behind them (Enzo,
/// requests 4 and 39).
pub const WING_BLEED: f32 = 3.0;

impl Zone {
    /// One of the wing's tiles, which lie on one backing on a screen.
    pub fn on_the_wing_backing(self) -> bool {
        matches!(self, Zone::WingWorlds | Zone::WingYouTube | Zone::WingInstances | Zone::WingPictures | Zone::WingTalk | Zone::WingAll | Zone::WingSocial | Zone::WingPlaying)
    }
}

/// A panel placed in the window: where in pixels, the menu's centre and how many pixels a unit is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub zone: Zone,
    pub rect: Rect,
    pub center: Pos2,
    pub unit: f32,
}

impl Placed {
    /// On the other side of the middle of what it is around.
    pub fn mirrored(self) -> Self {
        Self { rect: Rect::from_min_max(pos2(-self.rect.max.x, self.rect.min.y), pos2(-self.rect.min.x, self.rect.max.y)), ..self }
    }

    /// Its size in units.
    pub fn logical(&self) -> Vec2 {
        self.rect.size() / self.unit
    }

    /// Whether the pixel at `p` (window pixels) is on the panel: inside its shape, and not what only shows words.
    pub fn contains(&self, p: Pos2) -> bool {
        if self.zone.passes_clicks() {
            return false;
        }
        match self.zone.ring() {
            Some(ring) => ring.contains((p - self.center) / self.unit),
            None => self.rect.contains(p),
        }
    }
}

/// The menu's centre and how many pixels a unit is.
pub fn frame(around: Around, client: Vec2) -> (Pos2, f32) {
    match around {
        Around::Wheel => {
            let (center, radius) = wheel(client);
            (center, radius / 100.0)
        }
        Around::QuickMenu | Around::Camera => quick_menu(client),
    }
}

/// One zone in a window: `None` when nothing of it fits whole. Every part shows whole or not at all: a cell cut by the window's edge would no longer be a cell.
pub fn place(zone: Zone, client: Vec2) -> Option<Placed> {
    place_in(zone, client, frame(zone.menu(), client))
}

/// The same around a menu whose centre and unit are `(center, unit)`.
pub fn place_in(zone: Zone, client: Vec2, menu: (Pos2, f32)) -> Option<Placed> {
    place_moved(zone, client, menu, Vec2::ZERO)
}

/// The same with its first place moved by `by` units.
fn place_moved(zone: Zone, client: Vec2, (center, unit): (Pos2, f32), by: Vec2) -> Option<Placed> {
    let window = Rect::from_min_size(pos2(0.0, 0.0), client).shrink(EDGE);
    let bleed = if zone.on_the_wing_backing() { WING_BLEED } else { 0.0 };
    let at = |units: Rect| {
        let units = units.expand(bleed);
        Rect::from_min_max(center + units.min.to_vec2() * unit, center + units.max.to_vec2() * unit)
    };
    let first = at(zone.units().translate(by));
    let rect = if window.contains_rect(first) {
        first
    } else {
        let second = at(zone.fallback()?);
        if !window.contains_rect(second) {
            return None;
        }
        second
    };
    // Whole pixels: a layered window has no other, and text stays crisp.
    let rect = Rect::from_min_max(rect.min.round(), rect.max.round());
    Some(Placed { zone, rect, center, unit })
}

/// A sheet's page and head at the page's size chosen in Settings (batch 1202 round 3), around VRChat's window: scaled about the page's foot's
/// middle (`anchor`) and kept whole pixels; as placed where scaled they would not fit the window (or with no page to scale about).
pub fn page_scaled(placed: Option<Placed>, page: f32, anchor: Option<Pos2>, client: Vec2) -> Option<Placed> {
    let (mut placed, anchor) = (placed?, anchor);
    let Some(anchor) = anchor.filter(|_| (page - 1.0).abs() > 0.001) else { return Some(placed) };
    let at = |p: Pos2| anchor + (p - anchor) * page;
    let rect = Rect::from_min_max(at(placed.rect.min).round(), at(placed.rect.max).round());
    if Rect::from_min_size(pos2(0.0, 0.0), client).shrink(EDGE).contains_rect(rect) {
        placed.rect = rect;
    }
    Some(placed)
}

/// VRChat's Quick Menu surfaces in Quick Menu units (centre `(0, 0)`, y down):
/// main panel, header/status bar above it, left wing, right wing, bottom icon bar.
pub const VRCHAT_QM_MAIN: Rect = Rect { min: pos2(-188.0, -204.0), max: pos2(188.0, 204.0) };
pub const VRCHAT_QM_HEADER: Rect = Rect { min: pos2(-188.0, -240.0), max: pos2(188.0, -204.0) };
pub const VRCHAT_QM_LEFT_WING: Rect = Rect { min: pos2(-351.0, -150.0), max: pos2(-188.0, 186.0) };
pub const VRCHAT_QM_RIGHT_WING: Rect = Rect { min: pos2(188.0, -150.0), max: pos2(351.0, 186.0) };
pub const VRCHAT_QM_BOTTOM: Rect = Rect { min: pos2(-242.0, 204.0), max: pos2(242.0, 262.0) };

/// Some people's Quick Menu is taller (measured on one person's picture, 2026-12-29: VRChat's new Launch Pad): the foot of its main panel and its row of icons where they always
/// are, its top, the line over it and both its wings this much higher ([`super::find_menu::taller`]).
pub const VRCHAT_QM_TALLER: f32 = 50.0;
/// What makes N4N0's page, about its foot, as tall as such a menu with the line over it: it hides VRChat's header as it does the usual one's.
const TALLER_PAGE: f32 = 490.0 / 440.0;
/// How far the wing steps aside for that page, so that the page is not over its first tiles.
const TALLER_ASIDE: f32 = 40.0;

/// How far aside the wing of a taller Quick Menu goes in this window: none where there is room for the wing and not for that, and then the page stays its usual size.
fn taller_aside(client: Vec2, (center, unit): (Pos2, f32)) -> f32 {
    let fits = |aside: f32| center.x + (524.0 + WING_BLEED + aside) * unit <= client.x - EDGE;
    if fits(0.0) && !fits(TALLER_ASIDE) { 0.0 } else { TALLER_ASIDE }
}

/// Vertical gap between the top of VRChat's Quick Menu group (`VRCHAT_QM_HEADER.top()`) and the "Show Orbiters" pill.
pub const SHOW_PILL_GAP: f32 = 12.0;

/// The "Show Orbiters" pill in Quick Menu units: just above the top-right of the whole VRChat Quick Menu group
/// (main panel, header, and right wing), with [`SHOW_PILL_GAP`] clearance so it never covers any VRChat UI.
pub fn show_pill_units(width: f32, height: f32) -> Rect {
    let bottom = VRCHAT_QM_HEADER.top() - SHOW_PILL_GAP;
    let right = 352.0;
    Rect::from_min_max(pos2(right - width, bottom - height), pos2(right, bottom))
}

/// The "Show Orbiters" pill placed in a desktop window of `client` pixels: uses [`show_pill_units`] and clamps
/// horizontally inside the window on unusually narrow windows while staying above VRChat's Quick Menu group.
pub fn show_pill_on_screen(client: Vec2, width: f32, height: f32) -> Option<Placed> {
    show_pill_at(client, quick_menu(client), false, width, height)
}

/// The same over a Quick Menu whose centre and unit in the window are these, `taller` or not ([`VRCHAT_QM_TALLER`]).
pub fn show_pill_at(client: Vec2, (center, unit): (Pos2, f32), taller: bool, width: f32, height: f32) -> Option<Placed> {
    let window = Rect::from_min_size(pos2(0.0, 0.0), client).shrink(EDGE);
    let mut units = show_pill_units(width, height).translate(vec2(0.0, if taller { -VRCHAT_QM_TALLER } else { 0.0 }));
    let max_x = (window.right() - center.x) / unit;
    let min_x = (window.left() - center.x) / unit;
    if units.right() > max_x {
        units = units.translate(vec2(max_x - units.right(), 0.0));
    }
    if units.left() < min_x {
        units = units.translate(vec2(min_x - units.left(), 0.0));
    }
    let rect = Rect::from_min_max(center + units.min.to_vec2() * unit, center + units.max.to_vec2() * unit);
    let mut rect = Rect::from_min_max(rect.min.round(), rect.max.round());
    // Hidden, this pill is the only way back: in a window too short for it above VRChat's menu it still shows, at the window's top.
    if rect.top() < window.top() {
        rect = rect.translate(vec2(0.0, (window.top() - rect.top()).ceil()));
    }
    window.contains_rect(rect).then_some(Placed { zone: Zone::SheetPeek, rect, center, unit })
}

/// The page and its head where they go around VRChat's window, at the page's size chosen.
pub fn sheet_places(client: Vec2, page: f32) -> (Option<Placed>, Option<Placed>) {
    sheet_places_at(client, quick_menu(client), false, page)
}

/// The same in front of a Quick Menu whose centre and unit in the window are these, `taller` or not ([`VRCHAT_QM_TALLER`]); in front of its usual place where they do
/// not fit there.
pub fn sheet_places_at(client: Vec2, menu: (Pos2, f32), taller: bool, page: f32) -> (Option<Placed>, Option<Placed>) {
    let both = |menu| place_in(Zone::Takeover, client, menu).zip(place_in(Zone::SheetBack, client, menu)).map(|(take, back)| (Some(take), Some(back)));
    let (take, back) = both(menu).unwrap_or_else(|| (place(Zone::Takeover, client), place(Zone::SheetBack, client)));
    let anchor = take.map(|p| p.rect.center_bottom());
    let page = if taller && taller_aside(client, menu) > 0.0 { page * TALLER_PAGE } else { page };
    (page_scaled(take, page, anchor, client), page_scaled(back, page, anchor, client))
}

/// A zone in its menu's own units, no window to fit in: in the headset, where a plane says what a unit is ([`super::vr`]).
pub fn in_units(zone: Zone) -> Placed {
    Placed { zone, rect: zone.units(), center: pos2(0.0, 0.0), unit: 1.0 }
}

/// In a window as wide as 16:9 there is no room under the strip for its words: beside VRChat's tab row, right over the strip's end.
const STRIP_CAPTION_BESIDE: Rect = Rect { min: pos2(250.0, 210.0), max: pos2(524.0, 262.0) };

/// The strip's words, under it, or where else they fit.
fn strip_caption(client: Vec2, (center, unit): (Pos2, f32)) -> Option<Placed> {
    let window = Rect::from_min_size(pos2(0.0, 0.0), client).shrink(EDGE);
    let at = |units: Rect| Rect::from_min_max(center + units.min.to_vec2() * unit, center + units.max.to_vec2() * unit);
    [Zone::QmCaption.fallback()?, STRIP_CAPTION_BESIDE].into_iter().map(at).find(|r| window.contains_rect(*r)).map(|rect| Placed { zone: Zone::QmCaption, rect: Rect::from_min_max(rect.min.round(), rect.max.round()), center, unit })
}

/// Every zone that fits around a menu, the Quick Menu's as chosen: the strip when `strip`, and in any case where the wing does not fit.
pub fn layout_as(around: Around, client: Vec2, strip: bool) -> Vec<Placed> {
    laid(around, client, strip, frame(around, client), Vec2::ZERO)
}

/// The same around a menu of VRChat's whose centre and unit are not where [`frame`] has them, where it was found (`find_menu`). A part that has no room round the Quick
/// Menu there, a few pixels from its usual place, puts them all round the usual one: nobody loses a tile for it. Beside a `taller` one ([`VRCHAT_QM_TALLER`]) the wing is
/// as much higher as VRChat's own.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn layout_at(around: Around, client: Vec2, strip: bool, menu: (Pos2, f32), taller: bool) -> Vec<Placed> {
    let taller = taller && around == Around::QuickMenu;
    let by = if taller { vec2(taller_aside(client, menu), -VRCHAT_QM_TALLER) } else { Vec2::ZERO };
    let there = laid(around, client, strip, menu, by);
    if around != Around::QuickMenu || menu == frame(around, client) && !taller {
        return there;
    }
    let usual = layout_as(around, client, strip);
    if usual.iter().all(|p| there.iter().any(|q| q.zone == p.zone)) { there } else { usual }
}

/// Every zone that fits around a wheel of VRChat's whose centre and radius are not where [`wheel`] has them: on a Mac's picture, where it was found
/// (`desktop_mac::wheel`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn layout_wheel_at(client: Vec2, center: Pos2, radius: f32) -> Vec<Placed> {
    laid(Around::Wheel, client, false, (center, radius / 100.0), Vec2::ZERO)
}

/// Every zone that fits around a menu.
pub fn layout(around: Around, client: Vec2) -> Vec<Placed> {
    layout_as(around, client, false)
}

/// `wing`: how far what stands beside the Quick Menu is from its usual place, in units.
fn laid(around: Around, client: Vec2, strip: bool, menu: (Pos2, f32), wing: Vec2) -> Vec<Placed> {
    if strip && around == Around::QuickMenu {
        if let Some(row) = place_in(Zone::QmStrip, client, menu) {
            return std::iter::once(row).chain(strip_caption(client, menu)).collect();
        }
    }
    let mut out: Vec<Placed> = Zone::around(around).iter().filter_map(|z| place_moved(*z, client, menu, if around == Around::QuickMenu && z.units().left() >= 362.0 { wing } else { Vec2::ZERO })).collect();
    // No room for the wing, all of it or none: a strip that covers none of VRChat's panels.
    if around == Around::QuickMenu && !Zone::WING.iter().all(|z| out.iter().any(|p| p.zone == *z)) {
        out.retain(|p| !Zone::WING.contains(&p.zone) && p.zone != Zone::QmUpdate);
        out.extend(place_in(Zone::QmStrip, client, menu));
    }
    out
}

#[cfg(test)]
mod tests {
    /// Beside VRChat's taller Quick Menu (batch 1314): the wing as much higher as VRChat's own wings, the page and its head over all of the menu with the line on it, Show over
    /// that, each clear of the other; nobody loses a tile for it, at 1080p, in a small window or in a narrow one. The usual menu's are as they were.
    #[test]
    fn ours_follow_the_top_of_a_taller_quick_menu() {
        let up = |r: Rect| r.translate(vec2(0.0, -VRCHAT_QM_TALLER));
        let menu = [up(VRCHAT_QM_HEADER), up(VRCHAT_QM_MAIN).union(VRCHAT_QM_MAIN), up(VRCHAT_QM_LEFT_WING), up(VRCHAT_QM_RIGHT_WING), VRCHAT_QM_BOTTOM];
        for (w, h) in SIZES.into_iter().chain([(2560.0, 1440.0), (1366.0, 768.0), (1440.0, 900.0), (1024.0, 768.0), (1500.0, 1000.0)]) {
            for row in [0.0, -11.0 / 720.0 * h] {
                let (client, name) = (vec2(w, h), format!("{w}x{h} {row}"));
                let (center, unit) = quick_menu(client);
                let at = (center + vec2(0.0, row), unit);
                let screen = |u: Rect| Rect::from_min_max(at.0 + u.min.to_vec2() * unit, at.0 + u.max.to_vec2() * unit);
                let window = Rect::from_min_size(pos2(0.0, 0.0), client);
                let (usual, ours) = (layout_at(Around::QuickMenu, client, false, at, false), layout_at(Around::QuickMenu, client, false, at, true));
                assert_eq!(ours.iter().map(|p| p.zone).collect::<Vec<_>>(), usual.iter().map(|p| p.zone).collect::<Vec<_>>(), "{name}");
                for (p, was) in ours.iter().zip(&usual) {
                    assert!(window.contains_rect(p.rect) && (p.rect.size() - was.rect.size()).length() <= 2.0, "{name}: {:?}", p.zone);
                    assert!(menu.iter().all(|m| !screen(*m).shrink(1.0).intersects(p.rect) || p.zone == Zone::QmStrip || p.zone == Zone::QmCaption), "{name}: {:?} over VRChat's menu", p.zone);
                }
                let wing = |of: &[Placed]| of.iter().find(|p| p.zone == Zone::WingName).map(|p| p.rect);
                let (page, back) = sheet_places_at(client, at, true, 1.0);
                let (Some(page), Some(back)) = (page, back) else { panic!("{name}: no page") };
                let (_, plain) = sheet_places_at(client, at, false, 1.0);
                assert!(window.contains_rect(page.rect.union(back.rect)), "{name}");
                if let (Some(ours), Some(was)) = (wing(&ours), wing(&usual)) {
                    assert!((was.top() - ours.top() - VRCHAT_QM_TALLER * unit).abs() <= 1.5, "{name}: level with My Profile");
                    assert!(ours.left() + 1.0 >= back.rect.right(), "{name}: the page is not over the wing");
                }
                if back.rect.width() > plain.unwrap().rect.width() + 1.0 {
                    assert!(menu[..4].iter().all(|m| back.rect.expand(1.5).contains_rect(screen(*m))), "{name}: VRChat's header shows over the page");
                }
                // (Its usual size only where the wing is there and has no room to step aside for the larger one: in a window of 3 to 2.)
                let larger = back.rect.width() > plain.unwrap().rect.width() + 1.0;
                assert_eq!(larger, wing(&ours).is_none() || w / h > 1.55, "{name}: the larger page, but where it would lie on the wing");
                let show = show_pill_at(client, at, true, 180.0, 30.0).unwrap_or_else(|| panic!("{name}: no Show"));
                assert!(window.contains_rect(show.rect) && (show.rect.top() <= EDGE + 1.0 || menu.iter().all(|m| !screen(*m).intersects(show.rect))), "{name}: Show is over VRChat's menu");
            }
        }
    }

    /// Around VRChat's window the page shrinks about its foot's middle, its head with it, at every size offered; never larger than the window lets.
    #[test]
    fn the_page_and_its_head_shrink_together_about_its_foot() {
        use orbiters_core::settings::OrbitSettings;
        for client in [vec2(1280.0, 720.0), vec2(1920.0, 1080.0), vec2(2560.0, 1440.0)] {
            let (Some(plain), Some(plain_back)) = sheet_places(client, 1.0) else { panic!("{client:?}") };
            for page in OrbitSettings::PAGE_SIZES_DESKTOP {
                let (Some(take), Some(back)) = sheet_places(client, page) else { panic!("{client:?} {page}") };
                assert!((take.rect.width() - plain.rect.width() * page).abs() <= 1.0, "{page}");
                assert!((take.rect.bottom() - plain.rect.bottom()).abs() <= 1.0 && (take.rect.center().x - plain.rect.center().x).abs() <= 1.0);
                assert!(((back.rect.top() - take.rect.top()) - (plain_back.rect.top() - plain.rect.top()) * page).abs() <= 1.5 && (back.rect.width() - plain_back.rect.width() * page).abs() <= 1.5);
                assert!(plain.rect.contains_rect(take.rect), "never over more than at its size of before");
            }
            // A size the window cannot hold: as placed.
            assert_eq!(sheet_places(client, 3.0).0.unwrap().rect, plain.rect);
        }
    }

    use super::*;

    /// Window sizes the real game was measured in.
    const SIZES: [(f32, f32); 10] = [
        (1280.0, 720.0),
        (1920.0, 1080.0),
        (960.0, 540.0),
        (1000.0, 900.0),
        (1000.0, 1000.0),
        (800.0, 800.0),
        (900.0, 720.0),
        (1100.0, 800.0),
        (1400.0, 1050.0),
        (1700.0, 600.0),
    ];

    const CELLS: [Zone; 6] = [Zone::WheelWorlds, Zone::WheelYouTube, Zone::WheelPlaying, Zone::WheelAll, Zone::WheelInstances, Zone::WheelPictures];

    #[test]
    fn the_menus_are_where_the_game_drew_them() {
        // (window, wheel's centre, its radius), read off the real frames.
        for ((w, h), (cx, cy), r) in [((1280.0, 720.0), (752.0, 474.0), 100.0), ((1920.0, 1080.0), (1128.0, 711.0), 150.0), ((1000.0, 900.0), (640.0, 592.0), 125.0), ((1700.0, 600.0), (943.0, 395.0), 83.0)] {
            let (c, radius) = wheel(vec2(w, h));
            assert!((c.x - cx).abs() < 3.0 && (c.y - cy).abs() < 3.0 && (radius - r).abs() < 2.5, "{w}x{h}: {c:?} {radius}");
        }
        // (window, the Quick Menu's main panel's width in pixels).
        for ((w, h), width) in [((1280.0, 720.0), 376.0), ((1000.0, 900.0), 412.0), ((800.0, 800.0), 360.0), ((900.0, 720.0), 338.0), ((1700.0, 600.0), 312.0)] {
            let (_, unit) = quick_menu(vec2(w, h));
            assert!((376.0 * unit - width).abs() < 8.0, "{w}x{h}: {}", 376.0 * unit);
        }
    }

    #[test]
    fn six_equal_cells_on_vrchat_s_own_slices_all_the_way_round() {
        let cells: Vec<Ring> = CELLS.iter().filter_map(|z| z.ring()).collect();
        assert_eq!(cells.iter().map(|c| c.to - c.from).sum::<f32>(), 360.0, "a whole ring");
        assert!(cells.iter().all(|c| c.to - c.from == 60.0), "none larger than another");
        // VRChat's spokes (at 30, 90 and 150, each way) run on through its gaps.
        for spoke in [30.0f32, 90.0, 150.0, 210.0, 270.0, 330.0] {
            for r in [120.0, 150.0, 190.0] {
                assert!(cells.iter().all(|c| !c.contains(polar(r, spoke))), "{spoke} at {r}");
            }
        }
        // Worlds straight up, centred on VRChat's top slice.
        assert_eq!(Zone::WheelWorlds.ring().unwrap().middle(), 0.0);
        for t in 0..1440 {
            let p = polar((RING_INNER + RING_OUTER) / 2.0, t as f32 / 4.0);
            assert!(cells.iter().filter(|c| c.contains(p)).count() <= 1, "two cells at {t}");
        }
    }

    #[test]
    fn nothing_covers_vrchat_s_wheel_but_the_veil() {
        for (w, h) in SIZES {
            let (center, radius) = wheel(vec2(w, h));
            for placed in layout(Around::Wheel, vec2(w, h)) {
                for t in 0..720 {
                    let on_rim = center + polar(radius * 1.03, t as f32 / 2.0);
                    assert!(!placed.contains(on_rim), "{w}x{h}: {:?} covers the wheel's rim at {t}", placed.zone);
                }
            }
        }
    }

    /// Hide ring sits clear of everything the ring is: its cells, its second rings, and its caption.
    #[test]
    fn hide_ring_is_clear_of_the_ring() {
        let hide = Zone::WheelHide.units();
        assert!(!hide.intersects(Zone::WheelCaption.units()));
        let nearest = pos2(hide.left(), hide.bottom());
        assert!(nearest.to_vec2().length() > BLOOM_OUTER + 20.0, "{nearest:?}");
    }

    #[test]
    fn the_second_rings_stay_off_each_other_and_off_the_caption() {
        let caption = Zone::WheelCaption.units();
        for group in [Group::Pictures, Group::Playing] {
            assert!(group.cells().iter().all(|z| z.group() == Some(group)));
            assert_eq!(group.parent().blooms(), Some(group));
            for zone in group.cells() {
                let ring = zone.ring().unwrap();
                assert!(ring.inner >= RING_OUTER, "{zone:?} is outside the first ring");
                // None of it under the caption.
                for t in 0..=10 {
                    for r in [ring.inner, ring.outer] {
                        let p = polar(r, ring.from + (ring.to - ring.from) * t as f32 / 10.0).to_pos2();
                        assert!(!caption.contains(p), "{zone:?} under the caption at {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_cell_has_a_soft_edge_rounded_corners_and_keeps_to_its_shape() {
        let cell = Zone::WheelAll.ring().unwrap();
        let middle = polar((cell.inner + cell.outer) / 2.0, cell.middle());
        assert_eq!(cell.coverage(middle, 1.0), 1.0);
        assert_eq!(cell.coverage(polar(cell.outer + 5.0, cell.middle()), 1.0), 0.0, "past its outer edge");
        assert_eq!(cell.coverage(polar(cell.inner - 5.0, cell.middle()), 1.0), 0.0, "on the wheel's side");
        assert_eq!(cell.coverage(polar(cell.outer - 0.5, cell.from + 0.8), 1.0), 0.0, "its very corner is rounded away");
        let edge = cell.coverage(polar(cell.outer, cell.middle()), 1.0);
        assert!((edge - 0.5).abs() < 0.01, "{edge}");
        // Its bounds hold it, across an axis too.
        let bounds = cell.bounds();
        for t in 0..120 {
            for r in [cell.inner, cell.outer] {
                assert!(bounds.expand(0.01).contains(polar(r, cell.from + t as f32 / 2.0).to_pos2()));
            }
        }
    }

    #[test]
    fn the_wing_docks_where_there_is_room_and_no_part_ever_covers_vrchat_s_panels_at_rest() {
        // The Quick Menu's main panel, its wings, its row of icons and its safety button, its badge.
        let keep_off = [
            Rect::from_min_max(pos2(-188.0, -204.0), pos2(188.0, 204.0)),
            Rect::from_min_max(pos2(-351.0, -150.0), pos2(351.0, 186.0)),
            Rect::from_min_max(pos2(-242.0, 204.0), pos2(242.0, 262.0)),
        ];
        for k in keep_off {
            for zone in Zone::WING {
                assert!(!zone.units().intersects(k), "the wing's {zone:?} on {k:?}");
            }
            assert!(!Zone::QmStrip.units().intersects(k), "the strip on {k:?}");
        }
        let (_, unit) = quick_menu(vec2(1280.0, 720.0));
        let docked = place(Zone::WingName, vec2(1280.0, 720.0)).unwrap();
        assert!((docked.rect.left() - (640.0 + 362.0 * unit)).abs() < 1.0);
        for (w, h) in SIZES {
            let around = layout(Around::QuickMenu, vec2(w, h));
            let (wing, strip) = (around.iter().filter(|p| Zone::WING.contains(&p.zone)).count(), around.iter().filter(|p| p.zone == Zone::QmStrip).count());
            assert!((wing, strip) == (Zone::WING.len(), 0) || (wing, strip) == (0, 1), "{w}x{h}: the whole wing or the strip: {wing} {strip}");
            for placed in &around {
                assert!(placed.rect.left() >= 0.0 && placed.rect.right() <= w && placed.rect.bottom() <= h, "{w}x{h}: {:?}", placed.zone);
            }
        }
        // A narrow window has the strip, and its words under it.
        let narrow = layout(Around::QuickMenu, vec2(1000.0, 900.0));
        assert!(narrow.iter().any(|p| p.zone == Zone::QmStrip) && narrow.iter().any(|p| p.zone == Zone::QmCaption));
        assert!(!layout(Around::QuickMenu, vec2(1920.0, 1080.0)).iter().any(|p| p.zone == Zone::QmStrip));
    }

    /// REQUEST18 3: "Share 3D capture" lies under the wing's foot, where its Stop is, on none of VRChat's panels and none of
    /// the wing's tiles; wherever the wing docks, it fits whole (the window's foot at 16:9 included).
    #[test]
    fn share_3d_capture_fits_under_the_wing_wherever_it_docks() {
        let share = Zone::QmShare.units();
        for k in [Rect::from_min_max(pos2(-188.0, -204.0), pos2(188.0, 204.0)), Rect::from_min_max(pos2(-351.0, -150.0), pos2(351.0, 186.0)), Rect::from_min_max(pos2(-242.0, 204.0), pos2(242.0, 262.0))] {
            assert!(!share.intersects(k), "on {k:?}");
        }
        for zone in Zone::WING {
            assert!(!share.intersects(zone.units()), "on the wing's {zone:?}");
        }
        assert_eq!((share.left(), share.right(), share.top()), (Zone::QmStop.units().left(), Zone::QmStop.units().right(), Zone::QmStop.units().top()));
        assert!(Zone::QmShare.only_while_needed() && Zone::around(Around::QuickMenu).contains(&Zone::QmShare));
        for (w, h) in SIZES {
            let around = layout(Around::QuickMenu, vec2(w, h));
            if around.iter().any(|p| p.zone == Zone::WingPlaying) {
                let placed = around.iter().find(|p| p.zone == Zone::QmShare).unwrap_or_else(|| panic!("{w}x{h}: no room for it"));
                assert!(placed.rect.bottom() <= h && placed.rect.right() <= w, "{w}x{h}");
            }
        }
    }

    #[test]
    fn the_whole_ring_fits_every_window_from_square_up_and_narrower_shows_whole_cells_only() {
        for (w, h) in SIZES {
            let cells = layout(Around::Wheel, vec2(w, h));
            for zone in CELLS {
                assert!(cells.iter().any(|p| p.zone == zone), "{zone:?} at {w}x{h}");
            }
        }
        // The second rings are there in common windows.
        assert_eq!(layout(Around::Wheel, vec2(1280.0, 720.0)).len(), Zone::WHEEL.len());
        // Narrower than square, what would be cut does not show.
        let tall = layout(Around::Wheel, vec2(560.0, 800.0));
        assert!(tall.len() < Zone::WHEEL.len());
        for p in tall {
            assert!((p.logical() - p.zone.units().size()).length() < 2.0, "{:?}", p.zone);
        }
    }

    #[test]
    fn the_sheet_covers_the_panels_leaves_vrchat_s_tabs_and_the_page_keeps_its_shape() {
        let back = Zone::SheetBack.units();
        // Its main panel, wings and FPS line, leaving no sliver of them.
        for rect in [Rect::from_min_max(pos2(-351.0, -240.0), pos2(351.0, 204.0))] {
            assert!(back.contains_rect(rect), "{rect:?}");
        }
        // Its tab row and the badge on it stay VRChat's, as does what lies over the FPS line.
        assert!(!back.intersects(Rect::from_min_max(pos2(-242.0, 206.0), pos2(242.0, 262.0))));
        // It keeps a gutter to the wing beside it.
        assert!(Zone::WING.iter().all(|z| z.units().left() - back.right() >= 10.0));
        let page = Zone::Takeover.units();
        assert!(back.contains_rect(page));
        assert!((page.width() / page.height() - 1024.0 / 576.0).abs() < 0.01);
        assert!(Zone::WING.iter().all(|z| !z.units().intersects(back)), "the wing stays beside it as tabs");
        // No tile of the wing on another.
        for (i, a) in Zone::WING.iter().enumerate() {
            for b in &Zone::WING[i + 1..] {
                assert!(!a.units().intersects(b.units()), "{a:?} {b:?}");
            }
        }
        for (w, h) in SIZES {
            assert!(place(Zone::SheetBack, vec2(w, h)).is_some() && place(Zone::Takeover, vec2(w, h)).is_some(), "{w}x{h}");
        }
    }

    /// Enzo: the strip as a layout of its own. It has to fit the windows most people have, its words too.
    #[test]
    fn the_strip_can_be_chosen_in_a_wide_window_as_well() {
        for (w, h) in [(1280.0, 720.0), (1920.0, 1080.0), (2560.0, 1440.0), (1000.0, 900.0)] {
            let parts = layout_as(Around::QuickMenu, vec2(w, h), true);
            assert!(parts.iter().any(|p| p.zone == Zone::QmStrip), "{w}x{h}");
            assert!(parts.iter().any(|p| p.zone == Zone::QmCaption), "{w}x{h}: its words");
            assert!(!parts.iter().any(|p| Zone::WING.contains(&p.zone)), "{w}x{h}: no wing with it");
            let window = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
            assert!(parts.iter().all(|p| window.contains_rect(p.rect)), "{w}x{h}");
            let (row, words) = (parts.iter().find(|p| p.zone == Zone::QmStrip).unwrap(), parts.iter().find(|p| p.zone == Zone::QmCaption).unwrap());
            assert!(!row.rect.intersects(words.rect), "{w}x{h}");
        }
        assert!(layout_as(Around::QuickMenu, vec2(1920.0, 1080.0), false).iter().any(|p| p.zone == Zone::WingWorlds));
    }

    #[test]
    fn a_click_is_on_a_cell_s_shape_and_never_on_words_or_the_veil() {
        let p = place(Zone::WheelPlaying, vec2(1280.0, 720.0)).unwrap();
        let corners = [p.rect.left_top(), p.rect.right_top(), p.rect.left_bottom(), p.rect.right_bottom()];
        assert!(corners.iter().any(|c| !p.contains(*c)));
        assert!(p.contains(p.center + p.zone.ring().unwrap().anchor() * p.unit));
        for zone in [Zone::WheelCaption, Zone::WheelVeil, Zone::QmCaption] {
            let placed = place(zone, vec2(1280.0, 720.0)).unwrap();
            assert!(!placed.contains(placed.rect.center()), "{zone:?}");
        }
    }

    /// Enzo (F18, IMG3 and IMG4): the camera's tiles are one column beside its picture with a real gap, never over the picture or VRChat's row of buttons under it, on
    /// either side; what they say is under that row; the page a code opened is over the camera's top edge.
    #[test]
    fn the_camera_s_parts_keep_clear_of_the_camera() {
        let picture = Rect::from_min_max(pos2(-CAMERA_HALF[0], -CAMERA_HALF[1]), pos2(CAMERA_HALF[0], CAMERA_HALF[1]));
        // VRChat's buttons under its picture (Take Photo to its arrow), measured on `testdata_camera/camera-panel-752x417.jpg`, with a margin; their
        // labels reach lower (the sandbox's pictures of 2026-12-06, [`VRCHAT_CAMERA_ROW`]).
        let buttons = Rect::from_min_max(pos2(-172.0, 110.0), pos2(158.0, VRCHAT_CAMERA_ROW[2]));
        for right in [false, true] {
            let at = |zone: Zone| if right { in_units(zone).mirrored().rect } else { in_units(zone).rect };
            for zone in Zone::CAMERA {
                let r = at(zone);
                if zone == Zone::CameraPattern {
                    // Round the picture; its markers, all that is drawn, are off the picture, clear of VRChat's buttons.
                    assert!(r.contains_rect(picture), "{r:?}");
                    for m in super::super::camera_reposition::MARKERS {
                        let reach = super::super::camera_reposition::RING_UNITS;
                        let marker = Rect::from_center_size(pos2(m[0], m[1]), vec2(2.0 * reach, 2.0 * reach));
                        assert!(!marker.intersects(picture) && !marker.intersects(buttons), "{marker:?}");
                    }
                    continue;
                }
                if zone == Zone::CameraGuide {
                    assert_eq!(r, picture, "the framing guide lies directly over the camera viewfinder");
                    assert!(zone.passes_clicks());
                    continue;
                }
                if matches!(zone, Zone::CameraScan | Zone::CameraLineUp) {
                    // Round the picture, just off it: corners only are drawn.
                    assert!(r.contains_rect(picture) && r.width() - picture.width() <= 20.0, "{r:?}");
                    continue;
                }
                assert!(!r.intersects(picture), "{zone:?} over the camera's picture ({right})");
                assert!(!r.intersects(buttons), "{zone:?} over VRChat's buttons ({right})");
            }
            // Batch 1206: the headset's cluster over the camera's top edge, clear of the scanning corners, no part over another.
            let cluster: Vec<Zone> = Zone::CAMERA.into_iter().filter(|z| z.in_camera_cluster()).collect();
            for zone in &cluster {
                let r = at(*zone);
                assert!(r.bottom() <= -CAMERA_HALF[1] - CAMERA_SCAN_OUT - 4.0, "{zone:?} is not over the camera's top edge: {r:?}");
                for other in &cluster {
                    assert!(zone == other || zone.never_with(*other) || !r.intersects(at(*other)), "{zone:?} over {other:?}");
                }
            }
            for zone in [Zone::CameraWebBar, Zone::CameraWeb] {
                assert!(at(zone).bottom() <= -CAMERA_HALF[1] - 10.0, "{zone:?} is not over the camera's top edge");
                assert!(at(zone).left() >= -CAMERA_HALF[0] - 1.0 && at(zone).right() <= CAMERA_HALF[0] + 1.0, "{zone:?} is wider than the camera");
            }
            assert!(at(Zone::CameraWebBar).top() > at(Zone::CameraWeb).bottom(), "the bar nearest the camera");
            assert!(!at(Zone::CameraCaption).intersects(at(Zone::CameraAct)));
        }
    }

    /// Enzo's draft (batch 1206): over VRChat's camera, World picture at the left and People picture at the right, large; the timer's arc between
    /// them and the length's under it; then the QR code, Left hand, Reposition (a little higher), Right hand and Translation, left to right; the round
    /// buttons large, middling and small as drawn. Above a hand: the same, with Center and the other hand in the small row.
    #[test]
    fn the_camera_cluster_is_laid_as_enzo_drew_it() {
        let at = |zone: Zone| in_units(zone).rect;
        let x = |zone: Zone| at(zone).center().x;
        assert!(x(Zone::CameraWorld) < x(Zone::CameraTimer) && x(Zone::CameraTimer) < x(Zone::CameraPeople));
        assert!((x(Zone::CameraTimer) - x(Zone::CameraLength)).abs() < 1.0 && at(Zone::CameraTimer).bottom() <= at(Zone::CameraLength).top());
        let row = [Zone::CameraQr, Zone::CameraLeftHand, Zone::CameraReposition, Zone::CameraRightHand, Zone::CameraTranslate];
        for pair in row.windows(2) {
            assert!(at(pair[0]).right() <= at(pair[1]).left(), "{pair:?}");
        }
        assert!(at(Zone::CameraReposition).top() < at(Zone::CameraLeftHand).top(), "Reposition a little higher");
        assert!(at(Zone::CameraWorld).bottom() <= at(Zone::CameraQr).top() + 40.0 && at(Zone::CameraWorld).center().y < at(Zone::CameraQr).center().y, "the 3D pictures over the second row");
        // Symmetric about the camera's middle, as the draft.
        for (a, b) in [(Zone::CameraWorld, Zone::CameraPeople), (Zone::CameraQr, Zone::CameraTranslate), (Zone::CameraLeftHand, Zone::CameraRightHand)] {
            assert!((at(a).center().x + at(b).center().x).abs() < 1.0 && (at(a).center().y - at(b).center().y).abs() < 1.0, "{a:?} {b:?}");
        }
        // Large, middling, small, by width (each part is as wide as its circle and its name want).
        assert!(at(Zone::CameraWorld).width() > at(Zone::CameraQr).width() && at(Zone::CameraQr).width() > at(Zone::CameraLeftHand).width());
        // A little wider than the camera, as drawn; and the count where the arcs are.
        let span = at(Zone::CameraPeople).right() - at(Zone::CameraWorld).left();
        assert!(span > 2.0 * CAMERA_HALF[0] && span < 2.8 * CAMERA_HALF[0], "{span}");
        assert!(at(Zone::CameraCount).contains_rect(at(Zone::CameraTimer)) && at(Zone::CameraCount).contains_rect(at(Zone::CameraLength)));
        for hand in [0, 1] {
            let on = camera_cluster_on_hand(hand);
            let find = |zone: Zone| on.iter().find(|p| p.zone == zone).map(|p| p.rect);
            let (mine, other) = if hand == 0 { (Zone::CameraLeftHand, Zone::CameraRightHand) } else { (Zone::CameraRightHand, Zone::CameraLeftHand) };
            assert!(find(mine).is_none(), "the hand they are on has no button: Center takes its place");
            let (center, other) = (find(Zone::CameraReposition).unwrap(), find(other).unwrap());
            assert!(center.right() <= other.left() && (center.center().y - other.center().y).abs() < 1.0, "Center, then the other hand, level");
            assert!(find(Zone::CameraCaption).unwrap().top() >= find(Zone::CameraQr).unwrap().bottom(), "the words under the cluster, toward the hand");
            for p in &on {
                for q in &on {
                    assert!(p.zone == q.zone || p.zone.never_with(q.zone) || !p.rect.intersects(q.rect), "{:?} over {:?}", p.zone, q.zone);
                }
            }
        }
    }

    /// Enzo, 2026-11-15 (L-desk-camera): on the desktop the camera's tools are a column at the left of VRChat's camera panel, about its height, where he drew it. Nothing
    /// of it lies on the panel's picture or on VRChat's buttons under it, nor where the add-on clicks (the Quick Menu's camera icon and its Stream Camera tile), at
    /// the sizes the panel was measured at and at a window just wide enough.
    #[test]
    fn on_the_desktop_the_camera_s_column_is_left_of_its_panel_and_clear_of_vrchat_s_parts() {
        for (client, panel) in [
            (vec2(1280.0, 720.0), Rect::from_min_max(pos2(332.0, 185.0), pos2(948.0, 535.0))),
            (vec2(1920.0, 1080.0), Rect::from_min_max(pos2(498.0, 277.5), pos2(1422.0, 802.5))),
            (vec2(960.0, 540.0), Rect::from_min_max(pos2(249.0, 138.0), pos2(711.0, 403.0))),
            (vec2(800.0, 600.0), Rect::from_min_max(pos2(207.0, 159.0), pos2(593.0, 378.0))),
        ] {
            let k = panel.height() / 350.0;
            let placed = camera_on_screen(panel, client);
            let at = |zone: Zone| placed.iter().find(|p| p.zone == zone).map(|p| p.rect);
            let buttons = Rect::from_min_max(pos2(panel.left() + 51.0 * k, panel.bottom()), pos2(panel.right() + 25.0 * k, panel.bottom() + 86.0 * k));
            let column = [Zone::CameraPeople, Zone::CameraWorld, Zone::CameraRecord, Zone::CameraQr, Zone::CameraLinks];
            for zone in column.into_iter().chain([Zone::CameraCaption]) {
                assert!(at(zone).is_some(), "{client:?}: {zone:?} has no room");
            }
            for p in &placed {
                assert!(Rect::from_min_size(pos2(0.0, 0.0), client).contains_rect(p.rect), "{client:?}: {:?} leaves the window", p.zone);
                if p.zone == Zone::CameraGuide {
                    let rim = panel.width() * 8.0 / 616.0;
                    let image = panel.shrink(rim);
                    assert_eq!(p.rect, Rect::from_min_max(image.min.round(), image.max.round()));
                    continue;
                }
                if p.zone == Zone::CameraScan {
                    assert!(p.rect.contains_rect(panel) && p.rect.width() - panel.width() <= 20.0 * k, "{client:?}: corners just off the rim");
                    continue;
                }
                assert!(!p.rect.intersects(panel), "{client:?}: {:?} on the camera's panel", p.zone);
                assert!(!p.rect.intersects(buttons), "{client:?}: {:?} on VRChat's buttons", p.zone);
                // The desktop keeps its column's tiles (batch 1206 changed the headset's alone).
                let own = match p.zone {
                    Zone::CameraPeople
                    | Zone::CameraWorld
                    | Zone::CameraRecord
                    | Zone::CameraVideo
                    | Zone::CameraFirstPerson
                    | Zone::CameraQr
                    | Zone::CameraLinks
                    | Zone::CameraTranslate
                    | Zone::CameraKitDemo
                    | Zone::CameraKitAdd => {
                        vec2(CAMERA_TILE[0], CAMERA_TILE[1])
                    }
                    Zone::CameraTimer | Zone::CameraFraming => vec2(CAMERA_TILE[0], CAMERA_TIMER[1]),
                    Zone::CameraFramingPicker => vec2(super::super::panels::framing_picker::DESK_PICKER_SIZE[0], super::super::panels::framing_picker::DESK_PICKER_SIZE[1]),
                    Zone::CameraLinkList => vec2(super::super::panels::links_picker::DESK_SIZE[0], super::super::panels::links_picker::DESK_SIZE[1]),
                    _ => p.zone.units().size(),
                };
                assert!((p.logical() - own).length() < 2.5, "{client:?}: {:?} is drawn at its own size in units", p.zone);
            }
            // The add-on's clicks, on the Quick Menu (the camera column is not up then, but nothing of it may ever be there).
            let (sx, sy) = (client.x / 1280.0, client.y / 720.0);
            for click in [pos2(640.0 * sx, 620.0 * sy), pos2(597.0 * sx, 345.0 * sy)] {
                assert!(!placed.iter().any(|p| !p.zone.passes_clicks() && p.rect.contains(click)), "{client:?}: something of ours where the add-on clicks {click:?}");
            }
            // One column at its left with a real gap, from its top, in order, about its height, its tiles about as tall as VRChat's buttons.
            for zone in column {
                let r = at(zone).unwrap();
                let gap = panel.left() - r.right();
                assert!(gap >= 15.0 * k && gap <= 40.0 * k, "{client:?}: {zone:?} {gap} px from the panel");
            }
            for pair in column.windows(2) {
                assert!(at(pair[0]).unwrap().bottom() < at(pair[1]).unwrap().top(), "{pair:?}");
            }
            let (top, foot) = (at(Zone::CameraPeople).unwrap().top(), at(Zone::CameraQr).unwrap().bottom());
            assert!((top - panel.top()).abs() <= 1.0, "{client:?}: the column starts level with the panel");
            assert!((foot - top) / panel.height() > 0.85 && (foot - top) / panel.height() < 1.15, "{client:?}: the column is about the panel's height");
            let tall = at(Zone::CameraPeople).unwrap().height() / k;
            assert!((70.0..=95.0).contains(&tall), "{client:?}: a tile {tall} px tall at 720");
            // The words under VRChat's buttons, starting past the Links tile under the QR code's (batch 1215), nothing else on that tile.
            let (caption, links) = (at(Zone::CameraCaption).unwrap(), at(Zone::CameraLinks).unwrap());
            assert!(caption.top() >= buttons.bottom() && caption.left() > links.right() && caption.left() - links.right() <= 12.0 * k, "{client:?}: {caption:?} {links:?}");
            assert!((links.left() - at(Zone::CameraQr).unwrap().left()).abs() <= 1.0, "{client:?}: the Links tile under the QR code's");
            for p in placed.iter().filter(|p| !matches!(p.zone, Zone::CameraLinks | Zone::CameraGuide | Zone::CameraScan)) {
                assert!(!p.rect.intersects(links), "{client:?}: {:?} on the Links tile", p.zone);
            }
        }
        // No room at all at its left: nothing, rather than parts cut off.
        assert!(camera_on_screen(Rect::from_min_max(pos2(2.0, 100.0), pos2(1278.0, 600.0)), vec2(1280.0, 720.0)).iter().all(|p| p.zone == Zone::CameraCaption || p.zone == Zone::CameraAct || p.zone == Zone::CameraScan || p.zone == Zone::CameraGuide) );
    }

    /// Branch mac/b1221-column: on a Mac the column's top is level with VRChat's camera panel's, as on Windows, wherever the words under
    /// VRChat's buttons start past the Links tile (a Retina game window too: the rim of the owner's session, 2940 x 1912), and nothing of the
    /// column ever lies on the words or on their button, wherever the panel is in the window (the column right of it, the words pushed back).
    #[cfg(target_os = "macos")]
    #[test]
    fn on_a_mac_the_camera_s_column_is_level_with_its_panel_and_never_on_the_words() {
        let column = [
            Zone::CameraPeople,
            Zone::CameraWorld,
            Zone::CameraRecord,
            Zone::CameraVideo,
            Zone::CameraQr,
            Zone::CameraTranslate,
            Zone::CameraLinks,
            Zone::CameraFirstPerson,
            Zone::CameraClose,
            Zone::CameraKitDemo,
            Zone::CameraKitAdd,
        ];
        let mut cases = vec![
            (vec2(2940.0, 1912.0), Rect::from_min_max(pos2(656.8, 490.4), pos2(2283.8, 1421.6))),
            (vec2(2940.0, 1912.0), Rect::from_min_max(pos2(652.0, 490.5), pos2(2288.0, 1421.5))),
            (vec2(1470.0, 956.0), Rect::from_min_max(pos2(328.4, 245.2), pos2(1141.9, 710.8))),
        ];
        for x in (0..=66).map(|i| i as f32 * 10.0) {
            cases.push((vec2(1280.0, 720.0), Rect::from_min_size(pos2(x, 185.0), vec2(616.0, 350.0))));
        }
        let mut level = 0;
        for (client, panel) in cases {
            let placed = camera_on_screen(panel, client);
            let at = |zone: Zone| placed.iter().find(|p| p.zone == zone).map(|p| p.rect);
            let words: Vec<Rect> = [Zone::CameraCaption, Zone::CameraAct].into_iter().filter_map(at).collect();
            for zone in column {
                if let Some(rect) = at(zone) {
                    assert!(words.iter().all(|w| !w.intersect(rect).is_positive()), "{client:?} {panel:?}: {zone:?} {rect:?} on the words {words:?}");
                }
            }
            // Its Close is never lost, nor on the camera or on another tool.
            let close = at(Zone::CameraClose).unwrap_or_else(|| panic!("{client:?} {panel:?}: no Close"));
            assert!(!close.intersect(panel).is_positive(), "{client:?} {panel:?}: Close {close:?} on the camera");
            for zone in column.into_iter().chain([Zone::CameraTimer, Zone::CameraFraming]).filter(|z| *z != Zone::CameraClose) {
                assert!(at(zone).is_none_or(|r| !r.intersect(close).is_positive()), "{client:?} {panel:?}: Close {close:?} on {zone:?}");
            }
            let (Some(people), Some(links), Some(caption)) = (at(Zone::CameraPeople), at(Zone::CameraLinks), at(Zone::CameraCaption)) else { continue };
            let left_of_it = links.right() <= panel.left();
            if left_of_it && caption.left() > links.right() && panel.top() - EDGE >= (CAMERA_TIMER[0] + CAMERA_TIMER[1]) * people.height() / CAMERA_TILE[1] {
                assert!((people.top() - panel.top()).abs() <= 1.0, "{client:?} {panel:?}: the column's top {} against the panel's {}", people.top(), panel.top());
                level += 1;
            }
        }
        assert!(level >= 3, "the Retina windows and the panel in the middle at 720 are among the cases checked level ({level})");
    }

    /// The real session of 2026-12-21: VRChat's camera turned upright took every tool away. They stand at its left, clear of the panel, of VRChat's own buttons (a
    /// column at its right then) and of each other, with their words and the two pickers in the window.
    #[cfg(target_os = "macos")]
    #[test]
    fn beside_an_upright_camera_every_tool_has_its_place() {
        for (client, panel) in [
            (vec2(2940.0, 1912.0), Rect::from_min_max(pos2(1006.0, 140.0), pos2(1934.0, 1772.0))),
            (vec2(1920.0, 1080.0), Rect::from_center_size(pos2(960.0, 540.0), vec2(525.0, 924.0))),
            (vec2(1280.0, 720.0), Rect::from_center_size(pos2(640.0, 360.0), vec2(350.0, 616.0))),
        ] {
            let placed = camera_on_screen(panel, client);
            let k = panel.width() / CAMERA_PANEL_TALL;
            let buttons = Rect::from_min_max(pos2(panel.right(), panel.top()), pos2(panel.right() + DESK_CAMERA_BUTTONS[0] * k, panel.bottom()));
            let at = |zone: Zone| placed.iter().find(|p| p.zone == zone).map(|p| p.rect).unwrap_or_else(|| panic!("{client:?}: no {zone:?}"));
            let column = [
                Zone::CameraPeople, Zone::CameraWorld, Zone::CameraRecord, Zone::CameraVideo, Zone::CameraQr, Zone::CameraLinks, Zone::CameraFirstPerson, Zone::CameraClose,
                Zone::CameraTimer, Zone::CameraFraming, Zone::CameraCaption, Zone::CameraAct,
            ];
            for (i, zone) in column.into_iter().enumerate() {
                let rect = at(zone);
                assert!(!rect.intersect(panel).is_positive() && !rect.intersect(buttons).is_positive(), "{client:?}: {zone:?} {rect:?} on VRChat's {panel:?}");
                let bar = Rect::from_min_size(pos2(0.0, 0.0), Vec2::from(DESK_VRCHAT_BAR) * client.y / 720.0);
                assert!(!rect.intersect(bar).is_positive(), "{client:?}: {zone:?} {rect:?} on VRChat's bar {bar:?}");
                for other in &column[i + 1..] {
                    assert!(!rect.intersect(at(*other)).is_positive(), "{client:?}: {zone:?} {rect:?} on {other:?} {:?}", at(*other));
                }
            }
            for zone in [Zone::CameraFramingPicker, Zone::CameraLinkList, Zone::CameraShareDesk] {
                let rect = at(zone);
                assert!(!rect.intersect(panel).is_positive() && !rect.intersect(buttons).is_positive(), "{client:?}: {zone:?} {rect:?} on VRChat's {panel:?} {buttons:?}");
            }
        }
    }

    /// Enzo (F13): the wheel's Stop lies under the ring, clear of its cells, its second rings and VRChat's wheel.
    #[test]
    fn the_wheel_s_stop_is_clear_of_the_ring() {
        let stop = Zone::WheelStop.units();
        let cells: Vec<Ring> = Zone::WHEEL.iter().filter_map(|z| z.ring()).collect();
        for i in 0..=20 {
            for j in 0..=8 {
                let p = pos2(stop.left() + stop.width() * i as f32 / 20.0, stop.top() + stop.height() * j as f32 / 8.0);
                assert!(cells.iter().all(|c| !c.contains(p.to_vec2())), "{p:?} on a cell");
                assert!(p.to_vec2().length() > 110.0, "{p:?} on VRChat's wheel");
            }
        }
        for (w, h) in SIZES {
            assert!(place(Zone::WheelStop, vec2(w, h)).is_some(), "{w}x{h}: no room under the ring");
        }
    }

    /// REQUEST13: the share column beside VRChat's camera on a screen is there at 1280 x 720 (the panel measured on
    /// `p1-stream-camera`), past VRChat's arrow, under nothing of VRChat's row, inside the window.
    /// REQUEST13: in a headset the share row sits right under VRChat's row of buttons (the line the caption takes the rest
    /// of the time), with the gap the caption has from them; the caption then goes under the row; nothing of it lies on
    /// the camera's picture or on VRChat's buttons.
    #[test]
    fn the_share_row_sits_right_under_vrchat_s_buttons_and_the_caption_under_it() {
        let share = Zone::CameraShare.units();
        let caption = Zone::CameraCaption.units();
        assert_eq!(share.top(), caption.top(), "where the caption is otherwise");
        let picture = Rect::from_min_max(pos2(-CAMERA_HALF[0], -CAMERA_HALF[1]), pos2(CAMERA_HALF[0], CAMERA_HALF[1]));
        // VRChat's buttons and the labels under them (Anchor, Behavior: batch 1207's sandbox pictures, [`VRCHAT_CAMERA_ROW`]).
        let buttons = Rect::from_min_max(pos2(-165.0, 113.0), pos2(150.0, VRCHAT_CAMERA_ROW[2]));
        assert!(!share.intersects(picture) && !share.intersects(buttons) && share.top() - buttons.bottom() <= 10.0, "{share:?}");
        let mut places = vec![in_units(Zone::CameraCaption), in_units(Zone::CameraShare)];
        caption_under_share(&mut places, CAMERA_SHARE[1] - CAMERA_SHARE[0]);
        let moved = places[0].rect;
        assert!(moved.top() >= share.bottom() && moved.top() - share.bottom() <= 10.0, "the caption right under the row: {moved:?}");
        assert_eq!(places[1].rect, share, "the row stays");
    }

    #[test]
    fn the_share_column_is_right_of_the_camera_at_720() {
        let panel = Rect::from_min_max(pos2(332.0, 185.0), pos2(948.0, 535.0));
        let placed = camera_on_screen(panel, vec2(1280.0, 720.0));
        let share = placed.iter().find(|p| p.zone == Zone::CameraShareDesk).expect("placed at 720");
        assert!(share.rect.left() >= panel.right() + DESK_CAMERA_ARROW + 10.0, "{:?}", share.rect);
        assert!(share.rect.right() <= 1280.0 && share.rect.bottom() <= 720.0, "{:?}", share.rect);
        assert!((share.logical() - Zone::CameraShareDesk.units().size()).length() < 2.5);
    }

    /// VRChat's Quick Menu: its main panel, header/FPS row, bottom icons and both wings (one wing or none is fewer of them).
    const VRCHAT_QM: [Rect; 5] = [VRCHAT_QM_MAIN, VRCHAT_QM_HEADER, VRCHAT_QM_BOTTOM, VRCHAT_QM_LEFT_WING, VRCHAT_QM_RIGHT_WING];

    /// [`VRCHAT_QM`] on a desktop window of `client`'s size.
    fn vrchat_qm_on_screen(client: Vec2) -> [Rect; 5] {
        let (center, unit) = quick_menu(client);
        VRCHAT_QM.map(|u| Rect::from_min_max(center + u.min.to_vec2() * unit, center + u.max.to_vec2() * unit))
    }

    /// Batch 1212 item 3: the "Show Orbiters" pill never clips or overlaps any VRChat Quick Menu surface,
    /// at every language's pill width, in VR and across all desktop window sizes and aspects.
    #[test]
    fn show_pill_never_overlaps_vrchat_quick_menu_or_wings() {
        use orbiters_i18n::{in_language, Language};
        for lang in Language::ALL {
            in_language(lang, || {
                for desktop in [false, true] {
                    let facts = super::super::panels::Facts { desktop, peek: true, hidden: true, ..Default::default() };
                    let pill_size = super::super::panels::show_pill_size(&facts);
                    let units = show_pill_units(pill_size.x, pill_size.y);
                    // In Quick Menu units (VR & desktop base): above the header with gap, clear of all VRChat surfaces.
                    assert!(units.bottom() <= VRCHAT_QM_HEADER.top() - SHOW_PILL_GAP + 0.01, "{lang:?} desktop={desktop}: {units:?}");
                    for vrc in VRCHAT_QM {
                        assert!(!units.intersects(vrc), "{lang:?} desktop={desktop}: pill {units:?} overlaps VRChat {vrc:?}");
                    }
                    if !desktop {
                        continue;
                    }
                    for (w, h) in SIZES.into_iter().chain([(2560.0, 1440.0), (640.0, 480.0)]) {
                        let client = vec2(w, h);
                        let placed = show_pill_on_screen(client, pill_size.x, pill_size.y).unwrap_or_else(|| panic!("{lang:?} {w}x{h}: pill did not fit"));
                        assert!(Rect::from_min_size(pos2(0.0, 0.0), client).contains_rect(placed.rect), "{lang:?} {w}x{h}: {:?}", placed.rect);
                        for vrc in vrchat_qm_on_screen(client) {
                            assert!(!placed.rect.intersects(vrc), "{lang:?} {w}x{h}: pill {:?} overlaps VRChat {vrc:?}", placed.rect);
                        }
                    }
                }
            });
        }
        // Nor do the Hide controls while the menus are shown.
        for vrc in VRCHAT_QM {
            assert!(!Zone::WingName.units().intersects(vrc) && !Zone::QmStrip.units().intersects(vrc), "{vrc:?}");
        }
    }

    /// The floating Free space chip (in Zone::SheetCorner above the sheet's top-right, left of the status chip) never overlaps any
    /// VRChat Quick Menu surface, the status chip or the Hide controls either.
    #[test]
    fn free_space_chip_never_overlaps_vrchat_quick_menu_or_its_neighbours() {
        use super::super::panels::{corner_float_items, Action, Corner, Facts, Sheet};
        use orbiters_i18n::{in_language, Language};
        if !orbiters_core::osc::VRCHAT_RUNS_HERE {
            return;
        }
        for (lang, desktop, bytes) in Language::ALL.into_iter().flat_map(|l| [(l, false, 0u64), (l, false, 10_800_000_000), (l, true, 0), (l, true, 10_800_000_000)]) {
            in_language(lang, || {
                let page_facts = Facts {
                    desktop,
                    sheet: Some(Sheet::Pictures),
                    sheet_title: "Media".into(),
                    free_space_bytes: bytes,
                    corner: Corner { cpu_percent: Some(3.0), gpu_percent: Some(7.0), ..Default::default() },
                    ..Default::default()
                };
                let back_units = in_units(Zone::SheetBack);
                let corner_u = super::super::corner_placed(&page_facts, back_units).expect("corner floats");
                let items_u = corner_float_items(&page_facts, corner_u.logical().x, corner_u.logical().y);
                let fs_item = items_u.iter().find(|i| i.action == Action::FreeSpace).expect("Free space chip present");
                let fs_units = fs_item.rect.translate(corner_u.rect.min.to_vec2());
                // Clear of every sibling chip in SheetCorner.
                for other in items_u.iter().filter(|i| i.action != Action::FreeSpace) {
                    assert!(!fs_item.rect.intersects(other.rect), "{lang:?} desktop={desktop} bytes={bytes}: Free space overlaps {:?}", other.look);
                }
                // Clear of every VRChat surface and Hide controls in Quick Menu units (VR & desktop base).
                for vrc in VRCHAT_QM {
                    assert!(!fs_units.intersects(vrc), "{lang:?} desktop={desktop} bytes={bytes}: Free space chip {fs_units:?} overlaps VRChat {vrc:?}");
                }
                assert!(!fs_units.intersects(Zone::WingName.units()) && !fs_units.intersects(Zone::QmStrip.units()) && !fs_units.intersects(back_units.rect));
                // Clear of every VRChat surface in VR after `clear_of_sheet_at` and inside every desktop window size.
                if !desktop {
                    let vr_corner = super::super::vr::clear_of_sheet_at(corner_u, true, 1.0);
                    let vr_fs = fs_item.rect.translate(vr_corner.rect.min.to_vec2());
                    for vrc in VRCHAT_QM {
                        assert!(!vr_fs.intersects(vrc), "{lang:?} VR bytes={bytes}: Free space chip {vr_fs:?} overlaps VRChat {vrc:?}");
                    }
                    return;
                }
                for (w, h) in SIZES.into_iter().chain([(2560.0, 1440.0), (640.0, 480.0)]) {
                    let client = vec2(w, h);
                    let Some(back_px) = place(Zone::SheetBack, client) else { continue };
                    let corner_px = super::super::corner_placed(&page_facts, back_px).expect("desktop corner floats");
                    let fs_px = Rect::from_min_size(corner_px.rect.min + fs_item.rect.min.to_vec2() * corner_px.unit, fs_item.rect.size() * corner_px.unit);
                    assert!(Rect::from_min_size(pos2(0.0, 0.0), client).contains_rect(fs_px), "{lang:?} {w}x{h}: Free space chip {fs_px:?} outside window");
                    for vrc in vrchat_qm_on_screen(client) {
                        assert!(!fs_px.intersects(vrc), "{lang:?} {w}x{h}: Free space chip {fs_px:?} overlaps VRChat {vrc:?}");
                    }
                }
            });
        }
    }

}
