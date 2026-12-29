//! The hand player, its owner's side: what the person plays on it, said to the avatar (`N4N0/Player/*`, the memory
//! blocks of [`crate::player`]) and to Orbiters' sync service ([`crate::player_sync`]) for the people around.
//!
//! The video itself plays in the overlay's process (its own Media Foundation player over the in-world screen): it says
//! what plays with [`PlayerOrder`]s, and reads back the status' [`HandStatus`] (viewers, the hands holding the screen).

use crate::player_sync::{self, OwnerLink, PlayState, ViewerLink};
use crate::runtime::Shared;
use crate::NoticeKind;
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// What the overlay asks of the hand player.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "order", rename_all = "snake_case")]
pub enum PlayerOrder {
    /// Plays `video` (a YouTube id) on the hand player: the screen opens on the avatar, the broadcast starts.
    Play {
        video: String,
        title: String,
        /// Local identity of a Mac window play. Never part of the shared PlayState.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window_session: Option<u64>,
    },
    /// Where the video is now (on every change: play, pause, seek, rate, an ad, and every few seconds while it plays).
    State {
        pos_s: f64,
        playing: bool,
        #[serde(default = "one")]
        rate: f64,
        #[serde(default)]
        ad: bool,
        #[serde(default)]
        live: bool,
    },
    /// Mode B (`mine`: the owner's own picture, everyone sees what the owner sees) or mode A (each one's own player).
    Mode { mine: bool },
    /// The screen's width: an index of the contract's `WIDTHS`.
    Size { size: u8 },
    /// The next of the designs the avatar carries of it (nothing on an avatar with one, or none).
    NextDesign,
    /// Linear-light average encoded as RGB, 0..127. Never sent to the broadcast service.
    Light { rgb: [u8; 3] },
    /// Closes the hand player: the screen goes, the broadcast ends.
    Close,
    /// Follows broadcast `id` as a viewer (`None`: none): the overlay saw its screen near and plays its video in time.
    Watch { id: Option<String> },
}

fn one() -> f64 {
    1.0
}

/// The hand player as the menus show it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HandStatus {
    #[serde(default)]
    pub window_session: Option<u64>,
    pub video: String,
    pub title: String,
    pub mine: bool,
    pub size: u8,
    /// People watching through Orbiters (the broadcaster sees only this count).
    pub viewers: u32,
    /// The broadcast is live on the sync service (signed in, in an instance, connected).
    pub shared: bool,
    /// Why it is not shared, when it is not (signed out, no instance, the service unreachable).
    pub alone: Option<String>,
    /// A hand holds the screen (left, right), the hands are crossed: the overlay tracks the screen while held.
    pub held: [bool; 2],
    pub crossed: bool,
    pub holder: Option<u8>,
    pub carrier_ns: u64,
    /// The broadcast's tag on the screen's card: how the overlay tells this screen from others' around.
    pub tag: Option<u8>,
}

/// How often the instance's broadcasts are listed while someone here could watch one.
pub(crate) const AROUND_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

/// A broadcast in the instance (not ours): the overlay looks for its screen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Nearby {
    pub id: String,
    pub tag: u8,
    pub by: Option<String>,
    pub video: String,
    pub title: String,
    /// The owner's own video is on its screen (mode B): there is something to play over it.
    pub mine: bool,
}

/// The broadcast followed, as its owner said it last.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Watching {
    pub id: String,
    pub state: Option<PlayState>,
    /// The service's clock minus this computer's (ms), once known: positions are reckoned in the service's clock.
    pub offset_ms: Option<i64>,
    pub owner_here: bool,
    pub connected: bool,
    /// The broadcast is over: the overlay stops it.
    pub gone: bool,
}

/// The hand players around, for the overlay.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Around {
    pub nearby: Vec<Nearby>,
    pub watching: Option<Watching>,
}

/// The instance's broadcasts and the one followed.
#[derive(Default)]
pub(crate) struct HandViewer {
    nearby: Vec<Nearby>,
    instance: Option<String>,
    link: Option<(String, ViewerLink)>,
}

