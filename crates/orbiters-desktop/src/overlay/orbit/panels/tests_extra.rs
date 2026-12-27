#[allow(unused_imports)]
use super::*;

#[cfg(test)]
mod anchor_regression {
    use super::*;
    #[test]
    fn incoming_rows_keep_the_visible_source_and_offset() {
        let recent = |n: usize| Recent { dir: std::path::PathBuf::from(n.to_string()), aspect: 16.0/9.0, ..Default::default() };
        let before: Gallery = (3..12).map(recent).collect();
        let after: Gallery = (0..12).map(recent).collect();
        let scroll = before.0.rects[3].top() + 17.25;
        let moved = anchored_scroll(&before, &after, scroll).unwrap();
        assert_eq!(moved - after.0.rects[6].top(), 17.25);
        assert_eq!(before[3].dir, after[6].dir);
        assert!(moved > scroll);
    }
}

#[cfg(test)]
mod click_identity_regression {
    use super::*;
    #[test]
    fn a_picture_click_keeps_its_source_when_entries_arrive() {
        let recent = |name: &str| Recent { dir: std::path::PathBuf::from(name), ..Default::default() };
        let before: Gallery = [recent("first"), recent("pressed")].into_iter().collect();
        let after: Gallery = [recent("new"), recent("first"), recent("pressed")].into_iter().collect();
        let Action::Capture(n) = remap_gallery_action(&before, &after, Action::Capture(1)) else { panic!("lost click"); };
        assert_eq!(after[n].dir, before[1].dir);
        assert_eq!(remap_gallery_action(&before, &Gallery::default(), Action::Capture(1)), Action::Idle);
        let Action::Tile(n, TileAct::Share) = remap_gallery_action(&before, &after, Action::Tile(1, TileAct::Share)) else { panic!("lost a tile button's click"); };
        assert_eq!(after[n].dir, before[1].dir);
        assert_eq!(remap_gallery_action(&before, &Gallery::default(), Action::Tile(1, TileAct::Hide)), Action::Idle);
    }
}

#[cfg(test)]
mod review_regressions {
    use super::*;
    #[test]
    fn review_retro_pixel_work_does_not_hold_the_style_lock() {
        set_style(&OrbitSettings { theme: MenuLook::Retro, ..Default::default() });
        FINISH_GATE.set(Some(None));
        let mut out = vec![127; 64 * 64 * 4];
        let from = out.clone();
        finish_picture(&mut out, &from, [64, 64], 1.0, [0, 0, 64, 64]);
        let free = FINISH_GATE.take();
        set_style(&OrbitSettings::default());
        assert_ne!(out, from, "the retro look was applied");
        assert_eq!(free, Some(Some(true)), "input/header style access waits for the blocked pixel finish");
    }
    #[test]
    fn review_removed_gallery_anchor_uses_the_nearest_surviving_source() {
        let recent = |n: usize| Recent { dir: std::path::PathBuf::from(n.to_string()), aspect: 16.0/9.0, ..Default::default() };
        let before: Gallery = (0..12).map(recent).collect();
        let after: Gallery = (3..12).map(recent).collect();
        let scroll = before.0.rects[0].top() + 17.25;
        let moved = anchored_scroll(&before, &after, scroll).expect("the nearest surviving neighbor anchors the view");
        assert_eq!(moved, after.0.rects[0].top() + 17.25);
    }
}

#[cfg(test)]
mod usage_pill_tests {
    /// Round 8: the pill says the processor and graphics card shares, the processor alone where the graphics card's is not known.
    #[test]
    fn the_usage_pill_says_cpu_and_gpu_never_memory() {
        assert_eq!(super::usage_words(3.4, Some(12.6)), "CPU 3 % · GPU 13 %");
        assert_eq!(super::usage_words(3.4, None), "CPU 3 %");
        assert!(!super::usage_words(3.4, Some(1.0)).contains("MB"));
    }
}

#[cfg(test)]
mod head_tests {
    use super::*;

    /// Review of 2b8b3f69: in the default look the background's dots ran under the tabs as strongly as under the page, and the small names on them were
    /// harder to read than on the solid band there was before. Under a sheet's head the pattern is soft, less than half what it is under the page, and
    /// still there: the head is the page's ground going on, not a band laid over it.
    #[test]
    fn the_grounds_pattern_is_soft_under_a_sheets_head() {
        let (w, h) = (704usize, 446usize);
        // Hard stripes eight pixels wide: no background is harder on words.
        let stripes = egui::ColorImage::new([w, h], (0..w * h).map(|i| Color32::from_gray(if i % w / 8 % 2 == 0 { 30 } else { 190 })).collect());
        let facts = Facts { sheet: Some(Sheet::Settings), sheet_title: "Settings".into(), ..Facts::default() };
        let px = crate::overlay::orbit::ground::with_picture(stripes, || {
            let mut canvas = crate::overlay::Canvas::zoomed(w as u32, h as u32, 1.0);
            canvas.paint(0.0, |p| paint(p, Zone::SheetBack, vec2(w as f32, h as f32), &facts, None, None)).to_vec()
        });
        // Between the darkest and the brightest along a row, clear of the corners: at the head's top edge above its tabs, and under the page.
        let swing = |y: usize| {
            let row: Vec<u8> = (120..600).map(|x| px[(y * w + x) * 4 + 1]).collect();
            *row.iter().max().unwrap() as i32 - *row.iter().min().unwrap() as i32
        };
        let (head, page) = (swing(3), swing(SHEET_HEAD as usize + 80));
        assert!(page >= 150, "the picture as it is under the page: {page}");
        assert!(head * 5 <= page * 2, "soft under the tabs: {head} of {page}");
        assert!(head * 8 >= page, "and still the same ground: {head} of {page}");
        // One colour over another is what painting the one, then the other gives.
        assert_eq!(look::over(Color32::from_rgb(100, 50, 0), Color32::from_rgba_premultiplied(20, 40, 60, 51)), Color32::from_rgb(100, 80, 60));
        assert_eq!(look::over(Color32::from_rgb(9, 9, 9), Color32::TRANSPARENT), Color32::from_rgb(9, 9, 9));
    }
}

#[cfg(test)]
mod squircle_tests {
    use super::*;

    /// What `draw` paints on a part of 168 by 121 units, two pixels a unit (a side tile's picture in a headset).
    fn painted(draw: impl Fn(&Painter)) -> Vec<u8> {
        let mut canvas = crate::overlay::Canvas::zoomed(336, 242, 2.0);
        canvas.paint(0.0, |p| draw(p)).to_vec()
    }

