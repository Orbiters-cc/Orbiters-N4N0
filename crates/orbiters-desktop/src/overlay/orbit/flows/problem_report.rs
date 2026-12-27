//! "Report a problem" from the bug over every page (batch 1235), as a person does it: the bug, what went wrong, words typed on the headset's keyboard and the
//! computer's, or spoken; Send; and what the page says then. On a headset's sheet and on a screen's.

use super::*;
use crate::mismatch::Picture;
use crate::problem_report::{Sending, What};
use orbiters_n4n0_core::menu::KeyInput;

fn change(person: &mut Person, by: impl FnOnce(&mut crate::state::Snapshot)) {
    by(Arc::make_mut(&mut person.snap));
    person.turns(2);
}

#[test]
fn a_problem_is_told_from_the_bug_on_any_page_and_sent_once() {
    for desktop in [false, true] {
        let mut person = Person::new();
        change(&mut person, |s| s.n4n0.desktop_mode = desktop);
        person.around = Some(Around::QuickMenu);
        person.turns(3);
        person.press(Action::Pictures);
        person.turns(3);
        let board = person.panels.problem.board.clone();
        assert!(!board.wanted(), "no picture is taken before the bug is pressed");
        person.press(Action::Problem);
        // The press starts a report of its own: its picture is asked for at once, and once.
        let board = person.panels.problem.board.clone();
        assert!(board.wanted() && !board.wanted(), "desktop={desktop}");
        person.turns(3);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Problem));
        assert_eq!(person.find(Action::ProblemPicture), None, "no picture yet, so nothing to leave out");
        board.taken(Some(Picture { width: 40, height: 40, rgba: vec![200; 40 * 40 * 4] }));
        person.turns(3);
        assert!(person.find(Action::ProblemPicture).is_some(), "desktop={desktop}");
        // Nothing to send until it is said what went wrong.
        assert_eq!(person.find(Action::ProblemSend), None);
        person.press(Action::ProblemWhat(What::HearsNot));
        person.turns(2);
        // Words: on the keyboard under the page in a headset, on the computer's anywhere.
        person.press(Action::ProblemField);
        person.turns(2);
        assert!(person.panels.field_focused(), "the computer's keys go to the field, and no shortcut is taken from them");
        assert_eq!(person.panels.keyboard_for().is_some(), !desktop, "the headset's own keyboard comes up, on a screen none does");
        if !desktop {
            let snap = person.snap.clone();
            for key in [KeyInput::Text("H".into()), KeyInput::Text("i".into())] {
                person.panels.type_key(&key, &snap);
            }
            person.turns(1);
            assert_eq!(person.panels.facts.problem.words, "Hi");
            person.panels.type_key(&KeyInput::Backspace, &snap);
            person.panels.type_key(&KeyInput::Backspace, &snap);
            person.turns(1);
            assert_eq!(person.panels.facts.problem.words, "");
        }
        change(&mut person, |s| s.n4n0.keys.push((7, KeyInput::Text("Since noon".into()))));
        assert_eq!(person.panels.facts.problem.words, "Since noon", "desktop={desktop}");
        change(&mut person, |s| s.n4n0.keys.push((8, KeyInput::Enter)));
        assert!(!person.panels.field_focused(), "Enter ends the words");
        assert_eq!(board.sending(), Sending::Not, "and sends nothing");
        person.press(Action::ProblemSend);
        person.turns(2);
        assert_eq!(board.sending(), Sending::Sending);
        assert_eq!(person.find(Action::ProblemSend), None, "one press sends one");
        board.answer(Sending::Unreached);
        person.turns(2);
        assert_eq!(person.panels.facts.problem.words, "Since noon", "nothing is lost when Orbiters is not reached");
        person.press(Action::ProblemSend);
        board.answer(Sending::Sent { picture: Some(true) });
        person.turns(2);
        assert_eq!(person.find(Action::ProblemWhat(What::HearsNot)), None);
        assert!(person.find(Action::ProblemAgain).is_some());
        // The bug again: back to the page it was pressed on.
        person.press(Action::Problem);
        person.turns(3);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Pictures), "desktop={desktop}");
        person.panels.stage.canvas.ctx().tex_manager().write().take_delta().clear();
        drop(person);
    }
}

/// What is spoken comes into the field after what is there, and leaving the page listens to nothing more.
#[test]
fn its_words_can_be_spoken_and_leaving_the_page_stops_listening() {
    let (mut person, heard) = Person::heard();
    change(&mut person, |s| {
        s.settings.n4n0.enabled = true;
        s.settings.n4n0.assistant = true;
    });
    person.around = Some(Around::QuickMenu);
    person.turns(3);
    person.press(Action::Pictures);
    person.turns(2);
    person.press(Action::Problem);
    person.turns(2);
    person.press(Action::ProblemMic);
    person.turns(2);
    assert!(person.panels.facts.problem.dictating);
    assert!(heard.said().iter().any(|c| c.contains("Dictate")), "{:?}", heard.said());
    change(&mut person, |s| s.n4n0.dictation = Some((3, "the menu stays up".into())));
    assert_eq!(person.panels.facts.problem.words, "the menu stays up");
    assert!(!person.panels.facts.problem.dictating);
    person.press(Action::ProblemMic);
    person.turns(2);
    person.press(Action::Pictures);
    person.turns(2);
    assert!(person.panels.problem.dictating.is_none());
    assert!(heard.said().iter().rev().find(|c| c.contains("MenuState")).is_some_and(|c| c.contains("dictation: false")), "{:?}", heard.said());
    person.panels.stage.canvas.ctx().tex_manager().write().take_delta().clear();
}