impl HandViewer {
    pub(crate) fn status(&self) -> Option<Around> {
        if self.nearby.is_empty() && self.link.is_none() {
            return None;
        }
        let watching = self.link.as_ref().map(|(id, link)| {
            let now = link.now();
            Watching { id: id.clone(), state: now.state, offset_ms: now.offset_ms, owner_here: now.owner_here, connected: now.connected, gone: now.gone.is_some() }
        });
        Some(Around { nearby: self.nearby.clone(), watching })
    }

    /// Nothing around any more (signed out, out of an instance or of VR, the setting off); whether something was.
    fn clear(&mut self) -> bool {
        let had = !self.nearby.is_empty() || self.link.is_some();
        self.nearby.clear();
        self.link = None;
        self.instance = None;
        had
    }

    /// The instance's broadcasts as listed in `instance`, ours (`own`) left out; whether what the overlay sees changed.
    fn listed(&mut self, instance: &str, listed: Vec<player_sync::Listed>, own: Option<&str>) -> bool {
        let nearby: Vec<Nearby> = listed
            .into_iter()
            .filter(|l| Some(l.id.as_str()) != own)
            .map(|l| Nearby { mine: l.mode.as_deref() != Some("world"), id: l.id, tag: l.tag, by: l.by, video: l.video, title: l.title.unwrap_or_default() })
            .collect();
        let before = (self.nearby.clone(), self.link.as_ref().map(|(id, _)| id.clone()));
        if self.instance.as_deref() != Some(instance) {
            self.link = None;
            self.instance = Some(instance.to_string());
        }
        // The one followed ended, or is gone from the list: it is left.
        if self.link.as_ref().is_some_and(|(id, link)| link.now().gone.is_some() || !nearby.iter().any(|n| &n.id == id)) {
            self.link = None;
        }
        self.nearby = nearby;
        before != (self.nearby.clone(), self.link.as_ref().map(|(id, _)| id.clone()))
    }
}

/// The owner's broadcast and what plays.
#[derive(Default)]
pub(crate) struct HandOwner {
    pub(crate) playing: Option<HandStatus>,
    state: Option<PlayState>,
    link: Option<Broadcast>,
    /// A broadcast is being created (once at a time).
    creating: bool,
}

/// The owner's broadcast on the sync service.
struct Broadcast {
    instance: String,
    id: String,
    tag: u8,
    qr: Option<Vec<bool>>,
    link: OwnerLink,
}

impl HandOwner {
    /// What the avatar's player is told, again after VRChat loaded the avatar anew (it forgot what was set).
    pub(crate) fn wanted(&self, wanted: &mut crate::player::Wanted) {
        let Some(p) = &self.playing else { return };
        wanted.open = true;
        wanted.mine = p.mine;
        wanted.size = p.size;
        wanted.tag = self.link.as_ref().map(|b| b.tag);
        wanted.qr = self.link.as_ref().and_then(|b| b.qr.clone());
    }

    /// Stops what plays: its socket says `end` (which ends the broadcast); its id, for a `DELETE` too.
    pub(crate) fn stop(&mut self) -> Option<String> {
        self.playing = None;
        self.state = None;
        self.link.take().map(|b| {
            b.link.end();
            b.id
        })
    }

    pub(crate) fn status(&self, held: [bool; 2], crossed: bool) -> Option<HandStatus> {
        let mut s = self.playing.clone()?;
        if let Some(b) = &self.link {
            let now = b.link.now();
            s.viewers = now.viewers;
            s.shared = now.connected;
            s.tag = Some(b.tag);
        }
        s.held = held;
        s.crossed = crossed;
        Some(s)
    }
}

fn mode(mine: bool) -> String {
    if mine { "mine" } else { "world" }.to_string()
}

