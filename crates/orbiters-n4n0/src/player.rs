//! The hand player on the avatar (contracts `n4n0::player`, Docs/n4n0.md › Hand player): what the desktop says to it.
//!
//! - `N4N0/Player/Open` (synced) shows it 0.5 m before its owner's eyes; off hides it. Said when it changes and again
//!   whenever an avatar loads (VRChat forgets what was set before).
//! - Its memory goes through the text channel as the link card's does (clear, then blocks in three steps, the channel's
//!   pointers right below the place block's): flags (my video or the world's, the size code, the QR sent), the broadcast's
//!   Quad5 tag and the QR of its join address. While it is open every block goes again in turn every
//!   [`RESEND`] (with the world's video: the first block alone), for whoever loads the avatar later.
//! - A new broadcast (another tag) or another mode clears the memory first; a size or the QR arriving only rewrites the
//!   blocks that differ.
//! - `N4N0/Player/NextDesign`, on an avatar that carries several designs of it: a pulse for each press of Change design, whether it
//!   is open or not. `DesignBit0` and on are the avatar's own.
//! - `N4N0/Player/HeldLeft`, `HeldRight` and `Crossed` are the avatar's own (its latch): read, never set.

use orbiters_contracts::n4n0::player as contract;
use orbiters_n4n0_core::menu::screen::{CardSender, Send};
use rosc::OscType;
use std::time::{Duration, Instant};

/// How often every block of an open player's memory goes again (contracts A4).
pub const RESEND: Duration = Duration::from_secs(10);

type Message = (String, OscType);

pub(crate) const RGB: [&str; 3] = ["N4N0/Player/Red", "N4N0/Player/Green", "N4N0/Player/Blue"];

/// What the desktop wants the avatar's hand player to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub open: bool,
    /// My video (mode B: the card others find and replace with the video) or the world's (mode A).
    pub mine: bool,
    /// The size code, 0..3 (contracts `WIDTHS`).
    pub size: u8,
    /// The broadcast's tag id, once the sync service gave one.
    pub tag: Option<u8>,
    /// The QR's 625 modules (row-major, `true` dark), once there is a join address.
    pub qr: Option<Vec<bool>>,
}

/// The avatar's hand player, as the runtime drives it.
#[derive(Default)]
pub struct PlayerOut {
    /// The worn avatar's N4N0 has the hand player (`N4N0/Player/Open` among its parameters).
    pub present: bool,
    pub wanted: Wanted,
    /// What `Open` was last set to (none: say it again).
    open_sent: Option<bool>,
    /// The memory's sender, for the mode and tag it was cleared for.
    sender: Option<(CardSender, bool, Option<u8>)>,
    sync: usize,
    /// The avatar's latch: a hand at each handle, the hands crossed.
    pub held: [bool; 2],
    pub crossed: bool,
    pub(crate) has_light: bool,
    light: Option<(Instant, [u8; 3])>,
    light_sent: Option<(Instant, [u8; 3])>,
    shared_light: [u8; 3],
    shared_at: Option<Instant>,
    /// Local avatar latch, 0 dropped, 1 left, 2 right, 3 another person.
    pub holder: Option<u8>,
    pub holder_ns: u64,
    pub grip_ns: u64,
    designs: Designs,
    /// Bumped when `N4N0/Player/Open` turns on unsolicited from VRChat's Action Menu (not our own echo).
    pub manual_open: u32,
}

/// How long a pulse is on, and then off before the next.
const PULSE: Duration = Duration::from_millis(contract::PULSE_MS);

/// The designs the avatar worn carries of its hand player: whether there is another to show, and the pulses still to give.
#[derive(Default)]
struct Designs {
    can: bool,
    /// The synced bits their number takes.
    bits: u32,
    waiting: u8,
    /// `NextDesign` is on, as last sent; when it may change again.
    on: bool,
    until: Option<Instant>,
}

/// The shader copies the header tag literally. Readers also recognize
/// size-bearing test builds. Send the original CRC to all broadcast peers
/// and reserve a separate word for private playback.
pub const SIZE_MASK: [u8; 4] = [11, 38, 53, 93];
pub const LOCAL_MASK: [u8; 4] = [99, 147, 170, 176];