    /// A tile's corner is the window's own (Enzo, batch 1208: "use squircles on the overlay tiles, like on the desktop window"): the very outline
    /// `orbiters_ui::widgets::frame` fills, not a second likeness of it; a ring on the tile, the wash over it and a row of another size follow the same curve; a
    /// pill and a mark keep their round corners, as the window's buttons do; and the retro look keeps its hard ones.
    #[test]
    fn a_tile_has_the_windows_squircle_and_what_follows_it_does_too() {
        let white = Color32::WHITE;
        let tile = Rect::from_min_size(pos2(8.0, 8.0), vec2(84.0, 60.0));
        for (rect, r) in [(tile, look::TILE_RADIUS), (tile.expand2(vec2(30.0, 10.0)), look::CARD_RADIUS), (Rect::from_min_size(pos2(8.0, 8.0), vec2(150.0, 44.0)), look::ROW_RADIUS), (Rect::from_min_size(pos2(8.0, 8.0), vec2(40.0, 40.0)), 7.0)] {
            let ours = painted(|p| p.tile_filled(rect, look::radius(r), white));
            // A corner is kept in whole units: the window's frame of that corner.
            let whole = f32::from(look::radius(r).nw);
            assert!(ours == painted(|p| widgets::frame(p, rect, whole, white)), "{r}: the window's frame, pixel for pixel");
            assert!(ours != painted(|p| { p.rect_filled(rect, look::radius(r), white); }), "{r}: not the round corner it was");
            // A ring, however its line was said to lie on the tile's rectangle, is the window's line inside the tile's outline.
            let stroke = Stroke::new(2.0, white);
            let line = painted(|p| orbiters_ui::paint::stroke_squircle(p, rect, theme::squircle(whole), stroke));
            assert!(painted(|p| p.tile_stroke(rect.shrink(1.0), look::radius(r), stroke, egui::StrokeKind::Middle)) == line, "{r}: a ring on the middle of its line");
            assert!(painted(|p| p.tile_stroke(rect, look::radius(r), stroke, egui::StrokeKind::Inside)) == line, "{r}: a ring inside");
            // And it lies on the tile: nowhere is the ring lit where the tile is not.
            for (i, (ring, fill)) in line.chunks_exact(4).zip(ours.chunks_exact(4)).enumerate() {
                assert!(ring[3] <= fill[3].saturating_add(40), "{r}: the ring leaves the tile at pixel {i}: {} over {}", ring[3], fill[3]);
            }
        }
        // A pill, whatever its height comes to in whole units, a mark and a plain rectangle are egui's own.
        for (rect, corners) in [35.0, 34.9, 34.4, 33.0, 26.0].map(|h| (Rect::from_min_size(pos2(8.0, 8.0), vec2(120.0, h)), look::radius(h / 2.0))).into_iter().chain([(tile, look::radius(4.0)), (tile, look::radius(6.0)), (tile, look::radius(0.0))]) {
            assert!(painted(|p| p.tile_filled(rect, corners, white)) == painted(|p| { p.rect_filled(rect, corners, white); }), "{rect:?} {corners:?}");
            let stroke = Stroke::new(1.5, white);
            assert!(painted(|p| p.tile_stroke(rect, corners, stroke, egui::StrokeKind::Inside)) == painted(|p| { p.rect_stroke(rect, corners, stroke, egui::StrokeKind::Inside); }), "{rect:?} {corners:?}");
        }
        // One corner alone (a picture's foot, the Quick Menu's back): that corner the squircle, the others square.
        let foot = egui::CornerRadius { nw: 0, ne: 0, sw: 10, se: 10 };
        let ours = painted(|p| p.tile_filled(tile, foot, white));
        assert!(ours == painted(|p| orbiters_ui::paint::fill_convex(p, &orbiters_ui::paint::squircle_points_corners(tile, [0.0, 0.0, theme::squircle(10.0), theme::squircle(10.0)]), |_| white)));
        assert!(ours != painted(|p| { p.rect_filled(tile, foot, white); }));
        // The retro look's corners stay hard.
        let retro = OrbitSettings { theme: MenuLook::Retro, ..Default::default() };
        with_render_style(retro, || {
            assert!(painted(|p| p.tile_filled(tile, look::radius(look::TILE_RADIUS), white)) == painted(|p| { p.rect_filled(tile, look::radius(look::TILE_RADIUS), white); }));
        });
    }

    /// A part kept from an earlier opening paints only the tiles of its picture that changed, over what it showed. A squircle is a fan of long thin
    /// triangles from its middle, which those tiles cut anywhere: painted so, piece by piece, it is the very picture a new part paints whole. (A kept
    /// part's picture was once 3 of 255 off a new one's under a loaded machine, in `a_kept_part_is_a_level_or_two_off_a_new_one...`: not from here.)
    #[test]
    fn a_squircle_painted_again_on_a_kept_part_is_a_new_parts() {
        let stroke = Stroke::new(2.0, Color32::from_rgb(0, 220, 110));
        let first = |p: &Painter| {
            p.tile_filled(Rect::from_min_size(pos2(8.0, 8.0), vec2(150.0, 100.0)), look::radius(look::CARD_RADIUS), Color32::from_rgb(40, 20, 90));
        };
        let then = |p: &Painter| {
            p.tile_filled(Rect::from_min_size(pos2(8.0, 8.0), vec2(150.0, 100.0)), look::radius(look::CARD_RADIUS), Color32::from_rgb(40, 20, 90));
            let tile = Rect::from_min_size(pos2(21.3, 17.6), vec2(84.0, 60.0));
            p.tile_filled(tile, look::radius(look::TILE_RADIUS), Color32::from_rgba_unmultiplied(0, 220, 110, 96));
            p.tile_stroke(tile, look::radius(look::TILE_RADIUS), stroke, egui::StrokeKind::Inside);
            p.tile_filled(Rect::from_min_size(pos2(60.0, 84.0), vec2(90.0, 20.0)), egui::CornerRadius { nw: 0, ne: 0, sw: 9, se: 9 }, Color32::from_rgba_unmultiplied(255, 255, 255, 40));
        };
        let new = painted(then);
        let mut kept = crate::overlay::Canvas::zoomed(336, 242, 2.0);
        kept.paint(0.0, |p| first(p));
        assert!(kept.paint(0.0, |p| then(p)) == new.as_slice(), "over what it showed: a new part's picture");
        kept.paint(0.0, |p| first(p));
        assert!(kept.paint(0.0, |p| then(p)) == new.as_slice(), "and again, back from the other");
    }

    /// On a screen the Quick Menu's back runs beside its corner tiles: the same curve, wider by the backing round them, so no round corner shows round a tile's.
    #[test]
    fn the_quick_menus_back_follows_its_corner_tiles() {
        let panel = Rect::from_min_size(Pos2::ZERO, vec2(84.0, 60.5));
        let back = painted(|p| wing_backing(p, Zone::WingWorlds, panel));
        let tile = panel.shrink(zones::WING_BLEED);
        let tile_px = painted(|p| p.tile_filled(tile, look::radius(look::TILE_RADIUS), Color32::WHITE));
        // The tile lies within its back everywhere, and along the corner's diagonal the back shows round it by about the backing's width, as on the sides.
        for (i, (back, tile)) in back.chunks_exact(4).zip(tile_px.chunks_exact(4)).enumerate() {
            assert!(tile[3] <= back[3].saturating_add(8), "the tile leaves its back at pixel {i}");
        }
        let first_lit = |px: &[u8]| (0..120).find(|d| px[(d * 336 + d) * 4 + 3] > 127).expect("lit on the diagonal") as f32 / 2.0;
        let (of_back, of_tile) = (first_lit(&back), first_lit(&tile_px));
        let gap = (of_tile - of_back) * std::f32::consts::SQRT_2;
        assert!((zones::WING_BLEED - 1.0..=zones::WING_BLEED + 1.5).contains(&gap), "the back shows {gap} units round the tile's corner, {} on its sides", zones::WING_BLEED);
        // The other corners of that part are square: the tiles side by side make one plate.
        assert!(back[(60 * 336 + 167) * 4 + 3] == 255 && back[(120 * 336 + 1) * 4 + 3] == 255 && back[(336 + 167) * 4 + 3] == 255);
    }

