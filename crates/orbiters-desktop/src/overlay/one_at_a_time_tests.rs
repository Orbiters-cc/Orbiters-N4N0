//! Frames of canvases that share a context.
use super::*;

#[test]
fn canvases_of_two_threads_on_one_interface_take_turns() {
    let mut one = Canvas::new(64, 64);
    let ctx = one.ctx().clone();
    let other = std::thread::spawn(move || {
        let mut two = Canvas::from_existing_ctx(ctx, None, 64, 64, 1.0);
        for i in 0..20 {
            two.paint(f64::from(i), |_| std::thread::sleep(std::time::Duration::from_millis(3)));
        }
    });
    for i in 0..20 {
        one.paint(f64::from(i), |_| std::thread::sleep(std::time::Duration::from_millis(3)));
    }
    other.join().expect("no frame panicked beside another");
}

#[test]
fn an_interface_whose_drawing_panicked_draws_again() {
    let mut canvas = Canvas::new(8, 8);
    let ctx = canvas.ctx().clone();
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        canvas.paint(0.0, |_| panic!("test: the drawing panics"));
    }));
    assert!(failed.is_err(), "whoever contains it still hears of it");
    let mut after = Canvas::from_existing_ctx(ctx, None, 8, 8, 1.0);
    let pixels = after.paint(1.0, |p| {
        p.rect_filled(p.clip_rect(), 0.0, egui::Color32::WHITE);
    });
    assert_eq!(pixels[(4 * 8 + 4) * 4..][..4], [255; 4]);
}
