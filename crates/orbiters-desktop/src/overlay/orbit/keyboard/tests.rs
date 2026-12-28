use super::*;

fn every() -> impl Iterator<Item = (KeyboardLayout, bool, Language)> {
    let languages = [Language::En, Language::Fr, Language::Es, Language::PtBr, Language::De, Language::Pl, Language::Ja];
    [KeyboardLayout::Qwerty, KeyboardLayout::Azerty].into_iter().flat_map(move |layout| [false, true].into_iter().flat_map(move |signs| languages.into_iter().map(move |l| (layout, signs, l))))
}

/// Every place on the keyboard is one key's and one only, none is smaller than a letter's, and no key is twice on a page.
#[test]
fn the_keys_cover_it_whole_and_each_place_is_one_key_s() {
    for (layout, signs, language) in every() {
        let keys = keys(layout, signs, language);
        let area: f32 = keys.iter().map(|(_, r)| r.area()).sum();
        assert!((area - SIZE[0] * SIZE[1]).abs() < 1.0, "{layout:?} signs {signs} {language:?}: {area}");
        for (n, (key, room)) in keys.iter().enumerate() {
            assert!(room.width() >= ACROSS - 0.1 && room.height() >= DOWN - 0.1, "{key:?} {room:?}");
            for (other, theirs) in &keys[n + 1..] {
                assert!(key != other && !room.shrink(0.5).intersects(theirs.shrink(0.5)), "{key:?} and {other:?}");
            }
            // Its middle and just inside its corners are its own.
            let inner = room.shrink(1.0);
            for p in [room.center(), inner.left_top(), inner.right_bottom()] {
                assert_eq!(at(&keys, [p.x / SIZE[0], p.y / SIZE[1]]), Some(*key));
            }
        }
        assert_eq!(at(&keys, [-0.01, 0.5]), None);
    }
}

#[test]
fn every_letter_digit_and_language_s_own_letters_are_there() {
    for (layout, _, language) in every() {
        let all: Vec<char> = [false, true].into_iter().flat_map(|signs| keys(layout, signs, language)).filter_map(|(k, _)| if let Key::Char(c) = k { Some(c) } else { None }).collect();
        for c in "abcdefghijklmnopqrstuvwxyz0123456789',.?!-@#&/:\"_".chars() {
            assert!(all.contains(&c), "{c:?} {layout:?} {language:?}");
        }
        let own = match language {
            Language::Fr => "éèêëàâçùûôîïœ",
            Language::Es => "áéíóúñü¿¡",
            Language::PtBr => "áàâãéêíóôõúç",
            Language::De => "äöüß",
            Language::Pl => "ąćęłńóśźż",
            _ => "éèàç",
        };
        assert!(own.chars().all(|c| all.contains(&c)), "{language:?}");
    }
}

fn text(asked: Option<Asked>) -> String {
    match asked {
        Some(Asked::Type(KeyInput::Text(t))) => t,
        other => panic!("{other:?}"),
    }
}

/// Shift once, for the next letter alone; twice quickly, until it is pressed again; and where a sentence starts, by itself, unless it is put off.
#[test]
fn shift_is_for_one_letter_or_stays_or_comes_by_itself() {
    let mut k = Keyboard::default();
    let mut t = Instant::now();
    let mut press = |k: &mut Keyboard, key: Key, starts: bool| {
        t += Duration::from_secs(1);
        k.press(0, key, t, starts)
    };
    assert_eq!(text(press(&mut k, Key::Char('a'), false)), "a");
    assert_eq!(press(&mut k, Key::Shift, false), None);
    assert_eq!(text(press(&mut k, Key::Char('5'), false)), "5", "a digit does not take it");
    assert_eq!(text(press(&mut k, Key::Char('é'), false)), "É");
    assert_eq!(text(press(&mut k, Key::Char('a'), false)), "a");
    assert_eq!(text(press(&mut k, Key::Char('a'), true)), "A", "a sentence starts");
    press(&mut k, Key::Shift, true);
    assert_eq!(text(press(&mut k, Key::Char('a'), true)), "a", "put off");
    assert_eq!(text(press(&mut k, Key::Char('a'), true)), "A", "for that one letter");
    let t = Instant::now();
    for starts in [false, true] {
        let mut k = Keyboard::default();
        k.press(0, Key::Shift, t, starts);
        k.press(1, Key::Shift, t + Duration::from_millis(200), starts);
        assert_eq!(k.shift(starts), Shift::On, "starts {starts}");
        for _ in 0..3 {
            assert_eq!(text(k.press(0, Key::Char('a'), t + Duration::from_secs(1), false)), "A");
        }
        assert_eq!(text(k.press(0, Key::Char('ß'), t + Duration::from_secs(1), false)), "ß", "no single capital");
        k.press(0, Key::Shift, t + Duration::from_secs(2), false);
        assert_eq!(k.shift(false), Shift::Off);
    }
}

/// An arrow held goes on, off it no more, also when the laser comes back; a letter held is typed once.
#[test]
fn an_arrow_held_goes_on_and_a_letter_does_not() {
    let t = Instant::now();
    let ms = |n: u64| t + Duration::from_millis(n);
    let mut k = Keyboard::default();
    k.press(1, Key::Left, t, false);
    assert_eq!(k.hold(1, Some(Key::Left), ms(400)), None);
    assert_eq!(k.hold(1, Some(Key::Left), ms(500)), Some((KeyInput::Left, 1)));
    assert_eq!(k.hold(1, Some(Key::Left), ms(550)), None);
    assert_eq!(k.hold(1, Some(Key::Left), ms(590)), Some((KeyInput::Left, 1)));
    assert_eq!(k.hold(1, Some(Key::Right), ms(700)), None);
    assert_eq!(k.hold(1, Some(Key::Left), ms(900)), None);
    assert!(k.holds(1) && !k.holds(0));
    k.let_go(1);
    assert!(!k.holds(1));
    k.press(0, Key::Char('a'), t, false);
    assert_eq!(k.hold(0, Some(Key::Char('a')), ms(3000)), None);
}

/// What its keys say stays in them in every language and in both looks, and nothing is drawn out of its picture.
#[test]
fn what_the_keys_say_fits_in_every_language() {
    let mut canvas = crate::overlay::Canvas::zoomed(PX[0], PX[1], ZOOM);
    for language in Language::ALL {
        orbiters_i18n::in_language(language, || {
            for enter in [Enter::Search, Enter::Send, Enter::Done] {
                let look = Look { layout: KeyboardLayout::Qwerty, signs: false, shift: Shift::Off, enter, hover: [None; 2], down: [false; 2], language, style: OrbitSettings::default(), inks: Look::inks() };
                canvas.paint(0.0, |p| {
                    paint(p, &look);
                    for (said, size) in [(tr("Search"), 26.0), (tr("Send"), 26.0), (tr("Done"), 26.0)] {
                        let (shown, font) = super::super::panels::fitted(p, said, size, weight::SEMIBOLD, 1.5 * ACROSS - CLEAR - 16.0, 14.0);
                        assert_eq!(shown, said, "{language:?}: cut");
                        assert!(font.size >= 14.0);
                    }
                });
            }
        });
    }
}