    /// B1210: the quick video tile has distinct states (idle, starting, recording with elapsed seconds, stopping),
    /// is gated by `HERE.video_recording`, and never replaces `CameraRecord` (3D scene recording).
    #[test]
    fn camera_video_tile_states_and_caption() {
        use crate::state::VideoRecState;
        for desktop in [true, false] {
            let mut f = Facts { desktop, camera: CameraNow { kit: Some(true), ..Default::default() }, ..Facts::default() };
            assert_eq!(needed(Zone::CameraVideo, &f), orbiters_core::here::HERE.video_recording);
            // Idle: pressable Action::CameraVideo.
            let idle_items = items(Zone::CameraVideo, Zone::CameraVideo.units().size(), &f);
            assert_eq!(idle_items.len(), 1);
            assert_eq!(idle_items[0].action, Action::CameraVideo);
            assert!(caption(Action::CameraVideo, &f).is_some());
            // Recording: still pressable to stop, and paints cleanly.
            f.camera.video_state = VideoRecState::Recording;
            f.camera.video_seconds = 18;
            let rec_items = items(Zone::CameraVideo, Zone::CameraVideo.units().size(), &f);
            assert_eq!(rec_items[0].action, Action::CameraVideo);
            let _ = painted(|p| paint(p, Zone::CameraVideo, Zone::CameraVideo.units().size(), &f, None, None));
            // The microphone is a button of its own on it (batch 1246).
            f.camera.mic = Some(crate::state::VideoMic::On);
            let with_mic = items(Zone::CameraVideo, Zone::CameraVideo.units().size(), &f);
            assert_eq!(with_mic.iter().map(|i| i.action).collect::<Vec<_>>(), [Action::CameraVideo, Action::VideoMic]);
            assert!(!with_mic[1].rect.contains(with_mic[0].rect.center()));
            f.camera.mic = None;
            // Stopping: non-pressable Action::Idle so double-clicks cannot interfere.
            f.camera.video_state = VideoRecState::Stopping;
            let stop_items = items(Zone::CameraVideo, Zone::CameraVideo.units().size(), &f);
            assert_eq!(stop_items[0].action, Action::Idle);
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_game_without_shared_textures_shows_the_camera_notice_alone() {
        let facts = Facts { mac: true, desktop: true, ..Facts::default() };
        let camera = Rect::from_min_size(pos2(332., 185.), vec2(616., 350.));
        let placed = crate::overlay::orbit::zones::camera_on_screen(camera, vec2(1280., 720.));
        let shown: Vec<_> = placed.iter().filter(|part| needed(part.zone, &facts)).collect();
        assert_eq!(shown.iter().map(|part| part.zone).collect::<Vec<_>>(), [Zone::CameraCaption]);
        assert!(!needed(Zone::CameraVideo, &facts));
        assert_eq!(camera_words(&facts).unwrap().1, tr("Video and 3D pictures are unavailable for this game."));
        let part = shown[0];
        let (width, height) = (part.rect.width().ceil() as u32, part.rect.height().ceil() as u32);
        let mut canvas = crate::overlay::Canvas::zoomed(width, height, part.unit);
        let rgba = canvas.paint(0., |painter| paint(painter, part.zone, part.logical(), &facts, None, None));
        let picture = image::RgbaImage::from_raw(width, height, rgba.to_vec()).unwrap();
        let cache = crate::pages::cache_root();
        std::fs::create_dir_all(&cache).unwrap();
        let path = cache.join("mac-camera-notice.png");
        picture.save(&path).unwrap();
        println!("{}", path.display());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_camera_tools_fit_the_game_before_the_first_stream_frame() {
        use crate::overlay::orbit::{desktop_mac::panel, zones};
        let camera = CameraNow { kit: Some(true), engine_video: true, framing_open: true, ..Default::default() };
        let facts = Facts { desktop: true, mac: true, mac_camera: true, camera, ..Facts::default() };
        let recorded = vec2(1662., 1080.);
        let retina = vec2(2940., 1912.);
        let small = vec2(1280., 720.);
        let rim = Rect::from_min_max(pos2(656.8, 490.4), pos2(2283.8, 1421.6));
        for (client, camera) in [
            (retina, rim),
            (recorded, Rect::from_min_max(rim.min * (1080. / 1912.), rim.max * (1080. / 1912.))),
            (recorded * 2., Rect::from_min_max(rim.min * (2160. / 1912.), rim.max * (2160. / 1912.))),
            (small, Rect::from_min_size(pos2(332., 185.), vec2(616., 350.))),
            (small, Rect::from_min_size(pos2(5., 185.), vec2(616., 350.))),
            (small, Rect::from_min_size(pos2(659., 185.), vec2(616., 350.))),
        ] {
            let placed = zones::camera_on_screen(camera, client);
            let mut shown = Vec::new();
            let mut picture = image::RgbaImage::new(client.x as u32, client.y as u32);
            for zone in [Zone::CameraVideo, Zone::CameraFraming, Zone::CameraTimer, Zone::CameraPeople, Zone::CameraWorld, Zone::CameraRecord,
                Zone::CameraQr, Zone::CameraLinks, Zone::CameraFirstPerson, Zone::CameraClose, Zone::CameraFramingPicker, Zone::CameraShareDesk, Zone::CameraKitDemo, Zone::CameraKitAdd, Zone::CameraTranslate] {
                let part = placed.iter().find(|part| part.zone == zone).unwrap_or_else(|| panic!("{zone:?} missing at {camera:?} in {client:?}"));
                let rect = part.rect;
                assert!(Rect::from_min_size(Pos2::ZERO, client).contains_rect(rect) && !rect.intersects(camera));
                if matches!(zone, Zone::CameraVideo | Zone::CameraFraming) {
                    assert!(needed(zone, &facts));
                }
                if zone == Zone::CameraFirstPerson {
                    assert!(needed(zone, &facts));
                    assert_eq!(items(zone, part.logical(), &facts)[0].action, Action::CameraFirstPerson);
                }
                if zone == Zone::CameraClose {
                    assert!(needed(zone, &facts));
                    assert_eq!(items(zone, part.logical(), &facts)[0].action, Action::CameraDismiss);
                }
                if !needed(zone, &facts) {
                    continue;
                }
                assert!(shown.iter().all(|other| !rect.intersects(*other)));
                shown.push(rect);
                if client == recorded {
                    let (width, height) = (rect.width() as u32, rect.height() as u32);
                    let mut canvas = crate::overlay::Canvas::zoomed(width, height, part.unit);
                    let rgba = canvas.paint(0., |painter| paint(painter, zone, part.logical(), &facts, None, None));
                    let tile = image::RgbaImage::from_raw(width, height, rgba.to_vec()).unwrap();
                    image::imageops::overlay(&mut picture, &tile, rect.left() as i64, rect.top() as i64);
                }
            }
            assert!(panel::uncovering(&shown, client).into_iter().all(|kept| kept));
            if client == recorded {
                let cache = crate::pages::cache_root();
                std::fs::create_dir_all(&cache).unwrap();
                let path = cache.join("mac-camera.png");
                picture.save(&path).unwrap();
                println!("{}", path.display());
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn video_tools_for_the_home_game() {
        let camera = CameraNow { kit: Some(true), engine_video: true, framing_open: true, framing: orbiters_core::video::FramingGuide::Ratio9x16, ..Default::default() };
        let corner = Corner { record: Some(RecordPill { recording: false, seconds: 0, mic: Some(crate::state::VideoMic::Off) }), ..Default::default() };
        let facts = Facts { desktop: true, camera, corner, sheet: Some(Sheet::Pictures), ..Facts::default() };
        let cache = crate::pages::cache_root();
        std::fs::create_dir_all(&cache).unwrap();
        for (zone, size, name) in [
            (Zone::CameraVideo, Zone::CameraVideo.units().size(), "video-tile.png"),
            (Zone::CameraFramingPicker, Vec2::from(framing_picker::DESK_PICKER_SIZE), "video-guide.png"),
            (Zone::SheetCorner, corner_place(&facts, 704.).unwrap().size(), "video-pill.png"),
        ] {
            if zone == Zone::SheetCorner {
                assert!(items(zone, size, &facts).iter().any(|item| item.action == Action::RecordView));
            } else {
                assert!(needed(zone, &facts));
            }
            if zone == Zone::CameraFramingPicker {
                assert!(items(zone, size, &facts).iter().any(|item| item.action == Action::FramingCropToggle));
            }
            let (width, height) = (size.x.ceil() as u32, size.y.ceil() as u32);
            let mut canvas = crate::overlay::Canvas::zoomed(width, height, 1.);
            let rgba = canvas.paint(0., |painter| paint(painter, zone, size, &facts, None, None));
            image::save_buffer(cache.join(name), rgba, width, height, image::ColorType::Rgba8).unwrap();
        }
    }

    /// B1210: the framing picker exposes None, all 5 Social Media presets, all 5 Broadcast & Film presets,
    /// the Crop video to guide toggle, and CameraGuide is click-through and shown only when a guide is active.
    #[test]
    fn framing_picker_lists_all_ten_guides_none_and_crop_toggle() {
        use orbiters_core::video::FramingGuide;
        let mut f = Facts { desktop: true, camera: CameraNow { kit: Some(true), ..Default::default() }, ..Facts::default() };
        assert!(!needed(Zone::CameraGuide, &f));
        assert!(!needed(Zone::CameraFramingPicker, &f));
        assert!(Zone::CameraGuide.passes_clicks());

        f.camera.framing = FramingGuide::Ratio9x16;
        f.camera.framing_open = true;
        assert!(needed(Zone::CameraGuide, &f));
        assert!(needed(Zone::CameraFramingPicker, &f));

        for size in [
            vec2(framing_picker::DESK_PICKER_SIZE[0], framing_picker::DESK_PICKER_SIZE[1]),
            Zone::CameraFramingPicker.units().size(),
        ] {
            let its = items(Zone::CameraFramingPicker, size, &f);
            let bounds = Rect::from_min_size(Pos2::ZERO, size);
            for item in &its {
                assert!(bounds.expand(0.5).contains_rect(item.rect), "item {:?} overflows picker {size:?}: {:?}", item.action, item.rect);
            }
            for g in FramingGuide::ALL {
                assert!(its.iter().any(|i| i.action == Action::FramingSet(g)), "missing guide {g:?} in picker {size:?}");
            }
            assert_eq!(
                its.iter().any(|i| i.action == Action::FramingCropToggle),
                orbiters_core::here::HERE.video_recording,
                "crop toggle follows video_recording capability"
            );
            // Paints cleanly in both Desktop and VR picker sizes.
            let _ = painted(|p| paint(p, Zone::CameraFramingPicker, size, &f, Some(1), None));
        }
        // Guide overlay paints cleanly for every guide at 16:9 and 4:3.
        for g in FramingGuide::ALL {
            f.camera.framing = g;
            for aspect in [16.0 / 9.0, 4.0 / 3.0] {
                f.camera.aspect = aspect;
                let _ = painted(|p| paint(p, Zone::CameraGuide, vec2(320.0, 180.0), &f, None, None));
            }
        }
    }

    /// Batch 1214 item 17: with "Show record button in overlay" on, a record button floats above every page, only the bug (batch 1235) further left,
    /// left of Free space (Enzo's place, img 02): round at rest, its time while a video records; a press is `RecordView`. Off: none.
    #[test]
    fn record_button_floats_left_of_free_space_when_the_setting_is_on() {
        if !orbiters_core::osc::VRCHAT_RUNS_HERE {
            return;
        }
        use orbiters_i18n::{in_language, Language};
        let _alone = crate::overlay::orbit::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        for lang in Language::ALL {
            in_language(lang, || {
                for desktop in [false, true] {
                    let off = Facts {
                        desktop,
                        sheet: Some(Sheet::Pictures),
                        sheet_title: "Media".into(),
                        free_space_bytes: 2_362_232_013,
                        corner: Corner { cpu_percent: Some(3.0), gpu_percent: Some(7.0), ..Default::default() },
                        ..Facts::default()
                    };
                    let place = corner_place(&off, 704.0).expect("corner floats");
                    assert!(corner_float_items(&off, place.width(), place.height()).iter().all(|i| i.action != Action::RecordView), "{lang:?}: off, no button");
                    for recording in [false, true] {
                        let on = Facts { corner: Corner { record: Some(RecordPill { recording, seconds: 75, mic: Some(crate::state::VideoMic::On) }), ..off.corner.clone() }, ..off.clone() };
                        let place = corner_place(&on, 704.0).expect("corner floats");
                        let pills = corner_float_items(&on, place.width(), place.height());
                        let rec = pills.iter().find(|i| i.action == Action::RecordView).expect("record button");
                        let free = pills.iter().find(|i| i.action == Action::FreeSpace).expect("Free space chip");
                        assert!(pills.iter().all(|i| matches!(i.action, Action::Problem | Action::VideoMic) || i.rect.left() >= rec.rect.left()), "{lang:?} desktop={desktop}: only the bug and the microphone further left");
                        assert!(pills.iter().any(|i| i.action == Action::VideoMic), "{lang:?} desktop={desktop}: the microphone has its room");
                        assert!((free.rect.left() - rec.rect.right() - CORNER_GAP).abs() < 0.1, "{lang:?} desktop={desktop}: just left of Free space");
                        assert!(rec.rect.left() >= -0.5, "{lang:?} desktop={desktop}: inside its part");
                        if recording {
                            assert!(rec.rect.width() > rec.rect.height() + 4.0, "its time shows while it records");
                            let said = caption(Action::RecordView, &on).expect("a caption");
                            assert!(said.1.contains("1:15"), "{lang:?}: {said:?}");
                        } else {
                            assert!((rec.rect.width() - rec.rect.height()).abs() < 0.1, "round at rest");
                        }
                    }
                }
            });
        }
    }

    /// Batch 1212 item 1: Free space chip sits in Zone::SheetCorner immediately left of the status chip,
    /// shows formatted bytes when non-zero (icon-only when zero), drops its amount first on a narrow line
    /// while keeping the icon, and paints cleanly in rest/hover/active states in both Modern and Retro looks.
    #[test]
    fn free_space_chip_above_page_narrow_fallback_and_active_state() {
        if !crate::controller::vrchat_cache::HERE {
            return;
        }
        use orbiters_core::settings::MenuLook;
        use orbiters_i18n::{in_language, Language};
        let _alone = crate::overlay::orbit::flows::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        for lang in Language::ALL {
            in_language(lang, || {
                for desktop in [false, true] {
                    // Normal width with freeable bytes: full pill with amount immediately left of status chip.
                    let f = Facts {
                        desktop,
                        sheet: Some(Sheet::Pictures),
                        sheet_title: "Media".into(),
                        free_space_bytes: 2_362_232_013, // ~2.2 GB
                        corner: Corner { cpu_percent: Some(3.0), gpu_percent: Some(7.0), ..Default::default() },
                        ..Facts::default()
                    };
                    let place = corner_place(&f, 704.0).expect("corner floats");
                    let pills = corner_float_items(&f, place.width(), place.height());
                    let fs = pills.iter().find(|i| i.action == Action::FreeSpace).expect("Free space chip");
                    let status = pills.iter().find(|i| i.action == Action::ServiceStatus).expect("status chip");
                    assert_eq!(fs.look, Look::FreeSpacePill { compact: false }, "{lang:?} desktop={desktop}");
                    assert!((status.rect.left() - fs.rect.right() - CORNER_GAP).abs() < 0.1);
                    assert!(fs.rect.width() > fs.rect.height() + 4.0, "shows formatted amount");

                    // Zero bytes: icon-only pill.
                    let zero = Facts { free_space_bytes: 0, ..f.clone() };
                    let place_z = corner_place(&zero, 704.0).expect("corner floats");
                    let pills_z = corner_float_items(&zero, place_z.width(), place_z.height());
                    let fs_z = pills_z.iter().find(|i| i.action == Action::FreeSpace).expect("Free space chip");
                    assert_eq!(fs_z.look, Look::FreeSpacePill { compact: true }, "{lang:?} desktop={desktop}");
                    assert!((fs_z.rect.width() - fs_z.rect.height()).abs() < 0.1);

                    // Narrow head width (too short for status + usage + full amount, fits icon-only): drops amount first.
                    let status_w = status.rect.width();
                    let mem_w = pills.iter().find(|i| i.action == Action::Footprint).map_or(0.0, |p| p.rect.width() + CORNER_GAP);
                    let h = head_button(&f).1;
                    let narrow_head = mem_w + status_w + CORNER_GAP + h + 14.0 + head_button(&f).1;
                    let place_n = corner_place(&f, narrow_head).expect("narrow corner floats");
                    let pills_n = corner_float_items(&f, place_n.width(), place_n.height());
                    let fs_n = pills_n.iter().find(|i| i.action == Action::FreeSpace).expect("Free space chip kept");
                    assert_eq!(fs_n.look, Look::FreeSpacePill { compact: true }, "{lang:?} desktop={desktop}: drops amount when narrow");
                    let status_n = pills_n.iter().find(|i| i.action == Action::ServiceStatus).expect("status chip kept");
                    assert!(!fs_n.rect.intersects(status_n.rect));
                }
            });
        }
        // Paints cleanly in rest, hover, and active (Sheet::FreeSpace) states in both Modern and Retro looks.
        for look in [MenuLook::Modern, MenuLook::Retro] {
            set_style(&OrbitSettings { theme: look, ..Default::default() });
            for sheet in [Sheet::Pictures, Sheet::FreeSpace] {
                let f = Facts { desktop: true, sheet: Some(sheet), sheet_title: "Free space".into(), free_space_bytes: 2_362_232_013, ..Facts::default() };
                let place = corner_place(&f, 704.0).unwrap();
                let _ = painted(|p| paint(p, Zone::SheetCorner, place.size(), &f, None, None));
                let _ = painted(|p| paint(p, Zone::SheetCorner, place.size(), &f, Some(1), None));
            }
        }
        set_style(&OrbitSettings::default());
    }

    /// Batch 1213: with a purple accent chosen, Worlds in 3D and Fast walk turned purple beside the other tiles, which keep their colours. Every tile, tab and
    /// sheet head that is a tool's keeps its own colour whatever the accent: only what is lit or chosen takes the accent.
    #[test]
    fn a_tools_colour_does_not_follow_the_accent() {
        let tools = [
            Action::Worlds, Action::Talk, Action::FastWalk, Action::Pictures, Action::Social, Action::PublicAvatars, Action::Translate, Action::CameraVideo,
            Action::QuitAll, Action::All, Action::Page(Target::Instances), Action::Page(Target::YouTube), Action::Page(Target::Music), Action::Page(Target::Qr),
            Action::Page(Target::States), Action::Page(Target::Tracking), Action::Page(Target::Light), Action::Page(Target::Call),
        ];
        let under = |accent: [u8; 3]| {
            look::choose(accent, false, false);
            let tints: Vec<Color32> = tools.iter().map(|&a| tool_tint(a)).collect();
            let heads: Vec<Color32> = [Sheet::Worlds, Sheet::Pictures, Sheet::Instances, Sheet::Results, Sheet::Tracking, Sheet::All]
                .into_iter()
                .map(|sheet| sheet_mark(&Facts { sheet: Some(sheet), ..Default::default() }).1)
                .collect();
            (tints, heads)
        };
        let green = under([0x00, 0xda, 0x6d]);
        let purple = under([0xbd, 0x4b, 0xf0]);
        look::choose([0x00, 0xda, 0x6d], false, false);
        for (i, (a, b)) in green.0.iter().zip(&purple.0).enumerate() {
            assert_eq!(a, b, "{:?} took the accent's colour", tools[i]);
        }
        assert_eq!(green.1, purple.1, "a sheet's head took the accent's colour");
        assert_eq!(tool_tint(Action::Worlds), theme::OK, "Worlds in 3D is green");
        assert_eq!(tool_tint(Action::FastWalk), theme::OK, "Fast walk is green");
    }

    /// Batch 1213 item 3 (Enzo: "a huge button with overflowing text [...] put this button [...] with smaller text and bending a bit around the top of the wheel"):
    /// hidden, the wheel's Show is a short band along the top of VRChat's wheel, just off its rim where the ring's cells start, centred on its top; its words whole
    /// in every language, smaller than the pill's, within the band; and what is painted stays on the band, nothing in its corners.
    #[test]
    fn the_wheels_show_bends_along_the_top_of_the_wheel_in_every_language() {
        let ring = zones::WHEEL_SHOW;
        assert_eq!(ring.inner, zones::RING_INNER, "attached to the wheel as the ring's cells are");
        assert!(ring.from == -ring.to, "centred on the wheel's top");
        let show = zones::wheel_show(None).expect("in a headset");
        assert!(zones::is_wheel_show(&show));
        assert!(show.rect.bottom() < 0.0 && show.rect.top() > -(zones::RING_OUTER), "over the wheel's top, nearer it than the ring's outer edge: {:?}", show.rect);
        for client in [vec2(1280.0, 720.0), vec2(1920.0, 1080.0), vec2(1000.0, 1000.0)] {
            let placed = zones::wheel_show(Some(client)).expect("on a screen");
            assert!(zones::is_wheel_show(&placed), "{client:?}: {:?}", placed.logical());
        }
        let size = show.logical();
        let (w, h) = (size.x as u32, size.y as u32);
        let facts = Facts { hidden: true, peek: true, ..Default::default() };
        let center = -ring.bounds().min.to_vec2();
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::in_language(language, || {
                let mut canvas = crate::overlay::Canvas::new(w, h);
                let mut said = None;
                let pixels = canvas
                    .paint(0.0, |p| {
                        said = Some(wheel_show_text(p));
                        paint(p, Zone::WheelHide, size, &facts, None, None)
                    })
                    .to_vec();
                let (words, font, long) = said.unwrap();
                assert_eq!(words, tr("Show Orbiters"), "{language:?}: whole");
                assert!(font < 13.0, "{language:?}: smaller than the pill's 13");
                let radius = (ring.inner + ring.outer) / 2.0;
                assert!(long + 26.0 <= radius * (ring.to - ring.from).to_radians() + 0.5, "{language:?}: within the band");
                // Nothing painted off the band: off its radii (a pixel of soft edge allowed), or past its ends.
                let mut stray = 0;
                for y in 0..h {
                    for x in 0..w {
                        let a = pixels[((y * w + x) * 4 + 3) as usize];
                        let r = (vec2(x as f32 + 0.5, y as f32 + 0.5) - center).length();
                        if a > 8 && (r < ring.inner - 2.0 || r > ring.outer + 2.0) {
                            stray += 1;
                        }
                    }
                }
                assert_eq!(stray, 0, "{language:?}: painted off the band");
                assert!(pixels.chunks_exact(4).filter(|px| px[3] > 200).count() > 1000, "{language:?}: painted");
            });
        }
    }
}

#[cfg(test)]
mod b1213_tests {
    use super::*;

    /// The alpha of what `item` paints at rest, pointed at and pressed, alone on a clear part a little larger than it, two pixels a unit.
    fn states(zone: Zone, item: &Item, facts: &Facts) -> ([Vec<u8>; 3], usize) {
        let pad = 6.0;
        let moved = Item { rect: Rect::from_min_size(pos2(pad, pad), item.rect.size()), ..*item };
        let (w, h) = (((item.rect.width() + pad * 2.0) * 2.0).ceil() as u32, ((item.rect.height() + pad * 2.0) * 2.0).ceil() as u32);
        let mut canvas = crate::overlay::Canvas::zoomed(w, h, 2.0);
        let mut paint = |hovered: bool, pressed: bool| -> Vec<u8> { canvas.paint(0.0, |p| draw(p, zone, &moved, facts, hovered, pressed)).chunks_exact(4).map(|px| px[3]).collect() };
        ([paint(false, false), paint(true, false), paint(true, true)], w as usize)
    }

    /// The owner, nightly.48 ("when hovering the top buttons it looks like the hover layers squircle doesn't match the button squircle borders"): the
    /// gallery's thin row drew a tile's back (its squircle, its accent ring when pointed) under its own pill. A page's head buttons, on every page and in the
    /// sheet's head, light and press inside the very outline they rest in: nothing pointed or pressed shows where the button at rest is clear.
    #[test]
    fn a_head_button_lights_and_presses_in_its_own_outline() {
        let base = Facts {
            recent: (0..4).map(|i| Recent { dir: PathBuf::from(format!("s{i}")), title: format!("World {i}"), state: String::new(), progress: None, picture: None, ..Default::default() }).collect(),
            n4n0: true,
            ..Default::default()
        };
        let sheets = [
            Sheet::All, Sheet::Pictures, Sheet::Instances, Sheet::Results, Sheet::Social, Sheet::Settings, Sheet::Tracking, Sheet::Mics, Sheet::Booster, Sheet::Closing,
            Sheet::Translate, Sheet::VideoHistory, Sheet::AvatarGun, Sheet::PublicAvatars, Sheet::FreeSpace, Sheet::ServiceStatus,
        ];
        let mut checked = 0;
        let mut wrong = Vec::new();
        for desktop in [false, true] {
            let mut cases: Vec<(String, Zone, Item, Facts)> = Vec::new();
            for sheet in sheets {
                let facts = Facts { sheet: Some(sheet), desktop, ..base.clone() };
                for item in sheet_items(sheet, &facts).into_iter().filter(|i| i.rect.top() < GALLERY_TOP) {
                    cases.push((format!("{sheet:?}"), Zone::Takeover, item, facts.clone()));
                }
                let head = Zone::SheetBack;
                for item in items(head, head.units().size(), &facts).into_iter().filter(|i| i.action != Action::Idle) {
                    cases.push((format!("{sheet:?}'s head"), head, item, facts.clone()));
                }
            }
            // The gallery's row as it also is: without the kit, and one of its buttons lit by its countdown.
            for facts in [Facts { no_kit: true, ..base.clone() }, Facts { countdown: Some(3), picture_mode: Some(PhotoMode::World), ..base.clone() }] {
                let facts = Facts { sheet: Some(Sheet::Pictures), desktop, ..facts };
                for item in sheet_items(Sheet::Pictures, &facts).into_iter().filter(|i| i.rect.top() < GALLERY_TOP) {
                    cases.push(("Pictures, another state".into(), Zone::Takeover, item, facts.clone()));
                }
            }
            for (on, zone, item, facts) in cases {
                let ([rest, pointed, pressed], _) = states(zone, &item, &facts);
                // A button with a surface at rest: most of its rectangle covered.
                let covered = rest.iter().filter(|a| **a > 100).count();
                if covered * 2 < rest.len() / 2 {
                    continue;
                }
                checked += 1;
                for (state, px) in [("pointed", &pointed), ("pressed", &pressed)] {
                    let outside = rest.iter().zip(px.iter()).filter(|(r, s)| **r < 8 && **s > 64).count();
                    if outside > 0 {
                        wrong.push(format!("{on} ({}), {:?} {state}: {outside} pixels outside its outline", if desktop { "desktop" } else { "headset" }, item.look));
                    }
                }
            }
        }
        assert!(checked >= 20, "head buttons with a surface checked: {checked}");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The owner's picture of the gallery's head, nightly.48: pointed, "3D picture of this world" showed a lit pill inside an accent squircle, two outlines
    /// at once. Every shape a head button draws over its whole rectangle, at rest, pointed and pressed, is one outline: the same kind, the same corners.
    #[test]
    fn a_head_button_draws_one_outline_in_every_state() {
        fn outlines(zone: Zone, item: &Item, facts: &Facts, hovered: bool, pressed: bool) -> Vec<String> {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 700.0))), ..Default::default() };
            ctx.run_ui(input(), |_| {}).textures_delta.clear();
            orbiters_ui::follow(&ctx);
            let mut out = ctx.run_ui(input(), |ui| draw(ui.painter(), zone, item, facts, hovered, pressed));
            out.textures_delta.clear();
            let whole = |r: Rect| r.width() >= item.rect.width() - 4.0 && r.height() >= item.rect.height() - 4.0 && item.rect.expand(3.0).contains_rect(r);
            fn walk(shape: &Shape, whole: &dyn Fn(Rect) -> bool, out: &mut Vec<String>) {
                match shape {
                    Shape::Vec(list) => list.iter().for_each(|s| walk(s, whole, out)),
                    Shape::Rect(r) if whole(r.rect) => out.push(format!("rounded rect, corner {}", r.corner_radius.nw)),
                    Shape::Path(path) if path.closed && whole(path.visual_bounding_rect()) => out.push("squircle".into()),
                    _ => {}
                }
            }
            let mut found = Vec::new();
            out.shapes.iter().for_each(|c| walk(&c.shape, &whole, &mut found));
            found
        }
        let base = Facts { n4n0: true, ..Default::default() };
        let mut checked = 0;
        let mut wrong = Vec::new();
        for desktop in [false, true] {
            for facts in [base.clone(), Facts { no_kit: true, ..base.clone() }, Facts { countdown: Some(3), picture_mode: Some(PhotoMode::World), ..base.clone() }] {
                let facts = Facts { sheet: Some(Sheet::Pictures), desktop, ..facts };
                for item in sheet_items(Sheet::Pictures, &facts).into_iter().filter(|i| i.rect.top() < GALLERY_TOP) {
                    let mut kinds: Vec<String> = [(false, false), (true, false), (true, true)].into_iter().flat_map(|(h, p)| outlines(Zone::Takeover, &item, &facts, h, p)).collect();
                    kinds.sort();
                    kinds.dedup();
                    checked += 1;
                    if kinds.len() > 1 {
                        wrong.push(format!("{:?} ({}): {kinds:?}", item.look, if desktop { "desktop" } else { "headset" }));
                    }
                }
            }
        }
        assert!(checked >= 6, "head buttons checked: {checked}");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The owner, nightly.48: the wing's Now playing had YouTube's mark on its Copy link chip, which read as "open YouTube". It is a copy, and a tick once copied.
    #[test]
    fn the_copy_link_chip_shows_a_copy() {
        let glyphs = |facts: &Facts| -> Vec<String> {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(64.0, 64.0))), ..Default::default() };
            ctx.run_ui(input(), |_| {}).textures_delta.clear();
            orbiters_ui::follow(&ctx);
            let item = Item { action: Action::PlayingLink(Target::CopyPlaying), rect: Rect::from_min_size(pos2(8.0, 8.0), vec2(40.0, 40.0)), look: Look::PlayingChip };
            let mut out = ctx.run_ui(input(), |ui| draw(ui.painter(), Zone::WingPlaying, &item, facts, false, false));
            out.textures_delta.clear();
            fn walk(shape: &Shape, out: &mut Vec<String>) {
                match shape {
                    Shape::Vec(list) => list.iter().for_each(|s| walk(s, out)),
                    Shape::Text(t) => out.push(t.galley.job.text.clone()),
                    _ => {}
                }
            }
            let mut found = Vec::new();
            out.shapes.iter().for_each(|s| walk(&s.shape, &mut found));
            found
        };
        let waiting = glyphs(&Facts::default());
        assert!(waiting.iter().any(|t| t == icons::COPY), "{waiting:?}");
        assert!(!waiting.iter().any(|t| t.contains(icons::YOUTUBE_LOGO)), "{waiting:?}");
        let copied = glyphs(&Facts { playing_link_copied: true, ..Facts::default() });
        assert!(copied.iter().any(|t| t == icons::CHECK), "{copied:?}");
    }
}

