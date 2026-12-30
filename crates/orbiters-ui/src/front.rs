//! What is in front of the page: every window layer over it (a sheet, a dialog, a list, a viewer, a toast) says that it is
//! shown, and whether it holds the foreground (the keyboard and the pointer are its own), as it is shown and through one
//! place ([`area`], [`layer`]; [`hold`] for a sheet drawn in the page's own layer). What must stand aside under it (N4N0's
//! chat, verify-r21 major 7 and verify2-r21 M5) asks [`held`] rather than a list of owners that a new one is missing from.
//! [`missing`] finds the layers that did not say: the screenshots' scenes are walked with it, and the sources are read
//! for an `Area` made elsewhere.
//!
//! A layer that holds is also egui's modal layer for the pass (owner, 2026-12-03, of a friend's profile: "it scrolls the
//! elements behind instead"): egui sends the wheel and the pointer only to layers it finds under the pointer, and a layer
//! drawn without an `Area` is none it knows, so the page behind took the wheel while the modal's own list did not. As the
//! modal layer, everything under the top holding layer gets neither the wheel nor a press, wherever the pointer is, and the
//! holding layer gets them wherever it has a widget; what floats over it (a list it opened, a tooltip) still does.
//!
//! Of two layers of the same order, the one opened last is in front (owner, 2026-12-22: the boop emojis of a profile opened
//! behind it), whether it is drawn with an `Area` or without.

use egui::{Area, Context, Id, LayerId, Order};

/// A layer shown, whether it holds the foreground, and in which pass.
#[derive(Clone, Copy)]
struct Shown {
    layer: LayerId,
    holds: bool,
    pass: u64,
}

fn key() -> Id {
    Id::unique("orbiters-front-layers")
}

fn note(ctx: &Context, layer: LayerId, holds: bool) {
    // The pass is read first: the context cannot be read while its memory is locked for writing.
    let pass = ctx.cumulative_pass_nr();
    // In place: a copy of the list for every layer of every frame was made and put back (VRR-40).
    let opened = ctx.data_mut(|d| {
        let all = d.get_temp_mut_or_default::<Vec<Shown>>(key());
        all.retain(|s| s.pass + 1 >= pass);
        let opened = !all.iter().any(|s| s.layer == layer);
        all.retain(|s| !(s.layer == layer && s.pass == pass));
        all.push(Shown { layer, holds, pass });
        opened
    });
    // What opens is in front of what was open. egui orders only the layers it was told of: one drawn without an `Area` it
    // painted over every area of its order, whichever opened last, and an area opened again kept its old place.
    if opened && layer.order != Order::Background {
        ctx.move_to_top(layer);
    }
    // A sheet of the page's own layer ([`hold`]) is the page: never a modal layer over itself.
    if holds && layer.order != Order::Background {
        ctx.memory_mut(|m| m.set_modal_layer(layer));
    }
}

/// An area over the page (the only way one is made). `holds`: the keyboard and the pointer are its own while it shows (a
/// sheet, a dialog, a list, not closing); false for what only floats there (a toast, an offer's card, a bar of actions, a
/// layer growing back into its button).
/// Drawn at rest (the window's first frames, batch 1230), one shows as it is: egui's own fade-in of a new area is left out.
pub fn area(ctx: &Context, id: Id, order: Order, holds: bool) -> Area {
    note(ctx, LayerId::new(order, id), holds);
    let area = Area::new(id).order(order);
    if crate::anim::at_rest(ctx) {
        area.fade_in(false)
    } else {
        area
    }
}

/// [`area`] of a window that grew out of something and goes back into it (`closing`), whose layer is larger than what it draws (it dims the page).
/// On its way back a press beside what is left of it (`window`) is for what lies there; one on it stays its own: it opens again.
pub fn window(ctx: &Context, id: Id, order: Order, closing: bool, window: egui::Rect) -> Area {
    let own = !closing || ctx.input(|i| i.pointer.latest_pos()).is_some_and(|at| window.contains(at));
    area(ctx, id, order, !closing).interactable(own)
}

/// [`area`] for a layer drawn without one (`UiBuilder::layer_id`).
pub fn layer(ctx: &Context, layer: LayerId, holds: bool) -> LayerId {
    note(ctx, layer, holds);
    layer
}

