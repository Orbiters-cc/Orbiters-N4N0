//! "Record 1st person video" beside VRChat's camera (batch 1233): it starts one, shows its time, stops it, and says why where it cannot.
use super::*;
use crate::state::VideoRecState;

fn camera() -> (Person, Arc<Heard>) {
    let (mut person, heard) = Person::heard();
    person.around = Some(Around::Camera);
    person.turns(3);
    (person, heard)
}

fn records(person: &mut Person, first_person: bool, state: VideoRecState, session: u64) {
    let video = &mut Arc::make_mut(&mut person.snap).video_rec;
    (video.state, video.session, video.first_person, video.seconds) = (state, session, first_person, 18);
    person.turns(2);
}

fn asked(heard: &Heard) -> Vec<String> {
    std::mem::take(&mut heard.videos.lock().unwrap())
}

#[test]
fn it_starts_shows_and_stops_the_first_person_video() {
    let (mut person, heard) = camera();
    person.press(Action::CameraFirstPerson);
    assert_eq!(asked(&heard), ["first person"]);
    for state in [VideoRecState::Starting, VideoRecState::Recording] {
        records(&mut person, true, state, 7);
        assert_eq!((person.panels.facts.camera.video_of(true), person.panels.facts.camera.video_of(false)), (state, VideoRecState::Idle), "its own button alone shows it");
        person.press(Action::CameraFirstPerson);
        assert_eq!(asked(&heard), ["stop 7"], "{state:?}: that very video");
    }
    records(&mut person, true, VideoRecState::Stopping, 7);
    assert!(person.find(Action::CameraFirstPerson).is_none(), "nothing to press while it is saved");
}

/// One video at a time: the other one's button stops nothing and starts nothing, and says what to do.
#[test]
fn a_press_while_the_other_video_records_says_so_and_stops_nothing() {
    for (first_person, button) in [(false, Action::CameraFirstPerson), (true, Action::CameraVideo)] {
        let (mut person, heard) = camera();
        records(&mut person, first_person, VideoRecState::Recording, 9);
        let why = person.panels.facts.camera.other_video(!first_person).expect("the other one records");
        assert_eq!(super::super::panels::caption(button, &person.panels.facts).map(|c| c.1).as_deref(), Some(why), "pointed, it says it too");
        person.press(button);
        assert!(asked(&heard).is_empty());
        assert_eq!(person.panels.facts.note.clone().map(|n| n.1).as_deref(), Some(why));
    }
}

/// What the recorder answers is said by the camera, each time it is asked; what another press (the window's) was answered is not.
#[test]
fn a_refusal_is_said_where_it_was_asked() {
    let (mut person, _heard) = camera();
    let refuse = |person: &mut Person| {
        let refused = &mut Arc::make_mut(&mut person.snap).video_refused;
        (refused.n, refused.why) = (refused.n + 1, "Video recording needs a single running VRChat game.".into());
        let snap = person.snap.clone();
        person.panels.follow_note(&snap);
    };
    let snap = person.snap.clone();
    person.panels.follow_note(&snap);
    refuse(&mut person);
    assert_eq!(person.panels.facts.note, None, "asked from the window: said there");
    for _ in 0..2 {
        person.press(Action::CameraFirstPerson);
        refuse(&mut person);
        assert_eq!(person.panels.facts.note.take().map(|n| n.1).as_deref(), Some("Video recording needs a single running VRChat game."));
    }
}

/// Batch 1246: the videos' microphone is turned with one press by the camera, before a video and during it; there is nothing to press where the
/// video recording was started without it.
#[test]
fn the_microphone_is_one_press_away_before_and_during_a_video() {
    let (mut person, heard) = camera();
    let wanted = |heard: &Heard| std::mem::take(&mut *heard.patches.lock().unwrap());
    let to = |on: bool| [serde_json::json!({ "video": { "microphone": on } })];
    person.press(Action::VideoMic);
    assert_eq!(wanted(&heard), to(false), "on by default, before a video");
    Arc::make_mut(&mut person.snap).video_rec.mic_track = true;
    records(&mut person, false, VideoRecState::Recording, 7);
    person.press(Action::VideoMic);
    assert_eq!(wanted(&heard), to(true), "off in this video");
    Arc::make_mut(&mut person.snap).video_rec.mic = true;
    person.turns(2);
    person.press(Action::VideoMic);
    assert_eq!(wanted(&heard), to(false));
    assert!(asked(&heard).is_empty(), "the video goes on");
    Arc::make_mut(&mut person.snap).video_rec.mic_track = false;
    person.turns(2);
    assert!(person.find(Action::VideoMic).is_none());
}