/// Batch 1227 D: the camera tools' OSC warning, in the caption under them (the owner asked for it by name).
#[cfg(test)]
mod camera_osc_words {
    use super::*;

    #[test]
    fn with_vrchat_s_osc_off_the_caption_says_where_to_turn_it_on() {
        let mut facts = Facts::default();
        facts.camera.osc_off = Some(OscOff::Vrchat);
        let (head, line) = camera_words(&facts).unwrap();
        assert_eq!((head.as_str(), line.as_str()), (tr("N4N0 needs VRChat's OSC"), tr("Turn it on in VRChat: Action Menu, Options, OSC, Enabled. Without it, camera tools and avatar buttons do nothing.")));
        facts.camera.osc_off = Some(OscOff::Orbiters);
        assert_eq!(camera_words(&facts).unwrap(), osc_off_words(OscOff::Orbiters));
        facts.camera.osc_off = None;
        assert_eq!(camera_words(&facts), None, "only in that case");
    }

    #[test]
    fn the_warning_follows_what_the_service_says_and_nothing_while_vrchat_is_not_running() {
        let mut snap = crate::state::Snapshot::new(Default::default());
        snap.settings.osc.enabled = true;
        snap.osc.vrchat_silent = true;
        assert_eq!(osc_off_of(&snap), None, "VRChat not running");
        snap.vrchat.running = true;
        assert_eq!(osc_off_of(&snap), Some(OscOff::Vrchat));
        snap.osc.vrchat_silent = false;
        assert_eq!(osc_off_of(&snap), None, "clears by itself once OSC speaks");
        snap.settings.osc.enabled = false;
        assert_eq!(osc_off_of(&snap), Some(OscOff::Orbiters));
    }

