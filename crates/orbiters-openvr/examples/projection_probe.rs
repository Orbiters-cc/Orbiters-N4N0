//! Whether a picture drawn for each eye sits still in the room, on a sheet before the eyes or as what each eye sees
//! ([`orbiters_openvr::Overlay::set_transform_projection`]): the outline of a square at a known place, drawn once or anew each frame, while the head moves. Beside a scene that shows a picture at that place, the
//! eyes' pictures say how far the two part. For the VR sandbox: it never starts SteamVR.
//!
//!     projection_probe <sheet|two> <once|follow> <seconds> [x y z side]
//!
//! `sheet`: one overlay side by side, 0.7 m before the head as it was drawn; `two`: a projection an eye. `once`: drawn at the start alone.
#[cfg(windows)]
fn main() {
    use orbiters_openvr::{compositor::Eye, gpu::OverlayTextures, overlay_flag, Client, Matrix34, Pose, Universe, MAX_DEVICES};
    use std::time::{Duration, Instant};
    const N: u32 = 900;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, or: f32| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (two, follow, seconds) = (args.first().is_some_and(|a| a == "two"), args.get(1).is_some_and(|a| a == "follow"), number(2, 20.0));
    let ([x, y, z], half) = ([number(3, 0.0), number(4, 1.5), number(5, -2.0)], number(6, 0.6) * 0.5);
    let client = Client::connect_overlay_without_launch().expect("SteamVR's overlays");
    let overlay = client.overlay().expect("overlays");
    let mut textures = OverlayTextures::new(client.dxgi_adapter_index()).expect("a device");
    let handles: Vec<_> = (0..if two { 2 } else { 1 }).map(|n| overlay.create(&format!("cc.orbiters.test.projection{n}"), "projection probe").expect("an overlay")).collect();
    for h in &handles {
        println!("premultiplied {:?}", overlay.set_flag(*h, overlay_flag::IS_PREMULTIPLIED, true));
        if !two {
            println!("side by side {:?}", overlay.set_flag(*h, overlay_flag::SIDE_BY_SIDE_PARALLEL, true));
        }
    }
    // Not the eyes' own sides, and uneven: what is up and what is down shows.
    let sides = [[-0.62f32, 0.78, -0.55, 0.71], [-0.78, 0.62, -0.55, 0.71]];
    println!("the eyes' own sides {:?} {:?}", client.projection_raw(Eye::Left), client.projection_raw(Eye::Right));
    let corners = [[-1.0f32, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[a, b]| [x + a * half, y + b * half, z]);
    let ahead = client.float_property(0, orbiters_openvr::prop::SECONDS_FROM_VSYNC_TO_PHOTONS).unwrap_or(0.011) + 0.011;
    let began = Instant::now();
    let mut drawn = 0u32;
    while began.elapsed().as_secs_f32() < seconds {
        if drawn == 0 || follow {
            let mut poses = [Pose::default(); MAX_DEVICES];
            client.predicted_poses(Universe::Standing, ahead, &mut poses);
            if !poses[0].pose_is_valid {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            let head = poses[0].device_to_absolute.m;
            let mut pictures = vec![vec![0u8; (N * N * 4) as usize]; 2];
            let mut from = [Matrix34::IDENTITY; 2];
            // The sheet: straight before the head, as wide as what the eyes see through it.
            const AHEAD: f32 = 0.7;
            let half_wide = 0.8 * AHEAD;
            for (e, eye) in [Eye::Left, Eye::Right].into_iter().enumerate() {
                let to_head = client.eye_to_head(eye).m;
                let m: [[f32; 4]; 3] = std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| head[r][k] * to_head[k][c]).sum::<f32>() + if c == 3 { head[r][3] } else { 0.0 }));
                from[e] = Matrix34 { m };
                // (Through the sheet: the head's turn, from the eye's place.)
                let side = to_head[0][3];
                let m = if two { m } else { std::array::from_fn(|r| [head[r][0], head[r][1], head[r][2], m[r][3]]) };
                let deep = AHEAD + to_head[2][3];
                let [l, r, t, b] = if two { sides[e] } else { [(-half_wide - side) / deep, (half_wide - side) / deep, -half_wide / deep, half_wide / deep] };
                let seen = corners.map(|p| {
                    let d: [f32; 3] = std::array::from_fn(|k| p[k] - m[k][3]);
                    let at: [f32; 3] = std::array::from_fn(|c| (0..3).map(|k| m[k][c] * d[k]).sum());
                    // (The larger of top and bottom is the side up.)
                    let (tx, ty) = (at[0] / -at[2], at[1] / -at[2]);
                    [(tx - l) / (r - l) * N as f32, (b.max(t) - ty) / (b - t).abs() * N as f32]
                });
                for k in 0..4 {
                    let (p, q) = (seen[k], seen[(k + 1) % 4]);
                    for s in 0..=1600 {
                        let f = s as f32 / 1600.0;
                        let c = [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f];
                        for dy in -1..=1 {
                            for dx in -1..=1 {
                                let (px, py) = (c[0] as i32 + dx, c[1] as i32 + dy);
                                if (0..N as i32).contains(&px) && (0..N as i32).contains(&py) {
                                    let i = ((py as u32 * N + px as u32) * 4) as usize;
                                    pictures[e][i..i + 4].copy_from_slice(if k == 2 { &[255, 60, 0, 255] } else { &[0, 255, 60, 255] });
                                }
                            }
                        }
                    }
                }
            }
            let mut said = vec![];
            if two {
                for e in 0..2 {
                    said.push(format!("{:?}", textures.present(&overlay, handles[e], &pictures[e], N, N)));
                    said.push(format!("{:?}", overlay.set_transform_projection(handles[e], &from[e], sides[e], if e == 0 { Eye::Left } else { Eye::Right })));
                }
            } else {
                let mut both = vec![0u8; (2 * N * N * 4) as usize];
                for row in 0..N as usize {
                    for (e, picture) in pictures.iter().enumerate() {
                        let w = N as usize * 4;
                        both[(row * 2 + e) * w..][..w].copy_from_slice(&picture[row * w..][..w]);
                    }
                }
                said.push(format!("{:?}", textures.present(&overlay, handles[0], &both, 2 * N, N)));
                let mut at = Matrix34 { m: head };
                (0..3).for_each(|r| at.m[r][3] -= head[r][2] * AHEAD);
                said.push(format!("{:?}", overlay.set_width_in_meters(handles[0], 2.0 * half_wide)));
                said.push(format!("{:?}", overlay.set_transform_absolute(handles[0], &at)));
            }
            if drawn == 0 {
                println!("placed {said:?}");
                handles.iter().for_each(|h| println!("shown {:?}", overlay.show(*h)));
            }
            drawn += 1;
        }
        textures.settle(&overlay);
        let _ = overlay.wait_frame_sync(30);
    }
    println!("drawn {drawn} times in {:.1} s", began.elapsed().as_secs_f32());
    handles.iter().for_each(|h| drop(overlay.destroy(*h)));
}

#[cfg(not(windows))]
fn main() {}
