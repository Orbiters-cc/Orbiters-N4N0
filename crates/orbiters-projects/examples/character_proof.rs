//! Render a project avatar on the same stage as Home. Pass a Source JSON file and a destination PNG.
//! Set ORBITERS_PREVIEW_CACHE to a scratch directory to keep the read independent of the app.
use oc::{light::Light, stage::*};
use orbiters_character as oc;
use std::sync::Arc;

pub struct Gpu {
    pub d: wgpu::Device,
    pub q: wgpu::Queue,
}
pub fn gpu() -> Gpu {
    let backends = match std::env::var("LAB_GPU").as_deref() {
        Ok("vulkan") => wgpu::Backends::VULKAN,
        _ if cfg!(windows) => wgpu::Backends::DX12,
        _ => wgpu::Backends::PRIMARY,
    };
    let i = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
    let want = std::env::var("LAB_ADAPTER").unwrap_or_default();
    let a = pollster::block_on(i.enumerate_adapters(backends)).into_iter().find(|a| a.get_info().name.contains(&want)).expect("adapter");
    eprintln!("{} {:?}", a.get_info().name, a.get_info().backend);
    let (d, q) = pollster::block_on(
        a.request_device(&wgpu::DeviceDescriptor { required_features: a.features() & wgpu::Features::TIMESTAMP_QUERY, ..Default::default() }),
    )
    .unwrap();
    Gpu { d, q }
}
pub fn read(g: &Gpu, t: &wgpu::Texture) -> image::RgbaImage {
    let (w, h) = (t.width(), t.height());
    let row = (w * 4).next_multiple_of(256);
    let b = g.d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut e = g.d.create_command_encoder(&Default::default());
    e.copy_texture_to_buffer(
        t.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &b, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
        t.size(),
    );
    g.q.submit([e.finish()]);
    b.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    g.d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let m = b.slice(..).get_mapped_range().unwrap();
    image::RgbaImage::from_fn(w, h, |x, y| {
        let i = (y * row + x * 4) as usize;
        image::Rgba(m[i..i + 4].try_into().unwrap())
    })
}
pub fn over(page: &mut image::RgbaImage, p: &image::RgbaImage, a: Area) {
    for (x, y, s) in p.enumerate_pixels() {
        let (x, y) = (x as i32 + a.x, y as i32 + a.y);
        if x < 0 || y < 0 || x >= page.width() as i32 || y >= page.height() as i32 {
            continue;
        }
        let d = page.get_pixel_mut(x as u32, y as u32);
        for k in 0..3 {
            d.0[k] = (f32::from(s.0[k]) + f32::from(d.0[k]) * (1.0 - f32::from(s.0[3]) / 255.0)).min(255.0).round() as u8;
        }
    }
}

fn main() -> anyhow::Result<()> {
    use orbiters_projects::character::{load, Source};
    use std::time::Instant;
    let mut args = std::env::args().skip(1);
    if args.len() == 0 {
        return Ok(());
    }
    let source: Source = serde_json::from_slice(&std::fs::read(args.next().expect("source"))?)?;
    let out = args.next().expect("destination");
    let start = Instant::now();
    let c = load(&source, &Default::default())?;
    let elapsed = start.elapsed();
    let start = Instant::now();
    let cached = load(&source, &Default::default())?;
    println!("load {:?} cached {:?} bytes {}", elapsed, start.elapsed(), cached.write()?.len());
    drop(cached);
    for l in &c.left_out {
        println!("Skipped: {l}");
    }
    for (b, i) in &c.humanoid {
        println!("{b:?} {i} {} {:?}", c.skeleton.names[*i], c.skeleton.world_pos(*i));
    }
    for (i, n) in c.skeleton.names.iter().enumerate() {
        if n.to_lowercase().starts_with("tail") || n.to_lowercase().contains("ear") {
            println!("bone {i} {n} {:?} {:?}", c.skeleton.world_pos(i), c.skeleton.rest_scale[i]);
        }
    }
    for m in &c.meshes {
        println!(
            "mesh {} {} bones {} {:?}",
            m.name,
            m.positions.len(),
            m.skin_bones.len(),
            m.submeshes.iter().map(|t| &c.materials[t.material].name).collect::<Vec<_>>()
        );
        println!("shapes {:?}", m.shapes.iter().map(|s| (&s.name, s.weight, s.offsets.len())).collect::<Vec<_>>());
        println!("bones {:?}", m.skin_bones.iter().map(|&i| (i, &c.skeleton.names[i])).collect::<Vec<_>>());
    }
    for m in &c.materials {
        println!("mat {} {:?} {:?} m{} s{} {:?}", m.name, m.shading, m.alpha, m.metallic, m.smoothness, m.surface_picture);
    }
    let g = gpu();
    let pipes = Arc::new(Pipes::new(&g.d));
    let (mut st, mut p) = Stage::new(&g.d, &g.q, pipes, &c, &|| false)?.unwrap();
    p.play(oc::acts::act("nose-boop").unwrap());
    let mut sheet = image::RgbaImage::new(1024, 640);
    for (i, t) in [5.0, 2.4].into_iter().enumerate() {
        p.seek(t);
        let standing = std::env::var_os("LAB_ACTION").is_none();
        if standing {
            p.frame = oc::frame::Frame::new(&p.ctx);
            p.shaped = p.rig.apply(&mut p.skel, &p.frame);
        }
        if i == 1 {
            p.shaped.clear();
            p.frame.face.smile_l = 0.85;
            p.frame.face.smile_r = 0.85;
            p.frame.face.jaw = 0.35;
            p.frame.face.brow_up_r = 0.8;
            p.frame.face.blink_l = 1.0;
            p.rig.faces.weights(&p.frame.face, &mut p.shaped);
        }
        println!("posed {:?}", p.shaped.iter().map(|((m, s), w)| (&c.meshes[*m].shapes[*s].name, *w)).collect::<Vec<_>>());
        for close in [false, true] {
            let (w, h, tall, floor, x, y) = if close {
                (320, 320, if standing { 1120. } else { 930. }, if standing { 1210. } else { 1015. }, 704, i * 320)
            } else {
                (352, 640, 490., 598., 352 * i, 0)
            };
            let shot = Shot { page: [w as f32, h as f32], x: w as f32 * 0.5, floor, tall };
            let mut page = image::RgbaImage::from_pixel(w, h, image::Rgba([46, 46, 49, 255]));
            let mut e = g.d.create_command_encoder(&Default::default());
            if let Some(area) = st.draw(&g.d, &g.q, &mut e, &p, &Light::default(), &shot) {
                g.q.submit([e.finish()]);
                over(&mut page, &read(&g, st.picture_texture().unwrap()), area);
            }
            image::imageops::replace(&mut sheet, &page, x as i64, y as i64);
        }
    }
    sheet.save(out)?;
    Ok(())
}
