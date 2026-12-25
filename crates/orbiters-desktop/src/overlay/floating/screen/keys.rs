//! The keyboard under the computer's screen: the keys of a real one by their place, so that what is typed is what the person's own keyboard
//! would type there, in the language Windows has for the window typed into ([`labels`]), and shortcuts work. Shift, Ctrl, Alt and Win stay
//! down for the key after them; pressed again, they are let go.

/// A key: its place's code (Windows' scan code), whether it is one of the added ones (the arrows, Delete), and its width in keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub scan: u16,
    pub added: bool,
    pub wide: f32,
}

const fn k(scan: u16) -> Key {
    Key { scan, added: false, wide: 1.0 }
}
const fn wide(scan: u16, wide: f32) -> Key {
    Key { scan, added: false, wide }
}
const fn added(scan: u16, wide: f32) -> Key {
    Key { scan, added: true, wide }
}

pub const ESC: Key = k(0x01);
pub const BACK: Key = k(0x0E);
pub const TAB: Key = wide(0x0F, 1.5);
pub const ENTER: Key = wide(0x1C, 2.25);
pub const CAPS: Key = wide(0x3A, 1.75);
pub const SHIFT: Key = wide(0x2A, 2.0);
pub const CTRL: Key = wide(0x1D, 1.5);
pub const WIN: Key = added(0x5B, 1.25);
pub const ALT: Key = wide(0x38, 1.25);
pub const SPACE: Key = wide(0x39, 6.5);
pub const ALT_GR: Key = added(0x38, 1.5);
pub const UP: Key = added(0x48, 1.0);
pub const DOWN: Key = added(0x50, 1.0);
pub const LEFT: Key = added(0x4B, 1.0);
pub const RIGHT: Key = added(0x4D, 1.0);
pub const DELETE: Key = added(0x53, 1.0);

/// Every row is this many keys wide.
pub const WIDE: f32 = 15.0;
pub const ROWS: [&[Key]; 5] = [
    &[ESC, k(0x29), k(0x02), k(0x03), k(0x04), k(0x05), k(0x06), k(0x07), k(0x08), k(0x09), k(0x0A), k(0x0B), k(0x0C), k(0x0D), BACK],
    &[TAB, k(0x10), k(0x11), k(0x12), k(0x13), k(0x14), k(0x15), k(0x16), k(0x17), k(0x18), k(0x19), k(0x1A), k(0x1B), wide(0x2B, 1.5)],
    &[CAPS, k(0x1E), k(0x1F), k(0x20), k(0x21), k(0x22), k(0x23), k(0x24), k(0x25), k(0x26), k(0x27), k(0x28), ENTER],
    &[SHIFT, k(0x56), k(0x2C), k(0x2D), k(0x2E), k(0x2F), k(0x30), k(0x31), k(0x32), k(0x33), k(0x34), k(0x35), UP, DELETE],
    &[CTRL, WIN, ALT, SPACE, ALT_GR, LEFT, DOWN, RIGHT],
];

/// The keys that wait for another.
pub const HELD: [Key; 5] = [SHIFT, CTRL, ALT, ALT_GR, WIN];

/// How many keys there are.
pub fn count() -> usize {
    ROWS.iter().map(|r| r.len()).sum()
}

pub fn key(i: usize) -> Option<Key> {
    ROWS.iter().flat_map(|r| r.iter()).nth(i).copied()
}

/// Which of [`HELD`] wait for the next key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Waiting(pub [bool; 5]);

impl Waiting {
    pub fn has(&self, key: Key) -> bool {
        HELD.iter().zip(self.0).any(|(k, on)| on && *k == key)
    }

    /// `key` was pressed: what the computer is to be told, in order (a key, down or up).
    pub fn press(&mut self, key: Key) -> Vec<(Key, bool)> {
        if let Some(i) = HELD.iter().position(|k| *k == key) {
            self.0[i] = !self.0[i];
            // Win alone, pressed twice, is Win: the Start menu.
            return if key == WIN && !self.0[i] { vec![(WIN, true), (WIN, false)] } else { Vec::new() };
        }
        let with: Vec<Key> = HELD.iter().zip(self.0).filter(|(_, on)| *on).map(|(k, _)| *k).collect();
        self.0 = [false; 5];
        let down = with.iter().map(|k| (*k, true));
        let up = with.iter().rev().map(|k| (*k, false));
        down.chain([(key, true), (key, false)]).chain(up).collect()
    }
}

/// What each key types now (by [`key`]'s order), empty for those that type nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Labels(pub Vec<String>);

/// A key held repeats after this long, this often.
pub const REPEATS_AFTER: std::time::Duration = std::time::Duration::from_millis(500);
pub const REPEATS_EVERY: std::time::Duration = std::time::Duration::from_millis(60);

#[cfg(windows)]
pub use of_windows::{labels, tell};

