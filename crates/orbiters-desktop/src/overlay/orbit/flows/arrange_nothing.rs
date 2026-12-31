//! All tools' pencil (batch 1314), pressed by somebody who then changes nothing.
use super::super::panels::{ArrangeDo, Sheet};
use super::*;

/// The pencil, then Done, or then Back: the page is the very one it was, in a headset and on a screen, and nothing is saved.
#[test]
fn the_pencil_and_done_without_a_change_leave_the_page_as_it_was() {
    for (desktop, out) in [(false, Action::Arranging(ArrangeDo::Done)), (false, Action::Back), (true, Action::Arranging(ArrangeDo::Done))] {
        let (mut person, heard) = Person::heard();
        person.around = Some(Around::QuickMenu);
        person.panels.facts.desktop = desktop;
        person.turns(3);
        person.press(Action::All);
        person.turns(3);
        let page = |p: &Person| super::super::panels::sheet_items(Sheet::All, &p.panels.facts).iter().map(|i| format!("{:?} {:?} {:?}", i.action, i.rect, i.look)).collect::<Vec<_>>();
        assert_eq!(person.panels.facts.sheet, Some(Sheet::All));
        let before = page(&person);
        person.press(Action::ArrangeTools);
        person.turns(12);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::Arrange));
        person.press(out);
        person.turns(3);
        assert_eq!(person.panels.facts.sheet, Some(Sheet::All), "{out:?} leads back");
        assert_eq!(page(&person), before, "{out:?}");
        let saved = heard.patches.lock().unwrap().iter().filter(|p| p.get("home").is_some()).count();
        assert_eq!(saved, 0, "{out:?} saved an order nobody made");
    }
}