impl crate::runtime::N4n0 {
    /// An order of the overlay's hand player.
    pub(crate) fn player_order(self: &Shared, order: PlayerOrder) {
        match order {
            PlayerOrder::Play { video, title, window_session } => {
                let ended = {
                    let mut rt = self.n4n0.locked();
                    if !rt.player_present {
                        drop(rt);
                        self.notify(NoticeKind::Info, tr("Hand player: needs N4N0 on your avatar"));
                        return;
                    }
                    let mine = rt.hand.playing.as_ref().is_none_or(|p| p.mine);
                    let size = rt.hand.playing.as_ref().map_or(0, |p| p.size);
                    rt.hand.playing = Some(HandStatus { window_session, video: video.clone(), title: title.clone(), mine, size, ..Default::default() });
                    rt.hand.state = Some(PlayState { seq: 0, video: video.clone(), title: title.clone(), pos_s: 0.0, rate: 1.0, playing: true, ad: false, live: false, mode: mode(mine), size_m: orbiters_contracts::n4n0::player::WIDTHS.get(size as usize).copied(), at_ms: 0 });
                    rt.screen.player.wanted.open = true;
                    rt.screen.player.wanted.mine = mine;
                    rt.screen.player.wanted.size = size;
                    rt.wake();
                    // Another instance than the broadcast's: it ends, a new one starts here.
                    let here = self.host.world().instance_hash();
                    let elsewhere = rt.hand.link.as_ref().is_some_and(|b| Some(&b.instance) != here.as_ref());
                    if elsewhere {
                        rt.screen.player.wanted.tag = None;
                        rt.screen.player.wanted.qr = None;
                        rt.hand.link.take()
                    } else { None }
                };
                if let Some(b) = ended {
                    b.link.end();
                    self.player_end_later(b.id);
                }
                self.player_share();
            }
            PlayerOrder::State { pos_s, playing, rate, ad, live } => {
                let mut rt = self.n4n0.locked();
                let Some(state) = rt.hand.state.as_mut() else { return };
                (state.pos_s, state.playing, state.rate, state.ad, state.live) = (pos_s, playing, rate, ad, live);
                let state = state.clone();
                if !playing {
                    rt.screen.player.light([0; 3], std::time::Instant::now());
                    rt.wake();
                }
                if let Some(b) = &rt.hand.link {
                    b.link.state(state);
                }
            }
            PlayerOrder::Mode { mine } => {
                let mut rt = self.n4n0.locked();
                rt.screen.player.wanted.mine = mine;
                if let Some(p) = rt.hand.playing.as_mut() {
                    p.mine = mine;
                }
                if let Some(state) = rt.hand.state.as_mut() {
                    state.mode = mode(mine);
                    let state = state.clone();
                    if let Some(b) = &rt.hand.link {
                        b.link.state(state);
                    }
                }
                rt.wake();
                drop(rt);
                self.publish();
            }
            PlayerOrder::Size { size } => {
                let size = size.min(orbiters_contracts::n4n0::player::WIDTHS.len().saturating_sub(1) as u8);
                let mut rt = self.n4n0.locked();
                rt.screen.player.wanted.size = size;
                if let Some(p) = rt.hand.playing.as_mut() {
                    p.size = size;
                }
                if let Some(state) = rt.hand.state.as_mut() {
                    state.size_m = orbiters_contracts::n4n0::player::WIDTHS.get(size as usize).copied();
                    let state = state.clone();
                    if let Some(b) = &rt.hand.link {
                        b.link.state(state);
                    }
                }
                rt.wake();
                drop(rt);
                self.publish();
            }
            PlayerOrder::Light { rgb } => {
                let mut rt = self.n4n0.locked();
                if rt.screen.player.light(rgb, std::time::Instant::now()) {
                    rt.wake();
                }
            }
            PlayerOrder::NextDesign => {
                let mut rt = self.n4n0.locked();
                rt.screen.player.next_design();
                rt.wake();
            }
            PlayerOrder::Close => self.player_close(),
            PlayerOrder::Watch { id } => self.player_watch(id),
        }
    }

    /// Lists the instance's broadcasts, while someone could watch one here (in VR in VRChat, signed in, in an instance, the
    /// setting on); clears them otherwise. Called every [`AROUND_EVERY`] by a thread of its own.
    pub(crate) fn player_look_around(self: &Shared) {
        let on = self.with_settings(|s| s.n4n0.enabled && s.n4n0.watch_around);
        let scene = self.host.scene();
        let instance = self.host.world().instance_hash();
        let account = self.host.account();
        let (Some(instance), Some((api, token)), true) = (instance, account, on && scene.vrchat && scene.steamvr) else {
            if self.n4n0.locked().around.clear() {
                self.publish();
            }
            return;
        };
        let listed = {
            let later = self.later();
            let Some(_fence) = later.fence() else { return };
            player_sync::list(&api, &token, &instance)
        };
        let listed = match listed {
            Ok(listed) => listed,
            Err(e) => {
                eprintln!("[hand player] the instance's players were not listed: {e:#}"); // i18n: not shown (log)
                return;
            }
        };
        let changed = {
            let mut rt = self.n4n0.locked();
            let own = rt.hand.link.as_ref().map(|b| b.id.clone());
            rt.around.listed(&instance, listed, own.as_deref())
        };
        if changed {
            self.publish();
        }
    }

