//! What the apps' interfaces ask of N4N0: the window and the SteamVR overlay over the desktop's link, a phone's
//! screen in its own process.

use crate::status::{N4n0Face, StateAction};
use serde::{Deserialize, Serialize};

/// Which of N4N0's menus asks for the QR code scanner or the friends list (MENU-13): the SteamVR menu, the panels around
/// VRChat's menus, the window's Home, the avatar's screen. `Any`: a sender that does not say (an older one), whose stop
/// ends the scan for every menu as before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuHolder {
    #[default]
    Any,
    Overlay,
    Panels,
    Window,
    Screen,
    /// The window's Home as SteamVR's dashboard tab shows it (batch 1130 P): its own holder, so that the window's Home and
    /// the tab never let go of each other's scanner or friends.
    Dashboard,
}

/// The first identity epoch of a runtime (anonymous, before any account is read). Epochs only grow from it: 0 is never
/// a real epoch, and no default value of a stamp is one either.
pub const FIRST_EPOCH: u64 = 1;

/// Where a person's input was captured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// The window's chat (typed, its cards' Yes and No, its microphone).
    Window,
    /// The SteamVR overlay's Ask page (and the overlay's own microphone).
    Overlay,
    /// The avatar's N4N0 menu, and listens N4N0 starts by itself (the wake word, hands-free).
    Avatar,
    /// A phone's screen.
    Phone,
}

