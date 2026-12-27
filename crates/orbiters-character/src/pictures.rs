//! Materials' pictures on the graphics card.

/// The next smaller level of a picture: each pixel the average of up to four (alpha-weighted colours, so cut-out edges keep
/// their colour instead of darkening).
pub fn half_size(src: &[u8], w: u32, h: u32) -> (Vec<u8>, u32, u32) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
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

/// A texture with all its smaller levels, `format` one of four bytes a pixel.
pub fn upload(device: &wgpu::Device, queue: &wgpu::Queue, label: &str, pixels: Vec<u8>, (w, h): (u32, u32), format: wgpu::TextureFormat) -> wgpu::TextureView {
    let levels = 32 - w.max(h).max(1).leading_zeros();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let (mut level, mut lw, mut lh) = (pixels, w, h);
    for mip in 0..levels {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &level,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(lw * 4), rows_per_image: Some(lh) },
            wgpu::Extent3d { width: lw, height: lh, depth_or_array_layers: 1 },
        );
        if mip + 1 < levels {
            (level, lw, lh) = half_size(&level, lw, lh);
        }
    }
    texture.create_view(&Default::default())
}