    /// Follows broadcast `id` (one listed here), or none.
    fn player_watch(self: &Shared, id: Option<String>) {
        let instance = {
            let mut rt = self.n4n0.locked();
            if rt.around.link.as_ref().map(|(i, _)| i) == id.as_ref() {
                return;
            }
            rt.around.link = None;
            let known = id.as_ref().is_some_and(|id| rt.around.nearby.iter().any(|n| &n.id == id));
            rt.around.instance.clone().filter(|_| known)
        };
        let (Some(id), Some(instance), Some((api, token))) = (id, instance, self.host.account()) else {
            self.publish();
            return;
        };
        let changed: Arc<dyn Fn() + Send + Sync> = {
            let me = Arc::downgrade(self);
            Arc::new(move || {
                if let Some(me) = me.upgrade() {
                    me.publish();
                }
            })
        };
        let link = ViewerLink::start(player_sync::live_url(&api, &id, false, Some(&instance)), token, format!("Orbiters-N4N0/{}", orbiters_core::app_version()), changed);
        self.n4n0.locked().around.link = Some((id, link));
        self.publish();
    }

    /// The hand player closed (by the person, or the avatar changed): the screen goes and the broadcast ends.
    pub(crate) fn player_close(self: &Shared) {
        let ended = {
            let mut rt = self.n4n0.locked();
            rt.screen.player.wanted.open = false;
            // Opened next from the Action Menu, with nothing playing here, it shows the world's video, not a code for nothing (batch 1292).
            rt.screen.player.wanted.mine = false;
            rt.screen.player.wanted.tag = None;
            rt.screen.player.wanted.qr = None;
            rt.wake();
            rt.hand.stop()
        };
        if let Some(id) = ended {
            self.player_end_later(id);
        }
        self.publish();
    }

    /// `DELETE` for broadcast `id`, after the socket's `end` (best effort: either ends it).
    fn player_end_later(self: &Shared, id: String) {
        let later = self.later();
        std::thread::spawn(move || {
            let Some(n) = later.fence() else { return };
            if let Some((api, token)) = n.account() {
                player_sync::end(&api, &token, &id);
            }
        });
    }

    /// Starts the broadcast for what plays, when it can (a member signed in, in an instance), on a thread.
    fn player_share(self: &Shared) {
        let instance = self.host.world().instance_hash();
        let signed = self.host.account().is_some();
        {
            let mut rt = self.n4n0.locked();
            let alone = match (signed, &instance) {
                (false, _) => Some(tr("Sign in to Orbiters so that people around can watch with you.").to_string()),
                (true, None) => Some(tr("People around can watch with you once you are in an instance.").to_string()),
                _ => None,
            };
            if let Some(p) = rt.hand.playing.as_mut() {
                p.alone = alone.clone();
            }
            if alone.is_some() || rt.hand.creating {
                drop(rt);
                self.publish();
                return;
            }
            if let (Some(b), Some(state)) = (&rt.hand.link, &rt.hand.state) {
                // The broadcast goes on: the new video is said on it.
                b.link.state(state.clone());
                drop(rt);
                self.publish();
                return;
            }
            rt.hand.creating = true;
        }
        let Some(instance) = instance else { return };
        let later = self.later();
        std::thread::spawn(move || {
            let Some(n) = later.fence() else { return };
            n.player_create(&instance);
        });
    }

