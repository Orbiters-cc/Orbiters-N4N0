//! A press and its release that reach the window in one frame. egui then never sees the button held: what acts as the button goes down
//! ([`crate::widgets::pressed`]: the pages at the left, Home's tiles, sliders, most rows) missed the click altogether, and only what
//! waits for the release took it. It happens to every click made by a program (the laser on the computer's screen in the headset, remote
//! desktops, a touchpad's tap) and to a quick one of a real mouse in a slow frame. So the release, and what came after it, waits for
//! the next frame ([`raw_input`], once a frame before egui reads its input).

use egui::{Context, Event, Id, PointerButton, RawInput};

fn id(raw: &RawInput) -> Id {
    Id::unique("orbiters-quick-press").with(raw.viewport_id)
}

/// Gives this frame's input what waited, and keeps back the release of a press made in this very frame.
pub fn raw_input(ctx: &Context, raw: &mut RawInput) {
    let id = id(raw);
    if let Some(mut waited) = ctx.data_mut(|d| d.remove_temp::<Vec<Event>>(id)) {
        waited.append(&mut raw.events);
        raw.events = waited;
    }
    let mut down: Vec<PointerButton> = Vec::new();
    let release = raw.events.iter().position(|event| match event {
        Event::PointerButton { button, pressed: true, .. } => {
            down.push(*button);
            false
        }
        Event::PointerButton { button, pressed: false, .. } => down.contains(button),
        _ => false,
    });
    if let Some(at) = release {
        let waits = raw.events.split_off(at);
        ctx.data_mut(|d| d.insert_temp(id, waits));
        ctx.request_repaint_of(raw.viewport_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets;
    use egui::{pos2, vec2, Modifiers, Pos2, Rect, Sense};

    /// What a person does things with: a control that acts as the button goes down, one that acts at the release, a slider's track,
    /// something dragged and a field.
    #[derive(Default)]
    struct Page {
        rows: u32,
        buttons: u32,
        doubles: u32,
        menus: u32,
        track: Option<f32>,
        dragged: f32,
        text: String,
        typing: bool,
    }

    const ROW: Pos2 = pos2(50.0, 20.0);
    const BUTTON: Pos2 = pos2(50.0, 70.0);
    const TRACK: Pos2 = pos2(150.0, 120.0);
    const CARD: Pos2 = pos2(50.0, 170.0);
    const FIELD: Pos2 = pos2(50.0, 220.0);

    struct Window {
        ctx: Context,
        page: Page,
        time: f64,
        /// As the window was before: egui is given what came in one go.
        as_it_comes: bool,
    }

    impl Window {
        fn new() -> Self {
            let mut w = Self { ctx: Context::default(), page: Page::default(), time: 0.0, as_it_comes: false };
            w.frame(Vec::new());
            w.frame(Vec::new());
            w
        }

        /// One frame with `events`; whether it asked for the next at once.
        fn frame(&mut self, events: Vec<Event>) -> bool {
            self.time += 1.0 / 60.0;
            let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), time: Some(self.time), events, ..Default::default() };
            if !self.as_it_comes {
                raw_input(&self.ctx, &mut raw);
            }
            let page = &mut self.page;
            let mut out = self.ctx.run_ui(raw, |ui| {
                let at = |c: Pos2| Rect::from_center_size(c, vec2(80.0, 40.0));
                let row = ui.interact(at(ROW), Id::unique("row"), Sense::click());
                page.rows += u32::from(widgets::pressed(&row));
                page.menus += u32::from(row.secondary_clicked());
                let button = ui.interact(at(BUTTON), Id::unique("button"), Sense::click());
                page.buttons += u32::from(widgets::activated(&button));
                page.doubles += u32::from(button.double_clicked());
                let track = ui.interact(Rect::from_center_size(TRACK, vec2(200.0, 20.0)), Id::unique("track"), Sense::click_and_drag());
                if let (true, Some(p)) = (track.is_pointer_button_down_on() || track.dragged(), track.interact_pointer_pos()) {
                    page.track = Some(p.x);
                }
                let card = ui.interact(at(CARD), Id::unique("card"), Sense::drag());
                page.dragged += card.drag_delta().x;
                let field = ui.put(at(FIELD), egui::TextEdit::singleline(&mut page.text));
                page.typing = field.has_focus();
            });
            out.textures_delta.clear();
            out.viewport_output.values().any(|v| v.repaint_delay.is_zero())
        }

        /// The frames it asks for by itself, as the window draws them.
        fn on(&mut self, events: Vec<Event>) {
            let mut again = self.frame(events);
            for _ in 0..4 {
                if !again {
                    break;
                }
                again = self.frame(Vec::new());
            }
        }
    }

    fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }
    }

    /// As the laser clicks: down and up in one go.
    fn click(at: Pos2) -> Vec<Event> {
        vec![Event::PointerMoved(at), button(at, PointerButton::Primary, true), button(at, PointerButton::Primary, false)]
    }

    /// The cause: the owner's laser on N4N0's own window, where buttons answered and the pages at the left did not (2026-12-30).
    #[test]
    fn egui_alone_never_says_that_the_button_went_down() {
        let mut w = Window::new();
        w.as_it_comes = true;
        w.on(click(ROW));
        w.on(click(pos2(200.0, TRACK.y)));
        w.on(click(BUTTON));
        assert_eq!((w.page.rows, w.page.track, w.page.buttons), (0, None, 1));
    }

    #[test]
    fn a_click_of_one_frame_presses_everything_once() {
        let mut w = Window::new();
        w.on(click(ROW));
        assert_eq!(w.page.rows, 1, "what acts as the button goes down");
        w.on(click(BUTTON));
        assert_eq!(w.page.buttons, 1, "what is a button");
        w.on(click(pos2(200.0, TRACK.y)));
        assert_eq!(w.page.track, Some(200.0), "a slider's track");
        w.on(click(FIELD));
        w.frame(Vec::new());
        assert!(w.page.typing, "a field");
        w.on(vec![Event::Text("a".into())]);
        assert_eq!(w.page.text, "a");
        assert!(!w.ctx.input(|i| i.pointer.any_down()), "nothing stays held");
    }

    #[test]
    fn twice_a_right_click_and_a_drag_stay_what_they_are() {
        let mut w = Window::new();
        w.on(click(BUTTON));
        w.on(click(BUTTON));
        assert_eq!((w.page.buttons, w.page.doubles), (2, 1));
        // Both in one slow frame.
        w.time += 2.0;
        let mut both = click(BUTTON);
        both.extend(click(BUTTON));
        w.on(both);
        assert_eq!((w.page.buttons, w.page.doubles), (4, 2));
        w.on(vec![Event::PointerMoved(ROW), button(ROW, PointerButton::Secondary, true), button(ROW, PointerButton::Secondary, false)]);
        assert_eq!((w.page.rows, w.page.menus), (0, 1));
        // A drag's release is in a frame of its own already: nothing waits.
        w.on(vec![Event::PointerMoved(CARD), button(CARD, PointerButton::Primary, true)]);
        w.on(vec![Event::PointerMoved(CARD + vec2(30.0, 0.0))]);
        w.on(vec![button(CARD + vec2(30.0, 0.0), PointerButton::Primary, false)]);
        w.on(vec![Event::PointerMoved(CARD + vec2(90.0, 0.0))]);
        assert_eq!(w.page.dragged, 30.0);
    }

    #[test]
    fn what_comes_after_the_release_keeps_its_place() {
        let ctx = Context::default();
        let mut raw = RawInput { events: click(ROW), ..Default::default() };
        raw.events.push(Event::PointerMoved(BUTTON));
        raw_input(&ctx, &mut raw);
        assert_eq!(raw.events, click(ROW)[..2]);
        let mut next = RawInput { events: vec![Event::PointerGone], ..Default::default() };
        raw_input(&ctx, &mut next);
        assert_eq!(next.events, [button(ROW, PointerButton::Primary, false), Event::PointerMoved(BUTTON), Event::PointerGone]);
        let mut last = RawInput::default();
        raw_input(&ctx, &mut last);
        assert!(last.events.is_empty(), "given once");
    }
}