impl PlayerOut {
    /// An avatar loaded (or the same one again): whether it has the player, its text channel's values; everything is said
    /// again, the memory cleared first.
    pub fn avatar(&mut self, present: bool, sync: Option<usize>) {
        self.present = present;
        self.sync = sync.unwrap_or(0);
        // A loaded avatar's player starts closed: only an open one is said again.
        self.open_sent = Some(false);
        self.sender = None;
        self.held = [false; 2];
        self.crossed = false;
        self.holder = None;
        self.grip_ns = 0;
        self.holder_ns = 0;
        self.has_light = false;
        self.light = None;
        self.light_sent = None;
        self.shared_light = [0; 3];
        self.shared_at = None;
        // Told again by [`Self::designs_of`]; a pulse under way is still ended then.
        (self.designs.can, self.designs.bits, self.designs.waiting) = (false, 0, 0);
    }

    /// What the avatar lists of its designs (after [`Self::avatar`]).
    pub(crate) fn designs_of(&mut self, has: impl Fn(&str) -> bool) {
        self.designs.can = self.present && has(contract::NEXT_DESIGN);
        self.designs.bits = if self.present { contract::design_bits(has) } else { 0 };
        self.designs.on &= self.designs.can;
    }

    /// Whether the avatar has another design to show: without it there is no button and nothing is sent.
    pub fn has_designs(&self) -> bool {
        self.designs.can
    }

    /// The synced bits its designs take.
    pub(crate) fn design_bits(&self) -> u32 {
        self.designs.bits
    }

    /// Change design was pressed: one design on, after those still to come.
    pub fn next_design(&mut self) {
        if self.designs.can {
            self.designs.waiting = (self.designs.waiting + 1).min(contract::DESIGNS.len() as u8);
        }
    }

    /// The pulse's next edge, when it is time for it.
    pub(crate) fn design_parameters(&mut self, now: Instant) -> Vec<Message> {
        let d = &mut self.designs;
        if !d.can || d.until.is_some_and(|t| now < t) || (!d.on && d.waiting == 0) {
            return Vec::new();
        }
        if !d.on {
            d.waiting -= 1;
        }
        d.on = !d.on;
        d.until = Some(now + PULSE);
        vec![(crate::runtime::parameter(contract::NEXT_DESIGN), OscType::Bool(d.on))]
    }

    /// When [`Self::design_parameters`] has something to say, if it does.
    pub(crate) fn design_due(&self, now: Instant) -> Option<Instant> {
        let d = &self.designs;
        (d.can && (d.on || d.waiting > 0)).then(|| d.until.map_or(now, |t| t.max(now)))
    }

    pub(crate) fn light(&mut self, rgb: [u8; 3], now: Instant) -> bool {
        if !self.has_light || !self.present || !self.wanted.open || !self.wanted.mine {
            return false;
        }
        self.light = (rgb != [0; 3]).then(|| (now, rgb.map(|c| c.min(127))));
        true
    }

    pub(crate) fn light_expiry(&self) -> Option<Instant> {
        self.light.map(|(at, _)| at + Duration::from_secs(1))
    }

    /// The wearer gets the colour directly. Expire it even if the overlay disappears.
    pub(crate) fn light_parameters(&mut self, now: Instant) -> Vec<Message> {
        if !self.wanted.open || !self.wanted.mine || self.light_expiry().is_some_and(|t| t <= now) {
            self.light = None;
        }
        let rgb = self.light.map_or([0; 3], |(_, rgb)| rgb);
        if rgb == [0; 3] {
            if self.light_sent.take().is_none() {
                return Vec::new();
            }
        } else {
            if self.light_sent.is_some_and(|(t, last)| rgb == last && now.duration_since(t) < Duration::from_millis(500)) {
                return Vec::new();
            }
            self.light_sent = Some((now, rgb));
        }
        RGB.into_iter().zip(rgb).map(|(name, c)| (crate::runtime::parameter(name), OscType::Float(f32::from(c) / 127.0))).collect()
    }

    pub fn holder_changed(&mut self, value: &orbiters_core::osc::OscValue) -> bool {
        let orbiters_core::osc::OscValue::Int(code @ 0..=3) = value else { return false };
        let changed = self.holder.replace(*code as u8) != Some(*code as u8);
        if changed { self.holder_ns = orbiters_core::clock::now_ns(); }
        changed
    }