    /// Batch 1227 round 5: with another program on VRChat's OSC port, the warning names the port and says to close it, without
    /// claiming VRChat's OSC is off (VRChat may have it on and be unable to use it).
    #[test]
    fn another_program_on_vrchat_s_port_is_named_without_calling_osc_off() {
        let mut snap = crate::state::Snapshot::new(Default::default());
        snap.settings.osc.enabled = true;
        snap.vrchat.running = true;
        snap.osc.vrchat_silent = true;
        snap.osc.vrchat_port_taken = Some(9000);
        assert_eq!(osc_off_of(&snap), Some(OscOff::VrchatPortTaken(9000)));
        let (_, line) = osc_off_words(OscOff::VrchatPortTaken(9000));
        assert!(line.contains("9000"), "{line}");
        let (_, short) = osc_off_short(OscOff::VrchatPortTaken(9000));
        assert!(short.contains("9000"), "{short}");
        snap.osc.vrchat_silent = false;
        assert_eq!(osc_off_of(&snap), None, "a held port alone says nothing while VRChat's OSC is heard");
    }
}

/// Batch 1227 D round 2: the camera's parts with the avatar wearing no N4N0, where the screenshots lay them, against VRChat's panel.
#[cfg(test)]
mod no_n4n0_layout {
    use super::*;
    use crate::overlay::orbit::zones::{self, Zone, CAMERA_HALF};