/// [`layer`] of a window on its way back (`yes`) lets everything through: a press and the pointer reach what lies under it, whatever it
/// still draws there. Call it in every frame. (egui knows only of an `Area` whether it does, so there is an empty one of the layer's name.)
pub fn lets_through(ctx: &Context, layer: LayerId, yes: bool) {
    let known = Id::unique(("orbiters-front-through", layer));
    if yes || ctx.data(|d| d.get_temp::<bool>(known)).is_some() {
        ctx.data_mut(|d| d.insert_temp(known, yes));
        Area::new(layer.id).order(layer.order).fixed_pos(egui::Pos2::ZERO).constrain(false).fade_in(false).interactable(!yes).show(ctx, |_| {});
    }
}

/// A painter on a layer drawn without an area, which takes neither a press nor a key (a tooltip, a band drawn round pictures): the only
/// way one is made. egui does not name such a layer when it is asked for its layers, so the theme is told of it.
pub fn painter(ctx: &Context, layer: LayerId) -> egui::Painter {
    crate::retro::told(layer);
    ctx.layer_painter(layer)
}

/// A sheet of the page's own layer holds the foreground (no layer of its own: a page's side panel as a sheet, an edit in
/// place).
pub fn hold(ctx: &Context, id: Id) {
    note(ctx, LayerId::new(Order::Background, id), true);
}

/// The top layer over the page that holds the foreground now (said in this pass or the last one), a sheet of the page's own
/// layer aside: what egui gives the wheel and the pointer to, and nothing under it.
pub fn holder(ctx: &Context) -> Option<LayerId> {
    let pass = ctx.cumulative_pass_nr();
    let held: Vec<LayerId> = ctx.data(|d| d.get_temp::<Vec<Shown>>(key())).unwrap_or_default().iter().filter(|s| s.holds && s.pass + 1 >= pass && s.layer.order != Order::Background).map(|s| s.layer).collect();
    let back_to_front: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    held.into_iter().max_by_key(|l| (l.order, back_to_front.iter().position(|at| at == l)))
}

/// Whether anything holds the foreground now (said in this pass or the last one).
pub fn held(ctx: &Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<Shown>>(key()).iter().any(|s| s.holds && s.pass + 1 >= pass))
}