    /// Marks the avatar's hand player present when live OSC proves it (`N4N0/Player/*`), even before OSCQuery read it.
    pub fn ensure_present(&mut self, sync: Option<usize>) -> bool {
        let changed = !self.present || (self.sync == 0 && sync.is_some());
        self.present = true;
        if self.sync == 0 {
            self.sync = sync.unwrap_or(8);
        }
        changed
    }

    /// Reads one of the avatar's own parameters (`on`: its value, truthy); whether it was the player's.
    pub fn heard(&mut self, name: &str, on: bool) -> bool {
        let before = self.held;
        match name {
            contract::HELD_LEFT => self.held[0] = on,
            contract::HELD_RIGHT => self.held[1] = on,
            contract::CROSSED => self.crossed = on,
            contract::OPEN => {
                // Opened or closed from N4N0's Action Menu (More › Hand player): what is wanted follows.
                if on && self.open_sent != Some(true) {
                    self.manual_open = self.manual_open.wrapping_add(1);
                }
                self.wanted.open = on;
                self.open_sent = Some(on);
            }
            _ => return false,
        }
        if before != self.held { self.grip_ns = orbiters_core::clock::now_ns(); }
        true
    }

    pub fn carrier_signal(&self) -> (Option<u8>, u64) {
        // A newer latch transition can repair a lost local Holder packet.
        // A guest has neither local latch. Silence is not a release.
        let stale = self.grip_ns > self.holder_ns && (self.holder != Some(3) || self.held != [false; 2]);
        (self.holder.filter(|_| !stale), self.holder_ns.max(self.grip_ns))
    }

    /// The parameters to set now (`Open` when it changed or an avatar loaded).
    pub fn parameters(&mut self) -> Vec<Message> {
        if !self.present || self.open_sent == Some(self.wanted.open) {
            return Vec::new();
        }
        self.open_sent = Some(self.wanted.open);
        vec![(crate::runtime::parameter(contract::OPEN), OscType::Bool(self.wanted.open))]
    }

    /// The memory as wanted, for the channel's `sync` values: with the world's video only its first block.
    fn memory(&self) -> Vec<u8> {
        let w = &self.wanted;
        let mut m = contract::memory(self.sync, w.mine, w.size, w.mine.then_some(w.tag.unwrap_or(0)), w.qr.as_deref().filter(|_| w.mine));
        if self.has_light && w.mine && m.len() >= 6 {
            // Header bytes 1 and 5 were unused. Byte 4's low three bits still belong to the tag.
            let [r, g, b] = self.shared_light;
            m[1] = r;
            m[5] = g;
            m[4] |= (b >> 3) << 3;
        }
        if !w.mine {
            m.truncate(self.sync.min(m.len()));
        }
        m
    }