    /// Laid over VRChat's panel on purpose: the scan's and the lining up's corners round its picture, Reposition's markers on it.
    fn over_the_panel(zone: Zone) -> bool {
        matches!(zone, Zone::CameraGuide | Zone::CameraScan | Zone::CameraLineUp | Zone::CameraPattern)
    }

    #[test]
    fn no_name_or_button_lies_on_vrchat_s_panel_in_any_scene_or_language() {
        // VRChat's camera panel with its rim, in its units (as the screenshots' stand-in draws it).
        let panel = egui::Rect::from_min_max(egui::pos2(-CAMERA_HALF[0] - 5.0, -CAMERA_HALF[1] - 5.0), egui::pos2(CAMERA_HALF[0] + 5.0, CAMERA_HALF[1] + 5.0));
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::set_language(language);
            for (name, facts, right) in crate::screenshot::orbit::b1227_no_n4n0_camera_scenes() {
                for zone in Zone::CAMERA {
                    if (zone.only_while_needed() && !needed(zone, &facts)) || over_the_panel(zone) {
                        continue;
                    }
                    let units = if right && !zone.in_camera_cluster() { zones::in_units(zone).mirrored().rect } else { zone.units() };
                    assert!(!units.intersects(panel), "{name} ({}): {zone:?} at {units:?} lies on VRChat's panel {panel:?}", language.tag());
                }
            }
        }
        orbiters_i18n::set_language(orbiters_i18n::Language::En);
    }

    #[test]
    fn on_the_desktop_nothing_lies_on_vrchat_s_panel_either() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/overlay/orbit/testdata_camera/desktop/panel-bright-station.jpg");
        let frame = image::open(file).unwrap().to_rgba8();
        let (w, h) = frame.dimensions();
        let bgra: Vec<u8> = frame.pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        let found = crate::overlay::orbit::detect::camera_panel_in(&bgra, w, h).unwrap();
        for (name, facts, _) in crate::screenshot::orbit::b1227_no_n4n0_camera_scenes() {
            let facts = Facts { desktop: true, vr_close: false, ..facts };
            for placed in zones::camera_on_screen(found, egui::vec2(w as f32, h as f32)) {
                if (placed.zone.only_while_needed() && !needed(placed.zone, &facts)) || over_the_panel(placed.zone) {
                    continue;
                }
                assert!(!placed.rect.intersects(found.shrink(1.0)), "{name}: {:?} at {:?} lies on VRChat's panel {found:?}", placed.zone, placed.rect);
            }
        }
    }

}

