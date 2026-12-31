//! Hit-testing and plain-language captions for every panel action.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::overlay::orbit::zones::{self, Ring, Zone};
#[allow(unused_imports)]
use super::look::Tiles as _;
#[allow(unused_imports)]
use egui::epaint::{Mesh, RectShape, Vertex, WHITE_UV};
#[allow(unused_imports)]
use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2};
#[allow(unused_imports)]
use crate::state::VideoMic;
use orbiters_core::settings::{MenuLook, OrbitLayout, OrbitSettings, VrMotion};
#[allow(unused_imports)]
use orbiters_i18n::{mark, tr, tr_ctx, tr_latin};
#[allow(unused_imports)]
use orbiters_n4n0_core::menu::{PhotoMode, Target};
#[allow(unused_imports)]
use orbiters_ui::theme::{self, weight};
#[allow(unused_imports)]
use orbiters_ui::{icons, widgets};
#[allow(unused_imports)]
use std::path::PathBuf;

/// What is on the item at `p` (panel units): its index. The small close button lies on top of what it sits on.
pub fn hit(items: &[Item], p: Pos2) -> Option<usize> {
    items.iter().enumerate().rev().find(|(_, i)| i.rect.contains(p)).map(|(i, _)| i)
}

/// What the caption says of what is pointed at, in words for someone who has never seen any of this: a title and what it does.
pub fn caption(action: Action, facts: &Facts) -> Option<(String, String)> {
    if let Some(said) = settings_caption(action).or_else(|| tracking_caption(action)).or_else(|| space_sheet::caption(action)).or_else(|| booster_caption(action)).or_else(|| translate_caption(action, facts.desktop)).or_else(|| camera_cluster::caption(action, facts)) {
        return Some(said);
    }
    let (a, b): (String, String) = match action {
        // Said above.
        Action::Settings => return None,
        // Each says all of it itself.
        Action::Before(_) => return None,
        Action::PictureTimerSet(_) | Action::PictureLengthSet(_) | Action::CameraMore | Action::CameraToolsOn(_) | Action::CameraDrag => return None,
        Action::ShareTo(_) => (tr(share_sheet::SHARE_TO).into(), tr(share_sheet::SHARE_TO_WHY).into()),
        Action::SharePublic(_) => (tr(share_sheet::SHARE_PUBLICLY).into(), tr(share_sheet::SHARE_PUBLICLY_WHY).into()),
        Action::ShareWaitCancel(..) => (tr(share_sheet::CANCEL).into(), tr("It waits for its 3D view: press to call it off, nothing is sent.").into()),
        // Its question says it already.
        Action::ShareHere(_) | Action::ShareHereYes(_) | Action::ShareHereClose(_) => return share_here::caption(action, facts.share_here.as_ref()),
        Action::ShareSee(_) => (tr(share_sheet::SEE).into(), tr(share_sheet::SEE_WHY).into()),
        Action::ShareMake(_, make) => (tr(share_sheet::make_words(make)).into(), tr(share_sheet::make_why(make)).into()),
        Action::ShareConfirm(_) | Action::ShareCancelConfirm | Action::ShareDismiss(_) | Action::ShareHereNo | Action::ChooserPerson(_) | Action::ChooserPage(_) | Action::ChooserSend(_) | Action::ChooserClose | Action::ChooserRetry => return None,
        Action::Peek => (tr("Hide Orbiters").into(), tr("Reach VRChat's own menus. Nothing here closes.").into()),
        Action::Worlds => (tr("Worlds in 3D").into(), tr("Search any world. See the ones captured in 3D.").into()),
        Action::Picture(mode) if facts.no_kit => (
            if mode == PhotoMode::People { tr("3D picture of people") } else { tr("3D picture of this world") }.into(),
            tr(KIT_NEEDED).into(),
        ),
        Action::AddKit => (tr(ADD_N4N0_TO_MY_AVATAR).into(), tr(ADD_N4N0_OPENS).into()),
        Action::ConnectVrchat => (tr("Connect VRChat").into(), tr("Opens Orbiters on the computer at Settings, VRChat account: your invites then come from your own account.").into()),
        Action::Picture(_) if facts.picture_wait.is_some() => (if facts.digits && facts.sheet.is_none() { tr("Press 6 to call it off") } else { tr("Press to call it off") }.into(), tr("Or open VRChat's camera: it then starts by itself.").into()),
        Action::Picture(mode) => {
            if let Some(s) = facts.countdown {
                countdown_words(s, facts.picture_mode.or(Some(mode)))
            } else if facts.picture_flying {
                flying_words(facts.picture_mode.or(Some(mode)))
            } else if mode == PhotoMode::People {
                (tr("3D picture of people").into(), tr("Keeps those around you in 3D: look around them afterwards.").into())
            } else {
                (tr("3D picture of this world").into(), tr("Keeps this place in 3D, without you in it, to see again afterwards.").into())
            }
        }
        Action::Invite(group, visit) => {
            let place = facts.worlds_visited.get(group);
            let location = place.and_then(|v| if visit == 0 { Some(v.location.as_str()) } else { v.earlier.get(visit - 1).map(|e| e.0.as_str()) });
            let when = place.and_then(|v| if visit == 0 { None } else { v.earlier.get(visit - 1).map(|e| e.1.clone()) });
            // This very one was asked: how that goes, and what to do when it did not go (batch 1201 A).
            match facts.invite_chip.as_ref().filter(|(at, _)| Some(at.as_str()) == location).map(|(_, state)| *state) {
                Some(InviteChip::Asking) => (tr("Sending your invite…").into(), tr("VRChat is asked now: it shows in your notifications once sent.").into()),
                Some(state @ (InviteChip::Sent | InviteChip::Failed)) => {
                    let title = if state == InviteChip::Sent { tr("Invite sent") } else { tr("Invite not sent") };
                    (title.into(), facts.invite_said.clone().unwrap_or_default())
                }
                None => (tr("Invite me").into(), when.map_or_else(|| tr("An invite to the instance you were last in here.").to_string(), |w| tr!("To the instance you were in {when}.", when = w))),
            }
        }
        Action::Favorite(group) => match facts.worlds_visited.get(group).map(|v| &v.star) {
            Some(VisitStar::On(list)) => (tr!("In your favorites: {list}", list = list), tr("Press to take it out of your VRChat favorites.").into()),
            Some(VisitStar::Off) => (tr("Add to your VRChat favorites").into(), tr("Press to choose which of your VRChat favorite lists it goes in.").into()),
            Some(VisitStar::Unknown(Some(why))) => (tr("Favorites").into(), tr!("Your favorites could not be read: {why}", why = why)),
            Some(VisitStar::Busy) => (tr("Favorites").into(), tr("Asking VRChat…").into()),
            _ => (tr("Favorites").into(), tr("Reading your favorites…").into()),
        },
        Action::FavoriteList(n) => match facts.favorite_lists.get(n) {
            Some(list) if list.full() => (list.name.clone(), tr("This list is full: make room in it in VRChat first.").into()),
            Some(list) => (list.name.clone(), tr!("Puts this world in your favorite list {list}.", list = list.name)),
            None => (tr("Favorites").into(), String::new()),
        },
        Action::FavoriteRemove => (tr("Remove from favorites").into(), tr("Takes this world out of your VRChat favorites.").into()),
        Action::FavoriteAway => (tr("Favorites").into(), tr("Press to close this list.").into()),
        Action::WorldInfo(group) => (
            facts.worlds_visited.get(group).map_or_else(|| tr("A world").to_string(), |v| v.name.clone()),
            tr("Its page: comments, labels, pictures, who made it.").into(),
        ),
        // The app playing alone (Enzo, 2026-11-16), where apps have a volume of their own.
        Action::Volume(up) if !facts.music_app.is_empty() => {
            (if up { tr("Louder") } else { tr("Quieter") }.into(), tr!("Only {app}'s volume: other sounds stay as they are.", app = facts.music_app))
        }
        Action::Mute if !facts.music_app.is_empty() => (tr("Mute").into(), tr!("Only {app}'s sound, on or off.", app = facts.music_app)),
        Action::VolumeBar if !facts.music_app.is_empty() => (tr("Volume").into(), tr!("Only {app}'s volume: other sounds stay as they are.", app = facts.music_app)),
        Action::VolumeBar => (tr("Volume").into(), tr("Your computer's volume.").into()),
        Action::Volume(up) => (if up { tr("Louder") } else { tr("Quieter") }.into(), tr("Your computer's volume.").into()),
        Action::Mute => (tr("Mute").into(), tr("Your computer's sound, on or off.").into()),
        Action::Pictures if facts.no_camera() => (tr(MEDIA).into(), tr("Your pictures and 3D captures.").into()),
        Action::Pictures => (tr(MEDIA).into(), tr("Take a 3D picture, record a scene, see your captures.").into()),
        Action::All => (tr("All tools").into(), tr("Everything Orbiters can do from here.").into()),
        Action::ArrangeTools => (tr(crate::arrange_map::ARRANGE).into(), tr(super::super::arrange_tools::WHY).into()),
        Action::Arranging(does) => (does.words().into(), tr(match does {
            ArrangeDo::Look => mark("Colors, glass and corners of the menus. Back leads here again."),
            ArrangeDo::Undo => mark("Take the last change back."),
            ArrangeDo::Done => mark("Keep it, and go back to All tools."),
        }).into()),
        Action::WidgetWorld(n) => (facts.widgets.as_ref()?.worlds.get(n as usize)?.name.clone(), tr("Its pictures, its instances, and the way there.").into()),
        Action::WidgetRun(id) => (facts.widgets.as_ref()?.flows.iter().find(|f| f.id == id)?.name.clone(), tr("Run this automation now.").into()),
        Action::WidgetAvatar(n) => (facts.widgets.as_ref()?.avatars.get(n as usize)?.name.clone(), tr("Put this avatar on.").into()),
        Action::WidgetState(n) => (facts.widgets.as_ref()?.states.get(n as usize)?.1.clone(), tr("Put the avatar back as it was saved.").into()),
        Action::Launcher => (tr("Home").into(), tr("Start VRChat, see your friends, and set up your headset.").into()),
        Action::PictureTimer => timer_words(facts.timer),
        Action::PictureLength => (
            tr!("3D pictures of {seconds} s", seconds = length_seconds(facts.length)),
            tr!("Press for {seconds} s. Longer flies around more, and takes longer to make.", seconds = length_seconds(next_length(facts.length))),
        ),
        Action::Record => (tr("Manual 3D pic").into(), tr("Walk around with VRChat's camera; Orbiters makes a 3D picture of what it saw.").into()),
        Action::StopRecording => (tr("Stop recording").into(), tr("Orbiters then turns it into a 3D scene.").into()),
        Action::CameraVideo if facts.camera.other_video(false).is_some() => (tr("Record video").into(), facts.camera.other_video(false).unwrap_or_default().into()),
        Action::CameraFirstPerson => match (facts.camera.other_video(true), facts.camera.video_of(true)) {
            (Some(why), _) => (tr("Record 1st person video").into(), why.into()),
            // The microphone is said here: under this small button only the time has room.
            (_, crate::state::VideoRecState::Recording) => (if facts.camera.video_mic() { format!("{} · {}", tr("Stop video"), tr("Mic on")) } else { tr("Stop video").into() }, tr("Saves your video to your Videos folder.").into()),
            (_, crate::state::VideoRecState::Starting) => (tr("Starting…").into(), tr("Preparing video recording.").into()),
            (_, crate::state::VideoRecState::Stopping) => (tr("Stopping…").into(), tr("Saving your video.").into()),
            (_, crate::state::VideoRecState::Idle) => {
                let (title, words) = caption(Action::RecordView, &Facts { corner: Default::default(), ..facts.clone() })?;
                (facts.camera.mic.map_or(title.clone(), |mic| format!("{title} · {}", mic.says())), words)
            }
        },
        Action::CameraVideo => match facts.camera.video_state {
            crate::state::VideoRecState::Recording if facts.camera.video_switched_stream => {
                (tr("Stop video").into(), tr("Orbiters turned on VRChat's camera stream for this recording.").into())
            }
            crate::state::VideoRecState::Recording if facts.camera.video_window_mode => {
                (tr("Stop video").into(), tr("Recording VRChat's window. Press to save.").into())
            }
            crate::state::VideoRecState::Recording => (tr("Stop video").into(), tr("Saves your video to your Videos folder.").into()),
            crate::state::VideoRecState::Starting if facts.camera.video_switched_stream => {
                (tr("Starting…").into(), tr("Turning on VRChat's camera stream for this recording.").into())
            }
            crate::state::VideoRecState::Starting => (tr("Starting…").into(), tr("Preparing video recording.").into()),
            crate::state::VideoRecState::Stopping => (tr("Stopping…").into(), tr("Saving your video.").into()),
            crate::state::VideoRecState::Idle if facts.desktop && facts.sheet.is_some() => {
                (tr("Record video").into(), tr("Records VRChat's camera, or its window when the camera is closed.").into())
            }
            crate::state::VideoRecState::Idle => (tr("Record video").into(), tr("Record a quick MP4 video from VRChat's camera.").into()),
        },
        Action::CameraFraming => {
            if let Some(ratio) = facts.camera.framing.ratio_label() {
                (tr!("Framing · {ratio}", ratio = ratio), tr("Preview a social media or film crop over the camera viewfinder.").into())
            } else {
                (tr(framing_picker::FRAMING).into(), tr("Preview a social media or film crop over the camera viewfinder.").into())
            }
        }
        Action::FramingSet(guide) => match guide.ratio_label() {
            Some(ratio) => (tr!("Guide {ratio}", ratio = ratio), tr("Shows this crop guide over the camera viewfinder.").into()),
            None => (tr("No guide").into(), tr("Hides the framing guide over the camera viewfinder.").into()),
        },
        Action::FramingCropToggle => (
            tr(framing_picker::CROP_VIDEO).into(),
            if facts.camera.crop_to_guide {
                tr("On: recorded videos are cropped to the active guide.").into()
            } else {
                tr("Off: the guide is only a preview and videos keep the full frame.").into()
            },
        ),
        Action::CameraQr if facts.camera.qr_takes_a_picture() => (tr("Take a picture of the code").into(), tr("Takes one with VRChat's camera and reads it. Orbiters looks for two minutes, or until a code is read.").into()),
        Action::CameraQr if facts.camera.qr != CameraQr::Off => (tr("Stop looking for a code").into(), tr("The camera goes back to being only a camera.").into()),
        Action::CameraQr if facts.camera.qr_by_pictures => (tr("QR code").into(), tr("Point the camera at a code, or take a picture of it: that one goes to the Recycle Bin after.").into()),
        // On the desktop nothing covers the camera: a code's page opens in the browser (L-desk-camera).
        Action::CameraQr if facts.desktop => (tr("QR code").into(), tr("Point VRChat's camera at a code: its page opens in your browser.").into()),
        Action::CameraQr => (tr("QR code").into(), tr("Point VRChat's camera at a code: its page opens right above the camera.").into()),
        Action::CameraLinks if facts.camera.links.busy() || matches!(facts.camera.links, CameraLinks::Found(_)) => (tr("Put the links away").into(), tr("The camera goes back to being only a camera.").into()),
        Action::CameraLinks => (tr("Read a link").into(), tr("Point VRChat's camera at a written link, then press: the links it reads are listed to open one.").into()),
        Action::CameraLinkOpen(i) => match links_picker::links(facts).get(i) {
            Some(link) if facts.desktop => (link.shown().to_string(), tr!("Opens {address} in your browser.", address = link.url.as_str())),
            Some(link) => (link.shown().to_string(), tr!("Opens {address} above the camera.", address = link.url.as_str())),
            None => return None,
        },
        Action::CameraPictureKeep => (tr(links_picker::KEEP).into(), tr("It stays where VRChat saved it.").into()),
        Action::CameraLinksClose => (tr("Close").into(), tr("Puts the links away.").into()),
        Action::DemoAvatar if facts.camera.demo.is_none() => (tr(WEAR_THE_DEMO_AVATAR).into(), tr(DEMO_NOT_NOW).into()),
        Action::DemoAvatar => (tr(WEAR_THE_DEMO_AVATAR).into(), tr("A public avatar with the capture kit, to take 3D pictures now. Change back in VRChat's menu.").into()),
        Action::CameraLineUp if facts.camera.line_up == LineUp::On => (tr("Done").into(), tr("Orbiters keeps this place for this avatar, wherever the camera opens next.").into()),
        Action::CameraLineUpReset => (tr("Reset").into(), tr("Forgets your lining up for this avatar: the tools go back to where Orbiters measured VRChat's camera.").into()),
        Action::CameraLineUp if facts.camera.reposition.is_some() => (tr("Line up by hand").into(), tr("Move these tools onto VRChat's camera yourself. Kept for this avatar.").into()),
        Action::CameraLineUp => (tr("Line up with VRChat's camera").into(), tr("If these tools sit off VRChat's camera, put them on it once. Kept for this avatar.").into()),
        Action::CameraDismiss => (tr("Close").into(), tr("Hides these tools until VRChat's camera opens again.").into()),
        Action::CameraReposition if facts.camera.reposition == Some(crate::overlay::orbit::camera_reposition::Shown::NoMarks) => no_marks_words(),
        Action::CameraReposition if !crate::overlay::orbit::camera_reposition::MEASURES => (tr("Reposition").into(), tr(camera_cluster::REPOSITION_NEEDS_UPDATE).into()),
        Action::CameraReposition => (tr("Reposition").into(), tr("Look at the camera and press: a pattern flashes on it, and these tools are put exactly on VRChat's camera.").into()),
        Action::WebOpen => (tr("Open in browser").into(), tr("This page in your computer's browser.").into()),
        Action::WebClose => (tr("Close the page").into(), tr("The camera stays as it is.").into()),
        Action::WebPage => (tr("The page").into(), tr("Press to click. Hold and slide to scroll, or use your stick.").into()),
        Action::WebRetry => (tr("Try again").into(), tr("Opens this page again over the camera.").into()),
        Action::Page(Target::Instances) => (tr("Instances").into(), tr("Where you were lately. Go back with an invite.").into()),
        Action::Page(Target::History) => (tr("Your captures").into(), tr("Your 3D pictures and scenes: see them, share them.").into()),
        Action::Page(Target::YouTube) if facts.before.is_some() => ("YouTube".into(), tr(before_draw::FIND_A_VIDEO).into()),
        Action::Page(Target::YouTube) => ("YouTube".into(), tr("Find a video, and put its link in the world's video player.").into()),
        Action::Page(Target::Call) if facts.calls_soon => (tr!("{tool} · Coming soon", tool = tr_ctx("voice call", "Call")), tr(CALLS_SOON_WHY).into()),
        // A friend's conversation, the friend not among those Orbiters can ring (greyed out there): why.
        Action::Page(Target::Call) if facts.sheet == Some(Sheet::Social) && facts.social.call_no.is_some() => {
            (tr_ctx("voice call", "Call").into(), facts.social.call_no.clone().unwrap_or_default())
        }
        Action::Page(Target::Call) => (tr_ctx("voice call", "Call").into(), tr("Talk with a friend, wherever they are in VRChat.").into()),
        Action::Page(Target::Music) => (tr("Now playing").into(), tr("What your computer plays, and its volume.").into()),
        Action::Page(Target::Light) => (tr_ctx("lamp", "Light").into(), tr("N4N0 as a light that follows you.").into()),
        Action::Page(Target::States) => (tr("Avatar state").into(), tr("Your avatar's saved states and carried pose.").into()),
        Action::Page(Target::Tracking) if facts.mac_headset => (tr(crate::vr_space::TITLE).into(), tr("Around the wheel, the Quick Menu, or on your wrist").into()),
        Action::Page(Target::Tracking) => (tr(crate::vr_space::TITLE).into(), tr("Smooth tracking, and moving your space with your hands.").into()),
        Action::Page(Target::WorldFeedback) => (tr("World feedback").into(), tr("Like this world, label it, comment on it.").into()),
        Action::Page(Target::Qr) => (tr("QR code").into(), tr("Open a link shown in the world, through VRChat's camera.").into()),
        Action::Page(Target::Suggest) => (tr("Suggest").into(), tr("Tell the Orbiters team what you would like.").into()),
        Action::Page(_) => return None,
        Action::Set(_) | Action::Booster | Action::Closing | Action::Translate => return None,
        Action::Set(Pick::Space(SpacePick::Ask(crate::vr_space::Ask::WalkBack))) => {
            let metres = facts.walk_left?;
            (tr("Back to my place").into(), orbiters_i18n::tr!("Fast walk left you about {metres} m from where you really stand.", metres = metres))
        }
        Action::FastWalk => (tr("Fast walk").into(), if let Some(words) = facts.fast_walk_lesser.filter(|_| facts.fast_walk) { format!("{} {}", tr(words), tr("Press to turn it off.")) } else if facts.fast_walk { tr("On: you walk faster. Press to turn it off.").into() } else { tr("Walk faster than VRChat lets you.").to_string() }),
        Action::PlayPause => match &facts.music {
            Some((title, playing)) => (title.clone(), if *playing { tr("Playing on your computer. Press to pause.").into() } else { tr("Paused on your computer. Press to play.").to_string() }),
            None => (tr("Nothing playing").into(), tr("What your computer plays shows here.").into()),
        },
        Action::Previous => (tr_ctx("track", "Previous").into(), tr("The previous track on your computer.").into()),
        Action::Next => (tr_ctx("track", "Next").into(), tr("The next track on your computer.").into()),
        Action::TalkToggle => match facts.talk {
            TalkNow::Listening(_) if facts.talk_auto => (tr("Listening").into(), tr("It stops by itself when you do.").into()),
            TalkNow::Listening(_) => (tr("Listening").into(), tr("Press when you are done.").into()),
            TalkNow::Waiting => (tr("Listening for you").into(), tr("Just talk. Press to talk with the button instead.").into()),
            TalkNow::GettingReady(why) => (tr("Getting ready").into(), tr(why).into()),
            TalkNow::Silent => (tr("N4N0 hears nothing").into(), tr!("From {microphone}. Speak, or choose another.", microphone = facts.talk_mic)),
            TalkNow::Unheard => (tr("Nothing was heard").into(), tr("Press to talk again, or choose another microphone.").into()),
            TalkNow::SignIn => (tr("Sign in to Orbiters").into(), tr("Your browser opens on your computer.").into()),
            TalkNow::Failed => (tr("Try again").into(), tr("The microphone stopped: press to listen again.").into()),
            TalkNow::AssistantOff => (tr("Turn the assistant on").into(), tr("N4N0 listens and answers again.").into()),
            TalkNow::Loading => (tr("Heard you").into(), tr("Its speech recognition is loading: your words are kept.").into()),
            _ => (tr("Talk to N4N0").into(), tr("Press, speak, and press again.").into()),
        },
        Action::NewConversation => (tr("New conversation").into(), tr("N4N0 starts over.").into()),
        Action::RetryTurn => (facts.talk_retry.as_ref().map(|(_, l, _)| l.clone()).unwrap_or_default(), tr("Sends your last message again, once.").into()),
        Action::AskAnswer(true) => (tr("Yes, do it").into(), tr("N4N0 does what it asked, this once.").into()),
        Action::AskAnswer(false) => (tr("No, leave it").into(), tr("Nothing is done.").into()),
        Action::TalkCard(i, j) => match facts.talk_refs.get(i).and_then(|r| r.get(j)).and_then(|c| talk_card_act(c, facts)) {
            // An invite asked from this card: how it goes, and what to do when it did not (batch 1201 A).
            Some(_) if matches!(facts.talk_refs.get(i).and_then(|r| r.get(j)), Some(orbiters_n4n0::cited::Cited::Instance { location, .. }) if facts.invite_chip.as_ref().is_some_and(|(at, _)| at == location)) => {
                match facts.invite_chip.as_ref().map(|(_, state)| *state) {
                    Some(InviteChip::Asking) => (tr("Sending your invite…").into(), tr("VRChat is asked now: it shows in your notifications once sent.").into()),
                    Some(InviteChip::Sent) => (tr("Invite sent").into(), facts.invite_said.clone().unwrap_or_default()),
                    _ => (tr("Invite not sent").into(), facts.invite_said.clone().unwrap_or_default()),
                }
            }
            Some((label, _, true)) => (label.into(), tr("Done for the account on show, as its own page does it.").into()),
            Some((label, _, false)) => (label.into(), tr("Not from here now: sign in to VRChat in Orbiters, or open Worlds in 3D.").into()),
            None => (String::new(), String::new()),
        },
        Action::TalkActions if facts.talk_actions => (tr("Conversation").into(), tr("Back to what was said.").into()),
        Action::TalkActions => (tr("What N4N0 did").into(), tr("Every action N4N0 took or asked about, and how it went.").into()),
        Action::HideView => (tr("Hide 3D").into(), tr("The capture around you goes.").into()),
        Action::Tile(n, act) => {
            let title = facts.recent.get(n).map(|r| r.title.clone()).unwrap_or_default();
            let says = match act {
                TileAct::Around => tr("Shows it around you, as if you stood there."),
                TileAct::Small => tr("Shows it small before you: grip it to take it, its hand's stick zooms."),
                TileAct::Share => tr("Choose friends who see this 3D picture."),
                TileAct::Hide => tr("The 3D picture showing goes."),
                TileAct::Make(make) => return Some((format!("{} · {}", tr(share_sheet::make_words(make)), title), tr(share_sheet::make_why(make)).into())),
            };
            (format!("{} · {}", tile_act_words(act, facts), title), says.into())
        }
        Action::SmallView(true) => (tr_ctx("view", "Small").into(), tr("Before you: grip it to take it, its hand's stick zooms.").into()),
        Action::SmallView(false) => (tr("Around you").into(), tr("Stand in it again.").into()),
        Action::Capture(n) => {
            let recent = facts.recent.get(n)?;
            let says = match recent.kind {
                RecentKind::Capture if facts.desktop => tr("Press to see it in 3D, here on the sheet."),
                RecentKind::Capture => tr("Press to see it in 3D around you."),
                RecentKind::NoView if facts.desktop && making(facts, n).is_some() => tr("Its 3D is being made. Press to see how far it is."),
                RecentKind::NoView if facts.desktop => tr("It has no 3D yet. The Orbiters window can make it."),
                RecentKind::NoView if making(facts, n).is_some() => tr("Its 3D is being made. The buttons on it change when, or stop it."),
                RecentKind::NoView => tr("It has no 3D yet. The buttons on it make it."),
                RecentKind::Picture => tr("Press to see it large."),
                RecentKind::Video => tr("Press to play it here."),
            };
            (recent.title.clone(), says.into())
        }
        Action::Filter(GalleryFilter::All) => (tr("Everything").into(), tr("VRChat's pictures and your 3D captures together.").into()),
        Action::Filter(GalleryFilter::Captures) => (tr("Only 3D").into(), tr("Only your 3D pictures and recordings.").into()),
        Action::ClipToggle => (clip_play_words(facts).into(), tr("Pressing the picture plays and pauses it too.").into()),
        Action::ClipSeek => (tr("Move in the video").into(), tr("Press or drag along it.").into()),
        Action::ClipVolume => (tr("Volume").into(), tr("Only this video's sound: other sounds stay as they are.").into()),
        Action::PictureBack => (tr("Back").into(), tr("To the gallery.").into()),
        Action::PictureStep(after) => (if after { tr("Next picture") } else { tr("Previous picture") }.into(), tr("Pictures only: captures show in 3D.").into()),
        Action::Timeline => (tr("Move in what plays").into(), tr("Press or drag along it.").into()),
        Action::ScrollBar => (tr("Scroll").into(), tr("Hold and move it.").into()),
        Action::Video(i) => (facts.videos.get(i).map_or(String::new(), |v| v.title.clone()), tr("Press to copy its link, for the world's video player.").into()),
        Action::VideoDrop(_) if facts.drop_why != DropWhy::Can => (tr("Drop in world").into(), facts.drop_why.says().into()),
        Action::VideoDrop(_) => (tr("Drop in world").into(), tr("Puts a card with the link in front of you, for anyone to grab.").into()),
        Action::VideoPlay(_) => (tr("Play on hand player").into(), facts.player_why.says().into()),
        Action::ResultsBack => (tr("Search again").into(), tr("Back to the search, to change what you looked for.").into()),
        Action::KeepPoseToggle => (
            tr("Keep my pose").into(),
            if facts.keep_pose {
                tr("On: keeps your sitting or laying pose when you switch avatars.").into()
            } else {
                tr("Off: press to keep your sitting or laying pose when you switch avatars.").into()
            },
        ),
        Action::VideoHistory | Action::HistoryCopy(_) | Action::HistoryDrop(_) | Action::HistoryPlay(_) => return history_sheet::caption(action, facts),
        Action::AvatarGun | Action::AvatarGunPick(_) | Action::AvatarGunRetry => return avatar_gun_sheet::caption(action, facts),
        Action::PublicAvatars | Action::PublicAvatarPick(_) | Action::PublicAvatarField | Action::PublicAvatarPlatform | Action::PublicAvatarRank | Action::PublicAvatarWithin | Action::PublicAvatarSort | Action::PublicAvatarMaker | Action::PublicAvatarMakerClear | Action::PublicAvatarEquip | Action::PublicAvatarUndo
        | Action::PublicAvatarFavorites | Action::PublicAvatarFavorite(_) | Action::PublicAvatarFavoritePage(_) | Action::PublicAvatarFavoritesRefresh => return public_avatars_sheet::caption(action, facts),
        // A key, a list's buttons: their words say it.
        Action::PublicAvatarMore(_) | Action::PublicAvatarRetry | Action::PublicAvatarKey(_) | Action::PublicAvatarBackspace | Action::PublicAvatarClear | Action::PublicAvatarDone => return None,
        // The keys of Social's page say nothing: the field shows what they type.
        Action::SocialType(_) | Action::SocialBackspace | Action::SocialKeysAway => return None,
        Action::SocialDeselect | Action::SocialCopy | Action::SocialReason(_) | Action::SocialInclude | Action::SocialReportSend | Action::SocialReportCancel => return None,
        Action::SocialSelect(_) | Action::SocialReport => return social_sheet::caption(action, facts),
        Action::Social
        | Action::SocialOpen(_)
        | Action::SocialPick(_)
        | Action::SocialWorld(..)
        | Action::SocialBoop
        | Action::SocialInvite
        | Action::SocialRequest
        | Action::SocialWrite
        | Action::SocialFind
        | Action::SocialFindClear
        | Action::SocialSend
        | Action::SocialMic
        | Action::SocialAttach
        | Action::SocialDetach
        | Action::SocialInstances(_)
        | Action::SocialWith(_)
        | Action::SocialHeatmapToggle
        | Action::SocialHeatmapPeriod(_)
        | Action::SocialWithN4n0
        | Action::SocialPlayIntentSet
        | Action::SocialPlayIntentStop
        | Action::SocialPlayIntentDismiss(_) => return social_sheet::caption(if let Action::SocialOpen(key) = action { Action::SocialPick(key) } else { action }, facts),
        Action::Talk if facts.n4n0 && facts.assistant_off => (tr("Ask N4N0").into(), tr("Its assistant is off: open it to turn it back on.").into()),
        Action::Talk if facts.n4n0 => (tr("Ask N4N0").into(), tr("Your assistant in VRChat: talk to it, and see all it said.").into()),
        Action::AssistantSwitch if !facts.assistant_off => (tr("Assistant on").into(), tr("Press to turn it off: N4N0 stops listening and answering.").into()),
        Action::AssistantSwitch => (tr("Assistant off").into(), tr("Press to turn it on: N4N0 listens and answers again.").into()),
        Action::Talk => (tr("Ask N4N0").into(), tr("Turn N4N0 on in Orbiters first.").into()),
        Action::ServiceStatus => (
            tr("VRChat servers").into(),
            match &facts.corner.incident {
                Some(incident) => format!("{} · {incident}", facts.corner.service.says()),
                None => tr!("{state}, as status.vrchat.com says. Press for its graphs, services and incidents.", state = facts.corner.service.says()),
            },
        ),
        Action::Footprint => (
            "Orbiters - N4N0".into(),
            tr("Its share of this computer's processor and graphics card, all its processes together. Press for its memory too.").into(),
        ),
        Action::StatusPage | Action::StatusRetry => return status_sheet::caption(action),
        Action::FootprintView(view) => (footprint_sheet::tab_label(view).into(), tr(footprint_sheet::tab_why(view)).into()),
        Action::FootprintOff(off) => (off.label().into(), off.says().into()),
        Action::VideoMic => match facts.camera.mic.or(facts.corner.record.and_then(|r| r.mic)) {
            Some(mic @ VideoMic::Missing) => (mic.says().into(), tr("Your microphone is not heard. The video goes on with VRChat's sound.").into()),
            Some(mic @ VideoMic::On) => (mic.says().into(), tr("Your voice is recorded in your videos, as a sound track of its own. Press to turn it off.").into()),
            _ => (VideoMic::Off.says().into(), tr("Your voice is not recorded in your videos. Press to turn it on.").into()),
        },
        Action::RecordView if facts.corner.record.is_some_and(|r| r.recording) => (
            tr("Stop recording").into(),
            tr!("Recording · {time}", time = clock(facts.corner.record.map_or(0, |r| r.seconds) as u32)),
        ),
        Action::RecordView if facts.desktop => (tr("Record 1st person video").into(), tr("What you see in VRChat, as a video. Press again to stop.").into()),
        Action::RecordView => (tr("Record 1st person video").into(), tr("What you see in the headset, as a video. Press again to stop.").into()),
        Action::Problem
        | Action::ProblemWhat(_)
        | Action::ProblemField
        | Action::ProblemMic
        | Action::ProblemPicture
        | Action::ProblemSend
        | Action::ProblemAgain
        | Action::ProblemType(_)
        | Action::ProblemBackspace
        | Action::ProblemKeysAway => return problem_sheet::caption(action, facts),
        Action::FreeSpace
        | Action::FreeSpaceTab(_)
        | Action::FreeSpaceSelectAll
        | Action::FreeSpaceSelectNone
        | Action::FreeSpaceToggleRow(_)
        | Action::FreeSpaceToggleCaptures
        | Action::FreeSpaceAge(_)
        | Action::FreeSpaceToggleCapture(_)
        | Action::FreeSpaceClean
        | Action::FreeSpaceMovePick(_)
        | Action::FreeSpaceMoveGo => return free_space_sheet::caption(action, facts),
        Action::QuitCancel => return None,
        Action::Update => {
            let offer = facts.update.as_ref()?;
            (offer.label.into(), offer.tip.clone())
        }
        Action::QuitStage(stage) => quit_expand::stage_caption(stage, facts),
        Action::QuitAll if quit_expand::expanded(facts) && quit_expand::chosen(facts).any() => {
            (tr_ctx("tile", "Press again").into(), quit_expand::armed_line(facts))
        }
        Action::QuitAll => (tr("Quit everything").into(), corner_tile_line(action, facts).unwrap_or_default()),
        Action::SeeInApp => (tr("Open in Orbiters").into(), tr("Opens it in Orbiters' own 3D viewer, on your computer.").into()),
        Action::ShareOpened => (tr("Share").into(), tr("Choose friends who see this 3D picture.").into()),
        Action::FullView => (if facts.view_full { tr("Back to its frame") } else { tr("Full screen") }.into(), tr("The 3D view fills the whole sheet, or comes back to its frame.").into()),
        Action::Back => (tr("Back").into(), tr("To the last screen.").into()),
        Action::MicFor(_) => (tr("Your microphones").into(), tr("What the one you press is for.").into()),
        Action::MicPick(_) => (tr("Your microphones").into(), match facts.mic_use {
            MicUse::N4n0 => tr("Press the one N4N0 listens to.").into(),
            MicUse::Recordings => tr("Press the one your recordings use.").into(),
            MicUse::Windows => tr("Press one to make it Windows' default.").into(),
        }),
        Action::TalkMic => match &facts.talk_hears {
            Some((_, name)) => (tr!("Use {microphone}", microphone = name), tr("Sound comes in there. N4N0 listens to it from now on.").into()),
            None => (tr("Choose a microphone").into(), tr("Every one, and how much each hears.").into()),
        },
        Action::PlayingLink(Target::DropPlaying) if facts.can_drop_playing => (tr("Drop link").into(), DropWhy::Can.says().into()),
        // Not known yet: as it is, saying what it waits for (batch 1129 D).
        Action::PlayingLink(Target::DropPlaying) if facts.drop_why == DropWhy::NoAvatarYet => (tr("Drop link").into(), DropWhy::NoAvatarYet.says().into()),
        // Greyed: why, and what to do about it (F3).
        Action::PlayingLink(Target::DropPlaying) => {
            let why = if facts.drop_why == DropWhy::Can { DropWhy::NoCard } else { facts.drop_why };
            (tr("Drop link: not available").into(), why.says().into())
        }
        Action::PlayingLink(_) => (tr("Copy link").into(), tr("The link of what plays, to paste anywhere.").into()),
        Action::CloseSheet => (tr("Close").into(), tr("Back to VRChat's menu.").into()),
        Action::Hide => (tr_ctx("menu tiles", "Hide").into(), tr("Hides Orbiters until you press Show Orbiters.").into()),
        Action::Idle => return None,
    };
    Some((a, b))
}