    /// Whether the memory has a step to send at `now`.
    pub fn wants(&mut self, now: Instant) -> bool {
        if !self.present || !self.wanted.open || self.sync == 0 {
            return false;
        }
        // Don't continually dirty the header ahead of the QR or a late joiner's resend.
        // Leave the colour fixed across the sender's values and pointer steps.
        // A pause between Values and Pointer must still send a separate dark block.
        if self.light.is_none() && !self.mid_block() {
            self.shared_light = [0; 3];
            self.shared_at = None;
        } else if self.shared_at.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(900))
            && self.sender.as_ref().is_none_or(|(s, _, _)| !s.wants(now))
        {
            if let Some((_, rgb)) = self.light {
                self.shared_light = rgb;
                self.shared_at = Some(now);
            }
        }
        self.refresh();
        self.sender.as_ref().is_some_and(|(s, _, _)| s.wants(now))
    }

    /// Whether a step of the memory waits to be sent, for the thread to come back for it ([`Self::wants`] decides it anew then).
    pub(crate) fn has_a_step(&self, now: Instant) -> bool {
        self.is_out() && self.sender.as_ref().is_none_or(|(s, _, _)| s.wants(now))
    }

    /// Out on an avatar whose text channel can tell it things.
    pub(crate) fn is_out(&self) -> bool {
        self.present && self.wanted.open && self.sync != 0
    }

    /// A new sender when the mode or the broadcast changed (cleared first), else the bytes that changed.
    fn refresh(&mut self) {
        let (mine, tag) = (self.wanted.mine, self.wanted.tag.filter(|_| self.wanted.mine));
        let mut bytes = self.memory();
        // The broadcast CRC is shared with every released reader. Only
        // private cards can carry extra data in its check bits.
        if mine && tag.is_none() {
            let mask = LOCAL_MASK[(self.wanted.size & 3) as usize];
            bytes[2] ^= mask & 127;
            bytes[3] ^= mask >> 7;
        }
        match self.sender.as_mut() {
            Some((sender, m, t)) if *m == mine && *t == tag => sender.update(bytes),
            _ => self.sender = Some((CardSender::new(self.sync, bytes).resending_every(RESEND), mine, tag)),
        }
    }

    pub fn mid_block(&self) -> bool {
        self.sender.as_ref().is_some_and(|(s, _, _)| s.mid_block())
    }

    /// Something else moved the pointer onto a block of its own: the next block rests first.
    pub fn moved_elsewhere(&mut self) {
        if let Some((s, _, _)) = self.sender.as_mut() {
            s.moved_elsewhere();
        }
    }

    /// The next step of the memory (call only when [`PlayerOut::wants`]).
    pub fn step(&mut self, now: Instant) -> Option<Send> {
        self.sender.as_mut().map(|(s, _, _)| s.step(now))
    }

    /// A step's messages on the text channel (contracts `n4n0::player::pointers`).
    pub fn messages(&self, send: &Send) -> Vec<Message> {
        use orbiters_contracts::n4n0::{params, sync_value};
        let (clear, first, _) = contract::pointers(self.sync);
        let pointer = |p: i32| vec![(crate::runtime::parameter(params::TEXT_POINTER), OscType::Int(p))];
        match send {
            Send::Rest => pointer(0),
            Send::Values(_, bytes) => bytes.iter().take(self.sync).enumerate().map(|(i, &b)| (crate::runtime::parameter(&params::text_sync(i)), OscType::Float(sync_value(b)))).collect(),
            Send::Pointer(block) => pointer(first + *block as i32),
            Send::Clear => pointer(clear),
        }
    }
}