/// Batch 1227 D round 3 (owner, 2026-12-19: "make sure it doesn't disrupt the normal usage or have any popup shown to the user during normal
/// usage ... normal usage to require no setup or calibration"): with default settings, whatever the camera session goes through, with and
/// without N4N0's marks on the avatar, the panels say nothing of calibration and offer nothing by themselves.
#[cfg(test)]
mod no_calibration_in_normal_use {
    use super::*;
    use crate::overlay::orbit::camera_reckon::{Drift, Resync};
    use crate::overlay::orbit::camera_reposition::{Missed, Shown};
    use crate::overlay::orbit::vr::{calibration_to_panels, CalibrationNow};
    use crate::overlay::orbit::zones::Zone;
    use std::sync::Arc;

    /// Every title and line that speaks of placing the tools on VRChat's camera, lining up, Reposition's asks or the calibration check, in
    /// the language now, with the round-2 words that are gone (they must never come back).
    fn calibration_words() -> Vec<String> {
        let mut said: Vec<String> = [
            "Line up with VRChat's camera",
            "Point inside the corners, hold the trigger and drag them onto its picture. A corner makes them larger or smaller.",
            "Finding VRChat's camera…",
            "These settle beside it as soon as Orbiters sees it.",
            "Calibration check",
            "Recording: follow the card below",
            "These tools may be off VRChat's camera",
            "Line these tools up with VRChat's camera",
            "Hold the camera still and press again",
        ]
        .iter()
        .map(|w| orbiters_i18n::tr(w).to_string())
        .collect();
        for missed in [Missed::NoMarks, Missed::LocalHidden, Missed::Recording, Missed::NotDrawn, Missed::NoMarksSeen, Missed::NotInView, Missed::NotFound, Missed::Moving] {
            if let Some((title, line)) = reposition_words(Shown::Missed(missed)) {
                said.extend([title, line]);
            }
        }
        said
    }

    /// Drift as a real resync has it: nothing heard, and unsure (a kept lining up that no longer holds); with the confirmed value besides.
    fn drifts() -> Vec<Drift> {
        let now = std::time::Instant::now();
        let mut doubted = Resync::default();
        doubted.doubt();
        vec![Resync::default().drift(now), Drift::Confirmed, doubted.drift(now), Drift::Unsure]
    }