    /// The thread of [`Self::player_share`]: creates the broadcast and opens its socket.
    fn player_create(self: &Shared, instance: &str) {
        let account = self.host.account();
        let state = self.n4n0.locked().hand.state.clone();
        let made = match (account, state) {
            (Some((api, token)), Some(state)) => player_sync::create(&api, &token, instance, &state).map(|c| (api, token, c, state)),
            _ => {
                self.n4n0.locked().hand.creating = false;
                return;
            }
        };
        let mut rt = self.n4n0.locked();
        rt.hand.creating = false;
        match made {
            Ok((api, token, created, _)) if rt.hand.playing.is_some() => {
                let changed: Arc<dyn Fn() + Send + Sync> = {
                    let me = Arc::downgrade(self);
                    Arc::new(move || {
                        if let Some(me) = me.upgrade() {
                            me.player_link_changed();
                        }
                    })
                };
                let link = OwnerLink::start(player_sync::live_url(&api, &created.id, true, None), token, format!("Orbiters-N4N0/{}", orbiters_core::app_version()), changed);
                if let Some(state) = rt.hand.state.clone() {
                    link.state(state);
                }
                let qr = crate::player::qr_modules(&created.qr);
                rt.screen.player.wanted.tag = Some(created.tag);
                rt.screen.player.wanted.qr = qr.clone();
                if let Some(p) = rt.hand.playing.as_mut() {
                    p.alone = None;
                }
                rt.hand.link = Some(Broadcast { instance: instance.to_string(), id: created.id, tag: created.tag, qr, link });
                rt.wake();
            }
            // Closed while it was being created: it ends at once.
            Ok((api, token, created, _)) => {
                drop(rt);
                player_sync::end(&api, &token, &created.id);
                return;
            }
            Err(e) => {
                eprintln!("[hand player] the broadcast was not created: {e:#}"); // i18n: not shown (log)
                if let Some(p) = rt.hand.playing.as_mut() {
                    p.alone = Some(tr("People around cannot watch with you now: Orbiters cannot be reached.").to_string());
                }
            }
        }
        drop(rt);
        self.publish();
    }

    /// The socket's state changed: the count goes to the menus; a broadcast gone on the service's side (restarted,
    /// expired) is created again while the video plays.
    fn player_link_changed(self: &Shared) {
        let gone = {
            let mut rt = self.n4n0.locked();
            let gone = rt.hand.link.as_ref().is_some_and(|b| b.link.now().gone.is_some());
            if gone {
                rt.hand.link = None;
                rt.screen.player.wanted.tag = None;
                rt.screen.player.wanted.qr = None;
            }
            gone && rt.hand.playing.is_some()
        };
        if gone {
            self.player_share();
        } else {
            self.publish();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(id: &str, tag: u8, mode: &str) -> player_sync::Listed {
        player_sync::Listed { id: id.into(), code: "ABCDEFGH".into(), tag, by: Some("Someone".into()), video: "aqz-KE-bpKQ".into(), title: None, playing: true, mode: Some(mode.into()) }
    }

    #[test]
    fn the_instance_s_players_leave_ours_out_and_say_what_shows_on_their_screens() {
        let mut around = HandViewer::default();
        assert!(around.listed("inst", vec![listed("p_1", 3, "mine"), listed("p_me", 4, "mine"), listed("p_2", 5, "world")], Some("p_me")));
        let a = around.status().unwrap();
        assert_eq!(a.nearby.iter().map(|n| (n.id.as_str(), n.tag, n.mine)).collect::<Vec<_>>(), [("p_1", 3, true), ("p_2", 5, false)]);
        assert!(!around.listed("inst", vec![listed("p_1", 3, "mine"), listed("p_2", 5, "world")], Some("p_me")), "the same list changes nothing");
        assert!(around.clear());
        assert_eq!(around.status(), None);
    }

    #[test]
    fn orders_read_as_the_overlay_writes_them() {
        let play: PlayerOrder = serde_json::from_str(r#"{"order":"play","video":"aqz-KE-bpKQ","title":"Big Buck Bunny"}"#).unwrap();
        assert_eq!(play, PlayerOrder::Play { window_session: None, video: "aqz-KE-bpKQ".into(), title: "Big Buck Bunny".into() });
        let state: PlayerOrder = serde_json::from_str(r#"{"order":"state","pos_s":12.5,"playing":false}"#).unwrap();
        assert_eq!(state, PlayerOrder::State { pos_s: 12.5, playing: false, rate: 1.0, ad: false, live: false });
        let back = serde_json::to_string(&PlayerOrder::Size { size: 2 }).unwrap();
        assert_eq!(serde_json::from_str::<PlayerOrder>(&back).unwrap(), PlayerOrder::Size { size: 2 });
    }
}