/// The QR's modules for a join address (`HTTPS://ORBITERS.CC/P/XXXXXXXX`): version 2, error correction M, the matrix only,
/// row-major from the top-left, `true` dark. `None` when it does not fit version 2 (it always does for the service's
/// addresses: 38 alphanumeric characters at most).
pub fn qr_modules(address: &str) -> Option<Vec<bool>> {
    let code = qrcode::QrCode::with_version(address.as_bytes(), qrcode::Version::Normal(2), qrcode::EcLevel::M).ok()?;
    (code.width() == contract::QR_SIDE).then(|| code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn player_holder_distinguishes_a_friend_from_either_wrist() {
        use orbiters_core::osc::OscValue::Int;
        let mut p = super::PlayerOut::default();
        for code in [1, 2, 3, 0] {
            assert!(p.holder_changed(&Int(code)));
            assert_eq!(p.holder, Some(code as u8));
            assert!(!p.holder_changed(&Int(code)));
        }
        assert!(!p.holder_changed(&Int(4)));
        p.avatar(true, None);
        assert!(p.holder.is_none());
    }

    use super::*;
    use orbiters_contracts::n4n0::params;

    fn pointer_of(out: &[Message]) -> Option<i32> {
        out.iter().find_map(|(a, v)| if a.ends_with(params::TEXT_POINTER) { if let OscType::Int(p) = v { Some(*p) } else { None } } else { None })
    }

    /// Every step until the memory is whole, then until `until`: the pointers set, in order.
    fn run(p: &mut PlayerOut, from: Instant, until: Duration) -> Vec<i32> {
        let mut pointers = Vec::new();
        let mut t = from;
        while t < from + until {
            if p.wants(t) {
                let send = p.step(t).unwrap();
                if let Some(x) = pointer_of(&p.messages(&send)) {
                    pointers.push(x);
                }
            }
            t += Duration::from_millis(100);
        }
        pointers
    }

    #[test]
    fn video_light_requires_a_capable_avatar_and_expires_without_a_close() {
        let mut p = PlayerOut::default();
        p.avatar(true, Some(8));
        p.wanted = Wanted { open: true, mine: true, size: 3, tag: Some(42), qr: qr_modules("HTTPS://ORBITERS.CC/P/ABCDEFGH") };
        let original = p.memory();
        let now = Instant::now();
        assert!(!p.light([127; 3], now));
        assert!(p.light_parameters(now).is_empty());
        p.has_light = true;
        assert!(p.light([51, 91, 122], now));
        assert_eq!(p.light_parameters(now).len(), 3);
        assert!(p.wants(now));
        let mut header = p.memory();
        assert_eq!((header[1], header[5], header[4] >> 3), (51, 91, 15));
        header[1] = 0;
        header[5] = 0;
        header[4] &= 7;
        assert_eq!(header, original, "preserve size, tag and QR");
        let off = p.light_parameters(now + Duration::from_secs(1));
        assert_eq!(off.len(), 3);
        assert!(off.iter().all(|(_, v)| *v == OscType::Float(0.0)));
        assert!(p.wants(now + Duration::from_secs(1)));
        assert_eq!(p.memory(), original);
    }

    #[test]
    fn pausing_between_colour_and_pointer_still_sends_black() {
        let mut p = PlayerOut::default();
        p.avatar(true, Some(8));
        p.has_light = true;
        p.wanted = Wanted { open: true, mine: true, ..Default::default() };
        let now = Instant::now();
        p.light([127; 3], now);
        p.light_parameters(now);
        let step = |p: &mut PlayerOut| {
            assert!(p.wants(now));
            p.step(now).unwrap()
        };
        assert!(matches!(step(&mut p), Send::Clear));
        assert!(matches!(step(&mut p), Send::Values(0, v) if v[1] == 127));
        p.light([0; 3], now);
        p.light_parameters(now);
        assert!(matches!(step(&mut p), Send::Pointer(0)));
        assert!(matches!(step(&mut p), Send::Rest));
        assert!(matches!(step(&mut p), Send::Values(0, v) if (v[1], v[5], v[4] >> 3) == (0, 0, 0)));
    }

    #[test]
    fn colour_changes_never_starve_the_join_code() {
        let mut p = PlayerOut::default();
        p.avatar(true, Some(8));
        p.has_light = true;
        p.wanted = Wanted { open: true, mine: true, size: 2, tag: Some(42), qr: qr_modules("HTTPS://ORBITERS.CC/P/ABCDEFGH") };
        let start = Instant::now();
        let (_, first, blocks) = contract::pointers(8);
        let mut written = std::collections::BTreeSet::new();
        for tick in 1..90 {
            let at = start + Duration::from_millis(tick * 100);
            p.light([tick as u8; 3], at);
            p.light_parameters(at);
            if p.wants(at) {
                let send = p.step(at).unwrap();
                if let Some(x) = pointer_of(&p.messages(&send)).filter(|&x| x >= first) {
                    written.insert(x);
                }
            }
        }
        assert_eq!(written, (first..first + blocks as i32).collect());
    }

    #[test]
    fn opening_says_open_once_and_again_after_an_avatar_load() {
        let mut p = PlayerOut::default();
        p.avatar(true, Some(8));
        assert!(p.parameters().is_empty(), "closed: nothing to say before it was ever opened");
        p.wanted.open = true;
        assert_eq!(p.parameters(), vec![(crate::runtime::parameter(contract::OPEN), OscType::Bool(true))]);
        assert!(p.parameters().is_empty(), "once");
        p.avatar(true, Some(8));
        assert_eq!(p.parameters().len(), 1, "a loaded avatar hears it again");
        let mut none = PlayerOut::default();
        none.avatar(false, Some(8));
        none.wanted.open = true;
        assert!(none.parameters().is_empty() && !none.wants(Instant::now()), "nothing for an avatar without the player");
    }

    #[test]
    fn my_video_clears_then_writes_every_block_on_the_player_s_pointers_then_resends_every_ten_seconds() {
        let mut p = PlayerOut::default();
        p.avatar(true, Some(8));
        p.wanted = Wanted { open: true, mine: true, size: 2, tag: Some(42), qr: qr_modules("HTTPS://ORBITERS.CC/P/ABCDEFGH") };
        assert!(p.wanted.qr.as_ref().is_some_and(|q| q.len() == 625));
        let t0 = Instant::now();
        let pointers = run(&mut p, t0, Duration::from_secs(9));
        let (clear, first, blocks) = contract::pointers(8);
        assert_eq!((clear, first, blocks), (173, 174, 12));
        assert_eq!(pointers[0], clear, "cleared first");
        let written: std::collections::BTreeSet<i32> = pointers.iter().copied().filter(|&x| x >= first).collect();
        assert_eq!(written, (first..first + blocks as i32).collect(), "every block, on the player's pointers");
        assert!(pointers.iter().all(|&x| x == 0 || x == clear || (first..first + blocks as i32).contains(&x)), "nothing else: {pointers:?}");
        // Whole: nothing until ten seconds after, then every block again, without a clear.
        let later = run(&mut p, t0 + Duration::from_secs(9), Duration::from_secs(12));
        assert!(later.iter().filter(|&&x| x >= first).count() >= blocks, "a pass of resends: {later:?}");
        assert!(!later.contains(&clear));
    }

    #[test]
    fn the_memory_says_mode_size_tag_and_qr_as_the_contract_does() {
        let mut p = PlayerOut::default();
        p.avatar(true, Some(8));
        let qr = qr_modules("HTTPS://DEV.ORBITERS.CC/P/ABCDEFGH");
        p.wanted = Wanted { open: true, mine: true, size: 1, tag: Some(7), qr: qr.clone() };
        assert_eq!(p.memory(), contract::memory(8, true, 1, Some(7), qr.as_deref()));
        // The world's video: the first block alone, no tag nor QR.
        p.wanted.mine = false;
        assert_eq!(p.memory(), vec![1 << contract::SIZE_SHIFT, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_new_broadcast_clears_first_and_a_size_rewrites_only_the_first_block() {
        let mut p = PlayerOut::default();
        p.avatar(true, Some(8));
        p.wanted = Wanted { open: true, mine: true, size: 0, tag: Some(3), qr: None };
        let t0 = Instant::now();
        run(&mut p, t0, Duration::from_secs(5));
        let (clear, first, _) = contract::pointers(8);
        p.wanted.size = 3;
        let after_size = run(&mut p, t0 + Duration::from_secs(5), Duration::from_secs(2));
        assert_eq!(after_size.iter().copied().filter(|&x| x != 0).collect::<Vec<_>>(), vec![first], "the flags' block alone");
        p.wanted.tag = Some(4);
        let after_tag = run(&mut p, t0 + Duration::from_secs(7), Duration::from_secs(2));
        assert_eq!(after_tag[0], clear, "another broadcast starts from nothing");
    }

    /// What is said over `ms`, a look every 10 ms: when, and whether on.
    fn designs_said(p: &mut PlayerOut, from: Instant, ms: u64) -> Vec<(u64, bool)> {
        (0..ms).step_by(10).filter_map(|at| {
            let said = p.design_parameters(from + Duration::from_millis(at));
            assert!(said.len() <= 1 && said.iter().all(|(a, _)| a.ends_with("/N4N0/Player/NextDesign")));
            said.first().map(|(_, v)| (at, *v == OscType::Bool(true)))
        }).collect()
    }

    #[test]
    fn an_avatar_without_other_designs_is_offered_and_told_nothing() {
        let t = Instant::now();
        let mut p = PlayerOut::default();
        for (present, named) in [(true, ""), (false, contract::NEXT_DESIGN)] {
            p.avatar(present, Some(8));
            p.designs_of(|n| n == named);
            p.next_design();
            assert!(!p.has_designs() && p.design_due(t).is_none() && p.design_bits() == 0);
            assert!(designs_said(&mut p, t, 1_000).is_empty());
        }
    }

    #[test]
    fn each_press_is_a_rise_of_its_own_open_or_closed() {
        let t = Instant::now();
        let mut p = PlayerOut::default();
        p.avatar(true, Some(8));
        p.designs_of(|n| [contract::NEXT_DESIGN, "N4N0/Player/DesignBit0", "N4N0/Player/DesignBit1"].contains(&n));
        assert!(p.has_designs() && !p.wanted.open && p.design_bits() == 2);
        assert!(designs_said(&mut p, t, 500).is_empty(), "nothing before a press");
        // Two at once: on 200 ms, off 200 ms, and again.
        p.next_design();
        p.next_design();
        assert_eq!(p.design_due(t), Some(t));
        assert_eq!(designs_said(&mut p, t, 3_000), [(0, true), (200, false), (400, true), (600, false)]);
        assert_eq!(p.design_due(t + Duration::from_secs(3)), None);
        // Another avatar read in the middle of one: what is still to come is dropped, the pulse under way ends.
        let t = t + Duration::from_secs(10);
        p.next_design();
        p.next_design();
        assert_eq!(designs_said(&mut p, t, 100), [(0, true)]);
        p.avatar(true, Some(8));
        assert!(designs_said(&mut p, t, 1_000).is_empty(), "not known yet");
        p.designs_of(|n| n == contract::NEXT_DESIGN);
        assert_eq!(designs_said(&mut p, t, 1_000), [(200, false)]);
    }

    #[test]
    fn the_latch_is_read_and_the_action_menu_s_toggle_is_followed() {
        let mut p = PlayerOut::default();
        p.avatar(true, Some(8));
        assert!(p.heard(contract::HELD_RIGHT, true));
        assert_eq!(p.held, [false, true]);
        assert!(p.heard(contract::OPEN, true));
        assert!(p.wanted.open && p.parameters().is_empty(), "opened from the avatar: nothing to say back");
        assert!(!p.heard("N4N0/Screen/Placed", true));
    }

    #[test]
    fn the_service_s_addresses_fit_version_2() {
        for address in ["HTTPS://ORBITERS.CC/P/ABCDEFGH", "HTTPS://DEV.ORBITERS.CC/P/Z2Z2Z2Z2"] {
            assert_eq!(qr_modules(address).map(|q| q.len()), Some(625), "{address}");
        }
        assert_eq!(qr_modules(&"x".repeat(200)), None);
    }
}

#[test]
fn size_words_never_turn_one_bit_into_a_different_screen() {
    let mut codes = vec![contract::tag(0) ^ 255];
    for id in 0..=255 {
        for mask in SIZE_MASK { codes.push(contract::tag(id) ^ u32::from(mask)); }
    }
    for mask in LOCAL_MASK { codes.push(contract::tag(0) ^ u32::from(mask)); }
    for (i, code) in codes.iter().enumerate() {
        assert!(codes[..i].iter().all(|other| (code ^ other).count_ones() >= 3));
    }
}

#[test]
fn lost_release_is_repaired_by_the_latch_but_silence_is_not_release() {
    let mut p = PlayerOut { holder: Some(1), held: [true, false], holder_ns: 1, ..Default::default() };
    assert_eq!(p.carrier_signal(), (Some(1), 1));
    p.heard(contract::HELD_LEFT, false);
    assert_eq!(p.carrier_signal().0, None);
    assert_eq!(p.held, [false; 2]);
}

#[test]
fn size_and_optical_evidence_leave_in_the_same_values() {
    for sync in [4,8,16] {
        for tag in [None, Some(42)] {
            let mut p = PlayerOut::default();
            p.avatar(true, Some(sync));
            p.wanted.open = true;
            p.wanted.mine = true;
            p.wanted.tag = tag;
            let now = Instant::now();
            assert!(p.wants(now));
            assert_eq!(p.step(now), Some(Send::Clear));
            for size in [0,2,1,3] {
                p.wanted.size = size;
                assert!(p.wants(now));
                let mut next = p.step(now);
                if next == Some(Send::Rest) { next = p.step(now); }
                let Some(Send::Values(0, header)) = next else { panic!("{next:?}") };
                let expected = tag.map(contract::tag).unwrap_or_else(|| contract::tag(0) ^ u32::from(LOCAL_MASK[size as usize]));
                assert_eq!((header[0] >> contract::SIZE_SHIFT) & 3, size);
                assert_eq!(u32::from(header[2]) | (u32::from(header[3]) << 7), expected & 0x3fff);
                assert_eq!(p.step(now), Some(Send::Pointer(0)));
            }
        }
    }
}

#[test]
fn manual_open_from_action_menu_bumps_counter_and_ensure_present_enables_player() {
    let mut p = PlayerOut::default();
    assert!(!p.present && p.manual_open == 0);
    assert!(p.ensure_present(None));
    assert!(p.present && p.sync == 8);
    // Unsolicited Open=true from VRChat Action Menu bumps manual_open.
    assert!(p.heard(contract::OPEN, true));
    assert!(p.wanted.open);
    assert_eq!(p.manual_open, 1);
    // Echo of our own Open=true does NOT bump manual_open again.
    assert!(p.heard(contract::OPEN, true));
    assert_eq!(p.manual_open, 1);
    // Closing and opening manually again bumps manual_open to 2.
    assert!(p.heard(contract::OPEN, false));
    assert!(!p.wanted.open);
    assert!(p.heard(contract::OPEN, true));
    assert_eq!(p.manual_open, 2);
}