#[cfg(windows)]
mod of_windows {
    use super::{Key, Labels, Waiting, ALT_GR, ROWS, SHIFT};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, GetKeyboardLayout, MapVirtualKeyExW, SendInput, ToUnicodeEx, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MAPVK_VSC_TO_VK_EX, VK_CAPITAL, VK_CONTROL, VK_MENU, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

    /// What the keys type in the window that is typed into, with what waits.
    pub fn labels(waiting: &Waiting) -> Labels {
        // SAFETY: plain queries.
        let (layout, caps) = unsafe { (GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None)), GetKeyState(i32::from(VK_CAPITAL.0)) & 1) };
        let mut state = [0u8; 256];
        let mut down = |vk: u16| state[usize::from(vk)] = 0x80;
        if waiting.has(SHIFT) {
            down(VK_SHIFT.0);
        }
        if waiting.has(ALT_GR) {
            down(VK_CONTROL.0);
            down(VK_MENU.0);
        }
        state[usize::from(VK_CAPITAL.0)] = caps as u8;
        let of = |key: &Key| {
            if key.added {
                return String::new();
            }
            let mut typed = [0u16; 8];
            // SAFETY: plain translations into a buffer of ours; the flag (Windows 10 1607) leaves the keyboard's own state, a dead key
            // waiting for its letter, as it is.
            let n = unsafe {
                let vk = MapVirtualKeyExW(u32::from(key.scan), MAPVK_VSC_TO_VK_EX, Some(layout));
                ToUnicodeEx(vk, u32::from(key.scan), &state, &mut typed, 1 << 2, Some(layout))
            };
            // A dead key (an accent waiting for its letter) says so with a negative count, its accent first.
            let n = if n < 0 { 1 } else { (n as usize).min(typed.len()) };
            String::from_utf16_lossy(&typed[..n]).chars().filter(|c| !c.is_control() && !c.is_whitespace()).collect()
        };
        Labels(ROWS.iter().flat_map(|r| r.iter()).map(of).collect())
    }

    pub fn tell(keys: &[(Key, bool)]) {
        let inputs: Vec<INPUT> = keys
            .iter()
            .map(|(key, down)| {
                let mut flags: KEYBD_EVENT_FLAGS = KEYEVENTF_SCANCODE;
                if key.added {
                    flags |= KEYEVENTF_EXTENDEDKEY;
                }
                if !down {
                    flags |= KEYEVENTF_KEYUP;
                }
                INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wScan: key.scan, dwFlags: flags, ..Default::default() } } }
            })
            .collect();
        if !inputs.is_empty() {
            // SAFETY: whole, valid keyboard inputs.
            unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
        }
    }
}

#[cfg(not(windows))]
pub fn labels(_waiting: &Waiting) -> Labels {
    Labels::default()
}

#[cfg(not(windows))]
pub fn tell(_keys: &[(Key, bool)]) {}

/// A US keyboard's, for pictures and tests.
pub fn plain_labels() -> Labels {
    let rows = ["\u{0}`1234567890-=\u{0}", "\u{0}qwertyuiop[]\\", "\u{0}asdfghjkl;'\u{0}", "\u{0}<zxcvbnm,./\u{0}\u{0}", "\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}"];
    Labels(rows.iter().flat_map(|r| r.chars()).map(|c| if c == '\u{0}' { String::new() } else { c.to_string() }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_as_wide_and_every_key_is_there_once() {
        for row in ROWS {
            assert!((row.iter().map(|k| k.wide).sum::<f32>() - WIDE).abs() < 1e-4, "{row:?}");
        }
        let all: Vec<Key> = (0..count()).map(|i| key(i).unwrap()).collect();
        assert!(key(count()).is_none());
        for (i, a) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|b| (a.scan, a.added) != (b.scan, b.added)), "{a:?}");
        }
        assert_eq!(plain_labels().0.len(), count());
    }

    #[test]
    fn what_waits_goes_down_before_the_key_and_up_after_it_once() {
        let c = k(0x2E);
        let mut w = Waiting::default();
        assert_eq!(w.press(CTRL), []);
        assert_eq!(w.press(SHIFT), []);
        assert!(w.has(CTRL) && w.has(SHIFT) && !w.has(ALT));
        assert_eq!(w.press(c), [(SHIFT, true), (CTRL, true), (c, true), (c, false), (CTRL, false), (SHIFT, false)]);
        assert_eq!(w, Waiting::default(), "for one key only");
        assert_eq!(w.press(c), [(c, true), (c, false)]);
        // Pressed again it is let go, with nothing typed; Win pressed twice is Win.
        w.press(ALT);
        assert_eq!(w.press(ALT), []);
        w.press(WIN);
        assert_eq!(w.press(WIN), [(WIN, true), (WIN, false)]);
        assert_eq!(w, Waiting::default());
    }
}
