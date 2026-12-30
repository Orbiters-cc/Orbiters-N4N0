//! Materials' pictures on the graphics card.

/// The next smaller level of a picture: each pixel the average of up to four (alpha-weighted colours, so cut-out edges keep
/// their colour instead of darkening).
pub fn half_size(src: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        if w > 1 && h > 1 {
            // Where nothing is seen through, as nearly everywhere, the weights are all the same.
            let row = |y: u32| &src[(y * w * 4) as usize..][..(nw * 8) as usize];
            let (one, two) = (row(y * 2), row(y * 2 + 1));
            let opaque = |r: &[u8]| r.chunks_exact(4).fold(255, |a, p| a & p[3]) == 255;
            if opaque(one) && opaque(two) {
                let to = &mut out[(y * nw * 4) as usize..][..(nw * 4) as usize];
                for ((to, a), b) in to.chunks_exact_mut(4).zip(one.chunks_exact(8)).zip(two.chunks_exact(8)) {
                    for k in 0..4 {
                        to[k] = ((u16::from(a[k]) + u16::from(a[k + 4]) + u16::from(b[k]) + u16::from(b[k + 4])) / 4) as u8;
                    }
                }
                continue;
            }
        }
        for x in 0..nw {
            let mut sum = [0u32; 4];
            let mut weight = 0u32;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                let i = ((sy * w + sx) * 4) as usize;
                let a = src[i + 3] as u32;
                for k in 0..3 {
                    sum[k] += src[i + k] as u32 * (a + 1);
                }
                sum[3] += a;
                weight += a + 1;
            }
            let o = ((y * nw + x) * 4) as usize;
            for k in 0..3 {
                out[o + k] = (sum[k] / weight.max(1)) as u8;
            }
            out[o + 3] = (sum[3] / 4) as u8;
        }
    }
    (out, nw, nh)
}

/// One size of a picture: its pixels, width and height.
pub type Level = (Vec<u8>, u32, u32);

/// The picture and all its smaller sizes.
pub fn levels(pixels: Vec<u8>, (w, h): (u32, u32)) -> Vec<Level> {
    let mut all = vec![(pixels, w, h)];
    while let Some((p, w, h)) = all.last().filter(|l| l.1.max(l.2) > 1) {
        all.push(half_size(p, *w, *h));
    }
    all
}

pub(crate) fn texture(device: &wgpu::Device, label: &str, (w, h): (u32, u32), format: wgpu::TextureFormat) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 32 - w.max(h).max(1).leading_zeros(),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn write(queue: &wgpu::Queue, texture: &wgpu::Texture, mip: u32, level: &[u8], (w, h): (u32, u32)) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        level,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
}

/// A texture with all its smaller levels, `format` one of four bytes a pixel.
pub fn upload(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, pixels: Vec<u8>, (w, h): (u32, u32), format: wgpu::TextureFormat) -> wgpu::TextureView {
    let texture = texture(device, label, (w, h), format);
    let (mut level, mut lw, mut lh) = (pixels, w, h);
    for mip in 0..texture.mip_level_count() {
        write(queue, &texture, mip, &level, (lw, lh));
        if mip + 1 < texture.mip_level_count() {
            (level, lw, lh) = half_size(&level, lw, lh);
        }
    }
    texture.create_view(&Default::default())
}

/// The same of a picture whose smaller sizes are there already ([`levels`]).
pub fn upload_levels(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, levels: &[Level], format: wgpu::TextureFormat) -> Option<wgpu::TextureView> {
    let (_, w, h) = levels.first()?;
    let texture = texture(device, label, (*w, *h), format);
    for (mip, (level, w, h)) in (0..texture.mip_level_count()).zip(levels) {
        write(queue, &texture, mip, level, (*w, *h));
    }
    Some(texture.create_view(&Default::default()))
}