/// The layers over the page that took a press or a key in the pass that just ended without saying they were shown
/// (tooltips, which take neither, are none of them).
pub fn missing(ctx: &Context) -> Vec<LayerId> {
    let pass = ctx.cumulative_pass_nr();
    let shown: Vec<LayerId> = ctx.data(|d| d.get_temp::<Vec<Shown>>(key())).unwrap_or_default().iter().filter(|s| s.pass + 1 >= pass).map(|s| s.layer).collect();
    ctx.viewport(|v| {
        let layers = v.prev_pass.widgets.layers();
        let over = layers.filter(|(l, _)| matches!(l.order, Order::Middle | Order::Foreground | Order::Tooltip));
        over.filter(|(_, widgets)| widgets.iter().any(|w| w.enabled && w.sense.interactive())).map(|(l, _)| *l).filter(|l| !shown.contains(l)).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Rect, Sense};

    fn frame(ctx: &Context, ui: impl FnMut(&mut egui::Ui)) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))), ..Default::default() };
        ctx.run_ui(input, ui).textures_delta.clear();
    }

    #[test]
    fn a_layer_that_takes_presses_says_it_is_shown() {
        let ctx = Context::default();
        let press = |ui: &mut egui::Ui| drop(ui.allocate_exact_size(vec2(40.0, 20.0), Sense::click()));
        frame(&ctx, press);
        assert!(missing(&ctx).is_empty() && !held(&ctx), "the page itself");
        // One that says nothing is found.
        let silent = Id::unique("silent");
        for _ in 0..2 {
            frame(&ctx, |ui| drop(Area::new(silent).order(Order::Foreground).show(ui.ctx(), press)));
        }
        assert_eq!(missing(&ctx), vec![LayerId::new(Order::Foreground, silent)]);
        assert!(!held(&ctx));
        // A sheet that says so holds the foreground, then no more a pass after it went.
        for _ in 0..2 {
            frame(&ctx, |ui| drop(area(ui.ctx(), Id::unique("sheet"), Order::Foreground, true).show(ui.ctx(), press)));
        }
        assert!(missing(&ctx).is_empty(), "{:?}", missing(&ctx));
        assert!(held(&ctx));
        frame(&ctx, press);
        frame(&ctx, press);
        assert!(!held(&ctx));
        // A toast floats: known, and holds nothing.
        for _ in 0..2 {
            frame(&ctx, |ui| drop(area(ui.ctx(), Id::unique("toast"), Order::Foreground, false).show(ui.ctx(), press)));
        }
        assert!(missing(&ctx).is_empty() && !held(&ctx));
        // A sheet of the page's own layer.
        frame(&ctx, |ui| hold(ui.ctx(), Id::unique("panel")));
        assert!(held(&ctx));
    }

    /// A window on its way back dims the page still: a press beside it is the page's, one on it its own. Open, both are its own.
    #[test]
    fn a_window_on_its_way_back_keeps_only_the_presses_on_it() {
        let (ctx, mut t) = (Context::default(), 0.0);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        let left = Rect::from_center_size(pos2(300.0, 200.0), vec2(80.0, 40.0));
        let mut press = |at: egui::Pos2, closing: bool| {
            let (mut page, mut own) = (0, 0);
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            for events in [vec![egui::Event::PointerMoved(at)], vec![], vec![button(true)], vec![button(false)], vec![]] {
                t += 1.0 / 60.0;
                let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    page += usize::from(ui.interact(screen, Id::unique("page"), Sense::click()).clicked());
                    window(ui.ctx(), Id::unique("window"), Order::Foreground, closing, left).fixed_pos(screen.min).fade_in(false).show(ui.ctx(), |ui| {
                        ui.set_min_size(screen.size());
                        own += usize::from(ui.interact(screen, Id::unique("backdrop"), Sense::click()).clicked());
                        own += usize::from(ui.interact(left, Id::unique("surface"), Sense::click()).clicked());
                    });
                });
                out.textures_delta.clear();
            }
            (page, own)
        };
        let beside = pos2(60.0, 60.0);
        assert_eq!([press(beside, false), press(beside, true), press(left.center(), true), press(beside, false)], [(0, 1), (1, 0), (0, 1), (0, 1)]);
    }

    /// A window on its way back lies over a row, with buttons of its own there: the press is the row's. Open again, it is the window's.
    #[test]
    fn a_window_on_its_way_back_lets_the_press_through() {
        let (ctx, mut t) = (Context::default(), 0.0);
        let at = pos2(50.0, 50.0);
        let place = Rect::from_center_size(at, vec2(80.0, 40.0));
        let mut press = |back: bool| {
            let (mut under, mut over) = (0, 0);
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
            for events in [vec![egui::Event::PointerMoved(at)], vec![], vec![button(true)], vec![button(false)], vec![]] {
                t += 1.0 / 60.0;
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))), time: Some(t), events, ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    under += usize::from(ui.interact(place, Id::unique("row"), Sense::click()).clicked());
                    let l = layer(ui.ctx(), LayerId::new(Order::Foreground, Id::unique("window")), !back);
                    lets_through(ui.ctx(), l, back);
                    let window = ui.new_child(egui::UiBuilder::new().layer_id(l).max_rect(place));
                    over += usize::from(window.interact(place, Id::unique("inside"), Sense::click()).clicked());
                });
                out.textures_delta.clear();
            }
            (under, over)
        };
        assert_eq!([press(false), press(true), press(true), press(false)], [(0, 1), (1, 0), (1, 0), (0, 1)]);
    }

    /// Owner, 2026-12-22: the boop emojis of a friend's profile opened behind the profile. The profile is drawn into a layer of
    /// its own without an `Area`, which egui knew nothing of and painted over every area of the same order. The one opened last
    /// is painted last and has the pointer, whichever of the two ways each is drawn, and again when both are opened a second time.
    #[test]
    fn a_window_opened_from_a_window_is_in_front_of_it() {
        use egui::{Color32, UiBuilder};
        let (under, over) = (Color32::from_rgb(1, 2, 3), Color32::from_rgb(4, 5, 6));
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        for (bare_under, bare_over) in [(true, false), (true, true), (false, true), (false, false)] {
            let ctx = Context::default();
            let window = |ui: &mut egui::Ui, name: &str, bare: bool, color: Color32| {
                let id = Id::unique(name);
                if bare {
                    let l = layer(ui.ctx(), LayerId::new(Order::Foreground, id), true);
                    ui.new_child(UiBuilder::new().layer_id(l).max_rect(screen)).painter().rect_filled(screen, 0.0, color);
                } else {
                    area(ui.ctx(), id, Order::Foreground, true).fixed_pos(screen.min).fade_in(false).show(ui.ctx(), |ui| {
                        ui.painter().rect_filled(screen, 0.0, color);
                        ui.allocate_rect(screen, Sense::click());
                    });
                }
            };
            for turn in 0..2 {
                let show = |both: bool| {
                    let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                    let mut out = ctx.run_ui(input, |ui| {
                        // (The window opened from the other is drawn first in one turn: the order they opened in counts, not this.)
                        if both && turn == 1 {
                            window(ui, "over", bare_over, over);
                        }
                        window(ui, "under", bare_under, under);
                        if both && turn == 0 {
                            window(ui, "over", bare_over, over);
                        }
                    });
                    out.textures_delta.clear();
                    let at = |c: Color32| out.shapes.iter().position(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == c));
                    (at(under), at(over))
                };
                show(false);
                show(false);
                for frame in 0..3 {
                    let (u, o) = show(true);
                    // (egui draws nothing of a new area in its first frame: it only measures it.)
                    if frame == 0 && o.is_none() {
                        continue;
                    }
                    assert!(o.is_some() && o > u, "under without an area: {bare_under}, over: {bare_over}, turn {turn}, frame {frame}: {u:?} {o:?}");
                }
                assert_eq!(holder(&ctx).map(|l| l.id), Some(Id::unique("over")));
                // Both closed for a while.
                for _ in 0..3 {
                    frame(&ctx, |_| {});
                }
            }
        }
    }

    /// Owner, 2026-12-03: the wheel over a modal scrolled the page behind it. egui gives the wheel (and the pointer) to the
    /// layer it finds under the pointer. A page, and over it a holding layer drawn without an `Area` (as the friend's
    /// profile, the Previous instances list) or with one (as a dialog): with the layer up, the layer egui finds anywhere in
    /// the window is the holding layer (over its list, over its dimmed backdrop), never the page; once it is gone, the page
    /// again; a list opened over it (a dropdown) is found over its own rect.
    #[test]
    fn a_holding_layer_takes_the_wheel_everywhere_and_the_page_never_does() {
        use egui::UiBuilder;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        let list = Rect::from_min_max(pos2(100.0, 60.0), pos2(300.0, 240.0));
        let menu = Rect::from_min_size(pos2(120.0, 80.0), vec2(80.0, 40.0));
        let page_layer = LayerId::new(Order::Background, Id::unique("page"));
        for bare in [true, false] {
            let ctx = Context::default();
            let modal = LayerId::new(Order::Foreground, Id::unique(("modal", bare)));
            let dropdown = LayerId::new(Order::Tooltip, Id::unique(("dropdown", bare)));
            let pass = |up: bool, dropdown_open: bool| {
                frame(&ctx, |ui| {
                    Area::new(page_layer.id).order(Order::Background).fixed_pos(screen.min).show(ui.ctx(), |ui| drop(ui.allocate_rect(screen, Sense::click())));
                    if !up {
                        return;
                    }
                    let inside = |ui: &mut egui::Ui| {
                        ui.interact(screen, modal.id.with("scrim"), Sense::click());
                        ui.interact(list, modal.id.with("list"), Sense::click());
                    };
                    if bare {
                        let l = layer(ui.ctx(), modal, true);
                        inside(&mut ui.new_child(UiBuilder::new().max_rect(screen).layer_id(l)));
                    } else {
                        area(ui.ctx(), modal.id, Order::Foreground, true).fixed_pos(screen.min).show(ui.ctx(), inside);
                    }
                    if dropdown_open {
                        area(ui.ctx(), dropdown.id, Order::Tooltip, true).fixed_pos(menu.min).show(ui.ctx(), |ui| drop(ui.allocate_rect(menu, Sense::click())));
                    }
                });
            };
            for _ in 0..2 {
                pass(false, false);
            }
            assert_eq!(ctx.layer_id_at(list.center()), Some(page_layer), "the page alone: it takes the wheel");
            for _ in 0..2 {
                pass(true, false);
            }
            for p in [list.center(), pos2(20.0, 20.0), pos2(390.0, 290.0)] {
                assert_eq!(ctx.layer_id_at(p), Some(modal), "bare layer {bare}: at {p:?} the modal takes the wheel, never the page");
            }
            for _ in 0..2 {
                pass(true, true);
            }
            assert_eq!(ctx.layer_id_at(menu.center()), Some(dropdown), "bare layer {bare}: a list opened over it, over its own rect");
            assert_eq!(ctx.layer_id_at(pos2(20.0, 20.0)), Some(dropdown), "bare layer {bare}: with the list open, nothing under it either");
            for _ in 0..3 {
                pass(false, false);
            }
            assert_eq!(ctx.layer_id_at(list.center()), Some(page_layer), "bare layer {bare}: gone, the page again");
        }
    }
}