/// What a person's input saw when it was captured, taken by the surface that captured it and carried unchanged to the
/// service (verify2-r21): the Orbiters identity's epoch it was shown (`N4n0Status::account_epoch`), the question N4N0
/// asked that was shown or said to the person at that moment (`None`: none — the input then never answers one), and
/// the surface's own sequence number. The service accepts an input only for the epoch signed in now, and takes it as
/// an answer only to the question it names. An input without a stamp (an older process) is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub epoch: u64,
    #[serde(default)]
    pub question: Option<u64>,
    pub surface: Surface,
    pub seq: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Command {
    /// Page-scoped Ask lifecycle. Enter defaults to Auto (the person asked to talk to N4N0: its Talk, N4N0 chosen among the
    /// conversations); leaving cancels and releases capture. `quiet`: entered without asking to talk (Social opened where
    /// N4N0's conversation was already up): nothing is listened to before the person's own Talk (batch 1228 N3).
    AskPage {
        open: bool,
        #[serde(default)]
        quiet: bool,
    },
    /// First user Talk press takes over this visit; `down` holds/releases the manual sentence. A press carries the
    /// stamp taken when it was pressed: what is heard is answered as of then.
    AskTalk {
        down: bool,
        #[serde(default)]
        stamp: Option<Stamp>,
        /// Let go: which press that ends ([`crate::VoiceStatus::press`], the number its press was stamped with). Another one's
        /// release ends nothing.
        #[serde(default)]
        press: Option<u64>,
    },
    /// Audio output owns this gate until playback drains, so the answer cannot become input.
    AskPlayback { active: bool },
    /// The "Talk with N4N0?" button the wake word put up during a call: pressed (`accept`), N4N0 listens; else it goes.
    WakeOffer {
        accept: bool,
        /// The offer shown (`status::WakeOffer::id`): a late press of an older card answers nothing.
        #[serde(default)]
        id: Option<u64>,
    },
    /// N4N0's assistant switched on or off from a menu (Settings' switch, the overlay's tiles, Home's microphone): off, it stops
    /// at once whatever it was doing (listening, the microphone, an answer under way).
    Assistant { on: bool },
    /// Explicit retry after a microphone/worker failure; rechecks every preflight requirement.
    AskRetry,
    /// Sends N4N0's last failed message again (its turn's number: [`crate::TurnFailure::id`]): one send per press, nothing
    /// for a message that is not waiting any more or before its moment.
    RetryTurn {
        id: u64,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// A surface's Yes or No (the Ask page's, the window chat's card) to what N4N0 asked to do, stamped when it was
    /// pressed with the question it showed: it answers that question only, for the account it was shown to.
    AskAnswer {
        yes: bool,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// A sentence typed in the window or the overlay, stamped when it was sent (see [`Stamp`]).
    Ask {
        text: String,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// The window's or the overlay's Talk button, pressed or let go. A press carries the stamp taken then: the sentence
    /// heard is answered as of the press, however late its recognition ends.
    Talk {
        down: bool,
        #[serde(default)]
        stamp: Option<Stamp>,
        /// Let go: which press that ends ([`crate::VoiceStatus::press`], the number its press was stamped with). Another one's
        /// release ends nothing.
        #[serde(default)]
        press: Option<u64>,
    },
    /// Shows a text on the panel as it is (tries the panel).
    Say {
        text: String,
    },
    HidePanel,
    /// Starts a new conversation (N4N0 forgets the current one): the one the surface showed (`N4n0Status::conversation`),
    /// never one begun since (verify3-r21 M8).
    NewConversation {
        #[serde(default)]
        conversation: Option<u64>,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// A surface shows N4N0's question its stamp names, whole and in view, for the first time: from here on that surface's
    /// answers can name it (verify3-r21 B3).
    Presented {
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    SaveVideo,
    RemoveVideo {
        url: String,
    },
    /// A picture with VRChat's camera after `delay_seconds`.
    Photo {
        delay_seconds: u32,
    },
    CopyText {
        text: String,
    },
    /// Opens a page of the Orbiters website (an approval).
    OpenLink {
        url: String,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// Downloads the speech models.
    InstallVoice,
    /// Stops the speech models' download (the worker removes what it unpacked).
    CancelVoiceInstall,
    /// A 3D picture with VRChat's camera where it stands (recorded, then reconstructed).
    Photo3D,
    /// A 3D picture of `mode` with VRChat's camera where it stands, which is also the mode the menus' one button takes next.
    Photo3DOf {
        mode: orbiters_core::settings::PictureMode,
    },
    /// Calls a friend (a contact id from the calls status).
    Call {
        contact: String,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// Answers the ringing call.
    AnswerCall {
        /// Which call its surface showed (`CallView::number`): another one, or none, and nothing is done.
        #[serde(default)]
        call: Option<u64>,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// Declines the ringing call or hangs up.
    EndCall {
        /// Which call its surface showed (`CallView::number`): another one, or none, and nothing is done.
        #[serde(default)]
        call: Option<u64>,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    MuteCall {
        /// Which call its surface showed (`CallView::number`): another one, or none, and nothing is done.
        #[serde(default)]
        call: Option<u64>,
        #[serde(default)]
        stamp: Option<Stamp>,
        on: bool,
    },
    /// Testing: holds N4N0 in a state (`None`: back to what N4N0 is doing).
    TestFace {
        face: Option<N4n0Face>,
    },
    /// Testing: shows every state in turn, two seconds each.
    TestCycle,
    /// Testing: acts as if VRChat said the owner is away (the sleeping N4N0 and the AFK message).
    TestAfk {
        on: bool,
    },
    /// Testing: acts as if the owner touched N4N0.
    TestTouch,
    /// Shows or hides the bot (`N4N0/Visible`, Show N4N0 in the avatar's Action Menu); from screen version 17 its menu
    /// stays another choice.
    ShowBot {
        on: bool,
        /// The avatar it was asked for (the page's): another one worn by then is left as it is (verify2-r15 S5).
        #[serde(default)]
        avatar: Option<String>,
    },
    /// Testing: the avatar's screen shows the full pictures' diagnostics (contracts `Docs/n4n0-picture.md`, Diagnostics).
    TestPictures {
        on: bool,
    },
    /// The overlay's N4N0 menu opened or closed, and whether a sentence N4N0 hears is what to search for (its search
    /// page is up). Calling it up makes N4N0 listen.
    MenuState {
        open: bool,
        dictation: bool,
        /// Its keyboard shows: the computer's keyboard types there.
        #[serde(default)]
        keyboard: bool,
        /// The person called N4N0's menu itself up. Its other pages (YouTube's search from a tile) are open for the keyboard
        /// alone: nobody who opens them asked to be listened to.
        #[serde(default)]
        called: bool,
    },
    /// The SteamVR button for N4N0's menu while the avatar has N4N0's screen: opens the screen, or closes it.
    ToggleScreen,
    /// A 3D picture after `seconds` (N4N0's menu's timer).
    #[serde(rename = "photo_3d_in")]
    Photo3DIn {
        seconds: u32,
    },
    /// The 3D picture whose timer counts is called off (its button pressed again).
    #[serde(rename = "photo_3d_cancel")]
    Photo3DCancel,
    /// A 3D picture after `seconds` from when VRChat's camera is ready: pressed again while it waits, it is called off.
    #[serde(rename = "photo_3d_when_camera")]
    Photo3DWhenCamera {
        seconds: u32,
    },
    /// N4N0's light as N4N0's menu set it (its Light page): `N4N0/Light/On`, its colour and level.
    Light {
        on: bool,
        color: u8,
        level: f32,
    },
    /// The avatar's saved states: save, apply, the default, rename, delete, what one puts back. `avatar`: another avatar's
    /// states than the worn one's (the window's States page: its default, names, options and deletes only).
    States {
        action: StateAction,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        avatar: Option<String>,
    },
    /// Tracking smoothing as N4N0's menu set it (its Tracking page): on or off, each kind's time constant in
    /// milliseconds (headset, controllers, trackers).
    Tracking {
        on: bool,
        ms: [u16; 3],
    },
    /// A feature suggestion for Orbiters from N4N0's menu (`voice`: some of it was said to N4N0).
    Suggest {
        text: String,
        voice: bool,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// N4N0 listens to the next sentence for the menu (Suggest features' Talk).
    Dictate,
    /// Opens a video on the computer (the world's, from the Music page).
    Watch {
        link: String,
    },
    /// A copied link dropped in the world as a card, which the avatar's screen shows (contracts `Docs/n4n0.md`, Link card).
    Drop {
        link: String,
        title: String,
        /// The thumbnail's key (the video id).
        video: Option<String>,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// The overlay's hand player: what it plays, where, how (a press, or where the video is now).
    Player {
        #[serde(flatten)]
        order: crate::hand::PlayerOrder,
    },
    /// The link card out in the world taken back (as when its time is up): from N4N0's menu, the overlay or the window.
    TakeBack,
    /// Orbiters' VRChat account invites the player to this previous instance (`wrld_…:<instance>`; N4N0's menu, More,
    /// Previous instances): its answer is the status' `invite`.
    InviteMe {
        location: String,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// The QR code scanner reads VRChat's stream camera (`on`: its page opened, Scan again) or no longer (its page closed):
    /// what it does is the status' `qr`.
    Qr {
        on: bool,
        /// The menu asking: the scanner runs while any menu holds it, so one menu's stop never ends another's scan.
        #[serde(default)]
        holder: MenuHolder,
    },
    /// The overlay's N4N0 menu opened History: the 3D captures listed again (the status' `captures`).
    Captures,
    /// The overlay's Share to … opened (`on`) or closed: the VRChat friends read again (the status' `friends`), or
    /// forgotten.
    Friends {
        on: bool,
        /// The menu asking: the friends are kept while any menu holds them.
        #[serde(default)]
        holder: MenuHolder,
    },
    /// A 3D capture shared from the overlay's menu: how it goes comes in its row of the status' `captures`.
    ShareCapture {
        share: orbiters_n4n0_core::captures::ShareAsk,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// World feedback the overlay's menu asked (read a world's, like, label, comment): what the app knows comes in the
    /// status' `feedback`.
    Feedback {
        ask: orbiters_n4n0_core::feedback::FeedbackAsk,
        #[serde(default)]
        stamp: Option<Stamp>,
    },
    /// A controller's trigger pulled or let go (the SteamVR overlay reads it): on a screen of version 7 it presses where
    /// that hand's index finger points.
    Trigger {
        right: bool,
        down: bool,
    },
    /// Each hand's touchpad and thumbstick as the SteamVR overlay read them (contracts `Docs/n4n0-input.md`), paced by
    /// [`crate::input::Pacer`]: the avatar's N4N0 input parameters follow them.
    Input {
        pads: crate::input::Pads,
    },
}

impl Command {
    /// The stamp of a command that acts for the person: it is sent, or acts on an account, or answers or asks N4N0. Every
    /// command is told here which it is (a new one does not compile until it is): `None` is one that only concerns this
    /// computer and what it shows, whoever is signed in.
    pub fn stamp_mut(&mut self) -> Option<&mut Option<Stamp>> {
        match self {
            Command::AskTalk { down: true, stamp, .. }
            | Command::Talk { down: true, stamp, .. }
            | Command::RetryTurn { stamp, .. }
            | Command::AskAnswer { stamp, .. }
            | Command::Ask { stamp, .. }
            | Command::NewConversation { stamp, .. }
            | Command::Presented { stamp }
            | Command::OpenLink { stamp, .. }
            | Command::Call { stamp, .. }
            | Command::AnswerCall { stamp, .. }
            | Command::EndCall { stamp, .. }
            | Command::MuteCall { stamp, .. }
            | Command::Suggest { stamp, .. }
            | Command::Drop { stamp, .. }
            | Command::InviteMe { stamp, .. }
            | Command::ShareCapture { stamp, .. }
            | Command::Feedback { stamp, .. } => Some(stamp),
            // Letting go: of the press it names (which was stamped).
            Command::AskTalk { down: false, .. } | Command::Talk { down: false, .. } => None,
            // This computer's, its settings', the worn avatar's or the menus' own.
            Command::AskPage { .. }
            | Command::AskPlayback { .. }
            | Command::WakeOffer { .. }
            | Command::Assistant { .. }
            | Command::AskRetry
            | Command::Say { .. }
            | Command::HidePanel
            | Command::Player { .. }
            | Command::SaveVideo
            | Command::RemoveVideo { .. }
            | Command::Photo { .. }
            | Command::CopyText { .. }
            | Command::InstallVoice
            | Command::CancelVoiceInstall
            | Command::Photo3D
            | Command::Photo3DOf { .. }
            | Command::TestFace { .. }
            | Command::TestCycle
            | Command::TestAfk { .. }
            | Command::TestTouch
            | Command::ShowBot { .. }
            | Command::TestPictures { .. }
            | Command::MenuState { .. }
            | Command::ToggleScreen
            | Command::Photo3DIn { .. }
            | Command::Photo3DCancel
            | Command::Photo3DWhenCamera { .. }
            | Command::Light { .. }
            | Command::States { .. }
            | Command::Tracking { .. }
            | Command::Dictate
            | Command::Watch { .. }
            | Command::TakeBack
            | Command::Qr { .. }
            | Command::Captures
            | Command::Friends { .. }
            | Command::Trigger { .. }
            | Command::Input { .. } => None,
        }
    }

    /// The same command, stamped `stamp` when it acts for the person and its surface did not stamp it itself.
    pub fn stamped(mut self, stamp: Stamp) -> Self {
        if let Some(own) = self.stamp_mut() {
            own.get_or_insert(stamp);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window and the overlay send these to the service as JSON: their shape stays what it was in the desktop.
    #[test]
    fn commands_keep_their_json() {
        let json = |c: &Command| serde_json::to_string(c).unwrap();
        assert_eq!(json(&Command::Talk { down: false, stamp: None, press: None }), r#"{"kind":"talk","down":false,"stamp":null,"press":null}"#);
        assert_eq!(json(&Command::Photo3DIn { seconds: 3 }), r#"{"kind":"photo_3d_in","seconds":3}"#);
        assert_eq!(json(&Command::Photo3D), r#"{"kind":"photo3_d"}"#);
        assert_eq!(json(&Command::TestFace { face: Some(N4n0Face::Happy) }), r#"{"kind":"test_face","face":"happy"}"#);
        assert_eq!(
            json(&Command::States { action: StateAction::Save { name: None, size: true, pose: false, default: false }, avatar: None }),
            r#"{"kind":"states","action":{"do":"save","name":null,"size":true,"pose":false,"default":false}}"#
        );
        let back: Command = serde_json::from_str(r#"{"kind":"drop","link":"https://x.y/","title":"t","video":null}"#).unwrap();
        assert_eq!(back, Command::Drop { link: "https://x.y/".into(), title: "t".into(), video: None, stamp: None });
        // Another avatar's states: the avatar named; the worn one's read as before.
        let other = Command::States { action: StateAction::Delete { id: "s1".into() }, avatar: Some("avtr_b".into()) };
        assert_eq!(json(&other), r#"{"kind":"states","action":{"do":"delete","id":"s1"},"avatar":"avtr_b"}"#);
        let worn: Command = serde_json::from_str(r#"{"kind":"states","action":{"do":"delete","id":"s1"}}"#).unwrap();
        assert_eq!(worn, Command::States { action: StateAction::Delete { id: "s1".into() }, avatar: None });
        assert_eq!(json(&Command::TakeBack), r#"{"kind":"take_back"}"#);
        assert_eq!(json(&Command::InviteMe { location: "wrld_a:1".into(), stamp: None }), r#"{"kind":"invite_me","location":"wrld_a:1","stamp":null}"#);
        // What had no fields before still reads.
        assert_eq!(serde_json::from_str::<Command>(r#"{"kind":"new_conversation"}"#).unwrap(), Command::NewConversation { conversation: None, stamp: None });
        assert_eq!(serde_json::from_str::<Command>(r#"{"kind":"answer_call"}"#).unwrap(), Command::AnswerCall { call: None, stamp: None });
        assert_eq!(json(&Command::Qr { on: true, holder: MenuHolder::Overlay }), r#"{"kind":"qr","on":true,"holder":"overlay"}"#);
        assert_eq!(json(&Command::Friends { on: false, holder: MenuHolder::Window }), r#"{"kind":"friends","on":false,"holder":"window"}"#);
        // An older sender's command, without a holder.
        let old: Command = serde_json::from_str(r#"{"kind":"qr","on":true}"#).unwrap();
        assert_eq!(old, Command::Qr { on: true, holder: MenuHolder::Any });
        let share = Command::ShareCapture {
            share: orbiters_n4n0_core::captures::ShareAsk {
                key: "C:/s/a".into(),
                public: false,
                recipients: vec![orbiters_n4n0_core::captures::Friend { id: "usr_a".into(), name: "A".into() }],
                acknowledge_explicit: false,
            },
            stamp: None,
        };
        let back: Command = serde_json::from_str(&json(&share)).unwrap();
        assert_eq!(back, share);
    }
}