    #[test]
    fn with_default_settings_no_calibration_is_said_or_offered_in_any_camera_state_with_or_without_marks() {
        let defaults = orbiters_core::settings::Settings::default();
        assert!(!defaults.calibration_check && !defaults.orbit.camera_pattern, "the power-user switches are off by default");
        let mut snap = crate::state::Snapshot::new(Default::default());
        snap.settings = defaults.clone().into();
        let calibration = calibration_words();
        let mut panels = crate::overlay::orbit::Panels::new(Arc::new(crate::screenshot::Still), 2.0, true);
        let mut walked = 0;
        // With N4N0's marks Reposition is the round button over the camera, idle until pressed (Shown::Idle); without, nothing (None).
        for reposition in [None, Some(Shown::Idle)] {
            for right in [false, true] {
                // Opening, shown, hidden by a menu, shown again, closed: in that order, for each of what VRChat's word says.
                for drift in drifts() {
                    for (tools_shown, watching, panel_seen) in [(false, false, false), (true, true, false), (true, true, true), (false, true, true), (true, false, true), (false, false, false)] {
                        let parts = calibration_to_panels(&mut panels, CalibrationNow::new(&defaults.orbit, right, watching, panel_seen, tools_shown, drift));
                        assert_eq!(parts, tools_shown && drift == Drift::Unsure, "the parting is known (for the log)");
                        panels.camera_reposition_state(reposition);
                        let facts = Facts { camera: panels.camera_now(&snap), ..Facts::default() };
                        let state = format!("{reposition:?} right {right} {drift:?} shown {tools_shown} watching {watching} seen {panel_seen}");
                        assert!(!facts.camera.finding, "{state}: no Finding without Settings' switch");
                        assert_ne!(facts.camera.line_up, LineUp::On, "{state}: lining up never begins by itself");
                        if let Some((title, line)) = camera_words(&facts) {
                            assert!(!calibration.contains(&title) && !calibration.contains(&line), "{state}: says {title:?} / {line:?}");
                        }
                        // The line under VRChat's buttons: the round Line up button at most (a tool since 0.3.12-dev.2), never a pill with words.
                        for item in line_up_items(224.0, 34.0, &facts) {
                            assert_eq!(item.action, Action::CameraLineUp, "{state}");
                            assert!((item.rect.width() - item.rect.height()).abs() < 0.01, "{state}: round, an icon alone: {:?}", item.rect);
                        }
                        assert!(!needed(Zone::CameraLineUp, &facts), "{state}: no corners to drag");
                        walked += 1;
                    }
                }
            }
        }
        assert_eq!(walked, 2 * 2 * 4 * 6);
        // Pressed by the person, it begins; their own Done ends it (what they asked for, not shown by itself).
        let facts = Facts { camera: panels.camera_now(&snap), ..Facts::default() };
        assert_eq!(facts.camera.line_up, LineUp::Hidden, "closed: nothing left over");
    }

    #[test]
    fn finding_the_camera_is_said_only_with_settings_switch_on() {
        let mut orbit = orbiters_core::settings::OrbitSettings::default();
        assert!(!CalibrationNow::new(&orbit, false, true, false, true, Drift::Unknown).finding, "N4N0's marks measured at an opening: nothing said");
        orbit.camera_pattern = true;
        assert!(CalibrationNow::new(&orbit, false, true, false, true, Drift::Unknown).finding);
        assert!(!CalibrationNow::new(&orbit, false, true, true, true, Drift::Unknown).finding, "seen: said no more");
    }
}

/// Round 4 of batch 1227 D: in French the headset Settings sheet cut "Advanced calibration"'s recording line and the FPS booster's link.
#[cfg(test)]
mod settings_sheet_fits {
    use super::*;
    use crate::overlay::orbit::zones::Zone;

    /// Every word the headset's Settings sheet draws (its names and lines, and each button), with the check recording or not.
    fn drawn(facts: &Facts) -> Vec<String> {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 700.0))), ..Default::default() };
        ctx.run_ui(input(), |_| {}).textures_delta.clear();
        orbiters_ui::follow(&ctx);
        let mut out = ctx.run_ui(input(), |ui| {
            draw_settings(ui.painter(), facts);
            for item in settings_items(facts) {
                draw(ui.painter(), Zone::Takeover, &item, facts, false, false);
            }
        });
        out.textures_delta.clear();
        fn walk(shape: &Shape, out: &mut Vec<String>) {
            match shape {
                Shape::Vec(list) => list.iter().for_each(|s| walk(s, out)),
                Shape::Text(t) => out.push(t.galley.job.text.clone()),
                _ => {}
            }
        }
        let mut found = Vec::new();
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut found));
        found
    }

    #[test]
    fn the_calibration_row_and_the_links_are_whole_in_every_language() {
        let base = Facts { sheet: Some(Sheet::Settings), beside_wing: true, vr_output: Some("Speakers (Realtek Audio)".into()), ..Default::default() };
        let mut cut = Vec::new();
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::set_language_here(language);
            for recording in [false, true] {
                // The timings' switch (batch 1229) on with the check recording, off without.
                let facts = Facts { calibration_check: recording, splat_timings: recording, ..base.clone() };
                let words = drawn(&facts);
                let line = orbiters_i18n::tr(if recording { "Recording: follow the card below" } else { "Not needed in normal use" });
                let button = if recording { orbiters_i18n::tr("Recording now") } else { orbiters_i18n::tr_ctx("calibration button", "Calibration check") };
                let timings = orbiters_i18n::tr(if recording { "Timings on" } else { "3D picture timings" });
                let mut wanted = vec![orbiters_i18n::tr("Advanced calibration"), line, button, orbiters_i18n::tr("Line up camera tools"), timings, orbiters_i18n::tr("Microphones")];
                if orbiters_core::here::HERE.steam_vr {
                    wanted.push(orbiters_i18n::tr_ctx("settings link", "FPS booster"));
                }
                for want in wanted {
                    if !words.iter().any(|w| w == want) {
                        cut.push(format!("{}{}: {want:?} not whole; drawn {:?}", language.tag(), if recording { " (recording)" } else { "" }, words.iter().filter(|w| w.ends_with('…')).collect::<Vec<_>>()));
                    }
                }
            }
        }
        orbiters_i18n::set_language_here(orbiters_i18n::Language::En);
        assert!(cut.is_empty(), "{cut:#?}");
    }

    /// Batch 1229: three buttons share Advanced calibration's line, so their words may take two lines; in every language each word stays
    /// whole on one line (none broken where the button is narrower than it) and the words keep inside the button, at a readable size.
    #[test]
    fn the_calibration_buttons_words_are_never_broken() {
        let facts = Facts { sheet: Some(Sheet::Settings), ..Default::default() };
        let buttons: Vec<Rect> = settings_items(&facts).iter().filter(|i| matches!(i.look, Look::CalibrationAsk { .. })).map(|i| i.rect).collect();
        if buttons.is_empty() {
            return; // A Mac: no headset rows.
        }
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let input = || egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 700.0))), ..Default::default() };
        ctx.run_ui(input(), |_| {}).textures_delta.clear();
        orbiters_ui::follow(&ctx);
        let mut bad = Vec::new();
        for language in orbiters_i18n::Language::ALL {
            orbiters_i18n::set_language_here(language);
            let words = [
                orbiters_i18n::tr_ctx("calibration button", "Calibration check"),
                orbiters_i18n::tr("Recording now"),
                orbiters_i18n::tr("Line up camera tools"),
                orbiters_i18n::tr("3D picture timings"),
                orbiters_i18n::tr("Timings on"),
            ];
            let mut out = ctx.run_ui(input(), |ui| {
                let p = ui.painter();
                for rect in &buttons {
                    for w in words {
                        let (width, high) = (rect.width() - 44.0, rect.height() - 6.0);
                        let g = calibration_words(p, w, width, high, Color32::WHITE);
                        let size = g.job.sections.first().map_or(0.0, |s| s.format.font_id.size);
                        let font = g.job.sections.first().map(|s| s.format.font_id.clone()).expect("a font");
                        let whole = unbroken_words(w).all(|x| p.layout_no_wrap(x.to_string(), font.clone(), Color32::WHITE).size().x <= width);
                        if !whole || g.rows.len() > 2 || g.size().y > high || size < 11.5 {
                            bad.push(format!("{}: {w:?} at {size} px, {} lines, {:.0} high of {high:.0}", language.tag(), g.rows.len(), g.size().y));
                        }
                    }
                }
            });
            out.textures_delta.clear();
        }
        orbiters_i18n::set_language_here(orbiters_i18n::Language::En);
        assert!(bad.is_empty(), "{bad:#?}");
    }
}
