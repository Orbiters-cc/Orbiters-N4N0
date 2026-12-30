//! What the hand player says of itself to N4N0 ([`PlayerOrder`]): the video it plays, and where it is on every change
//! (a start, a pause, a seek, a wait for data, a new rate) and every few seconds while it plays, so the people around
//! (the sync service) and the avatar's screen follow it.

use orbiters_n4n0::hand::PlayerOrder;
use orbiters_video::stream::StreamState;
use std::time::{Duration, Instant};

/// While it plays, where it is goes again this often (viewers who joined in between have it from `hello` already: this
/// only bounds the error of a clock that drifts).
pub const REFRESH: Duration = Duration::from_secs(5);
/// A position this far from where the last said one would be now is a seek (or a stall), and is said.
pub const JUMP_S: f64 = 1.0;

/// What was said last.
#[derive(Default)]
pub struct Said {
    window_session: Option<u64>,
    video: Option<String>,
    /// The last state said: playing, position, rate, when.
    last: Option<(bool, f64, f64, Instant)>,
}

impl Said {
    /// Which playing the window shows, for the panels beside it: another one of the same video is said again.
    #[cfg(any(windows, target_os = "macos"))]
    pub fn window(&mut self, session: u64) {
        if self.window_session != Some(session) {
            self.video = None;
            self.window_session = Some(session);
        }
    }

    /// What to say now, for `video_id` in `state`.
    pub fn orders(&mut self, video_id: &str, title: &str, state: &StreamState, now: Instant) -> Vec<PlayerOrder> {
        let mut out = Vec::new();
        if self.video.as_deref() != Some(video_id) {
            self.video = Some(video_id.to_string());
            self.last = None;
            out.push(PlayerOrder::Play { window_session: self.window_session, video: video_id.to_string(), title: title.to_string() });
        }
        // Nothing to say of a stream not open yet: the service has 0 s, paused-or-starting, from Play.
        if !state.ready {
            return out;
        }
        let moving = state.playing && !state.paused && !state.buffering && !state.seeking && !state.ended;
        let rate = if state.rate > 0.0 { state.rate } else { 1.0 };
        let due = match self.last {
            None => true,
            Some((playing, pos, said_rate, at)) => {
                let expected = if playing { pos + said_rate * now.saturating_duration_since(at).as_secs_f64() } else { pos };
                playing != moving
                    || (said_rate - rate).abs() > 1e-6
                    || (state.position_s - expected).abs() > JUMP_S
                    || (moving && now.saturating_duration_since(at) >= REFRESH)
            }
        };
        if due {
            self.last = Some((moving, state.position_s, rate, now));
            out.push(PlayerOrder::State { pos_s: state.position_s, playing: moving, rate, ad: false, live: state.live });
        }
        out
    }

    /// The player closed: said once, and the next video starts anew.
    pub fn close(&mut self) -> Option<PlayerOrder> {
        self.last = None;
        self.video.take().map(|_| PlayerOrder::Close)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pos: f64, playing: bool) -> StreamState {
        StreamState { ready: true, playing, paused: !playing, position_s: pos, rate: 1.0, ..Default::default() }
    }

    #[test]
    fn a_start_a_pause_a_seek_and_the_refresh_are_said_and_nothing_else() {
        let t = Instant::now();
        let mut said = Said::default();
        let first = said.orders("aqz-KE-bpKQ", "Big Buck Bunny", &StreamState::default(), t);
        assert_eq!(first, vec![PlayerOrder::Play { window_session: None, video: "aqz-KE-bpKQ".into(), title: "Big Buck Bunny".into() }]);
        // Opened: where it is.
        let open = said.orders("aqz-KE-bpKQ", "", &at(0.0, true), t + Duration::from_secs(1));
        assert!(matches!(open.as_slice(), [PlayerOrder::State { playing: true, .. }]), "{open:?}");
        // Playing on as reckoned: nothing.
        assert!(said.orders("aqz-KE-bpKQ", "", &at(2.0, true), t + Duration::from_secs(3)).is_empty());
        // A pause.
        let pause = said.orders("aqz-KE-bpKQ", "", &at(2.5, false), t + Duration::from_millis(3500));
        assert!(matches!(pause.as_slice(), [PlayerOrder::State { playing: false, .. }]), "{pause:?}");
        assert!(said.orders("aqz-KE-bpKQ", "", &at(2.5, false), t + Duration::from_secs(20)).is_empty(), "paused: no refresh");
        // Playing again, then a seek.
        assert_eq!(said.orders("aqz-KE-bpKQ", "", &at(2.5, true), t + Duration::from_secs(21)).len(), 1);
        let seek = said.orders("aqz-KE-bpKQ", "", &at(120.0, true), t + Duration::from_secs(22));
        assert!(matches!(seek.as_slice(), [PlayerOrder::State { pos_s, .. }] if *pos_s == 120.0), "{seek:?}");
        // The refresh while it plays.
        assert!(said.orders("aqz-KE-bpKQ", "", &at(124.0, true), t + Duration::from_secs(26)).is_empty());
        assert_eq!(said.orders("aqz-KE-bpKQ", "", &at(125.0, true), t + Duration::from_secs(27)).len(), 1);
        // Waiting for data stops the clock for the viewers.
        let waiting = StreamState { buffering: true, ..at(125.2, true) };
        assert!(matches!(said.orders("aqz-KE-bpKQ", "", &waiting, t + Duration::from_millis(27200)).as_slice(), [PlayerOrder::State { playing: false, .. }]));
        // Another video: Play again; the close, once.
        assert!(matches!(said.orders("YE7VzlLtp-4", "", &StreamState::default(), t + Duration::from_secs(30)).as_slice(), [PlayerOrder::Play { .. }]));
        assert_eq!(said.close(), Some(PlayerOrder::Close));
        assert_eq!(said.close(), None);
    }
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn replaying_the_same_video_changes_the_panel_session() {
    let mut said = Said::default();
    for session in [1, 2] {
        said.window(session);
        let orders = said.orders("aqz-KE-bpKQ", "", &StreamState::default(), Instant::now());
        assert!(matches!(orders.as_slice(), [PlayerOrder::Play { window_session: Some(id), .. }] if *id == session));
    }
}
