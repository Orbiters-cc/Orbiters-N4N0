//! A queue write belongs to whoever submits next. A wardrobe prepared ahead of time must never
//! attach its meshes or pictures to an eye's submission. Record its own copies in bounded batches.
use super::{Made, Stage, buffer, pictures};
use std::sync::Mutex;

/// One full 1024² RGBA level. A partial write into a fresh texture can also clear the whole level.
const BYTES: u64 = 4 << 20;
const COPIES: usize = 128;

pub(super) enum Upload<'a> {
    Now(&'a wgpu::Queue),
    Ahead(Mutex<Batches<'a>>),
}

pub(super) struct Batches<'a> {
    send: &'a mut (dyn FnMut(wgpu::CommandBuffer, u64) -> bool + Send),
    current: Option<Batch>,
    stopped: bool,
}

struct Batch {
    from: wgpu::Buffer,
    enc: wgpu::CommandEncoder,
    used: u64,
    copies: usize,
}

impl Batches<'_> {
    fn flush(&mut self) -> bool {
        if let Some(b) = self.current.take() {
            b.from.unmap();
            if !self.stopped {
                self.stopped = !(self.send)(b.enc.finish(), b.used);
            }
        }
        !self.stopped
    }

    fn put(&mut self, d: &wgpu::Device, bytes: u64, copy: impl FnOnce(&mut Batch, u64, &mut wgpu::BufferViewMut)) {
        // DX12 texture placements start on a 512-byte boundary, including the smaller mips.
        if self.stopped {
            return;
        }
        if bytes > BYTES {
            self.stopped = true;
            return;
        }
        if self.current.as_ref().is_some_and(|b| b.copies >= COPIES || b.used.next_multiple_of(512) + bytes > BYTES) && !self.flush() {
            return;
        }
        let b = self.current.get_or_insert_with(|| Batch {
            from: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("wardrobe upload"),
                size: BYTES,
                usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            }),
            enc: d.create_command_encoder(&Default::default()),
            used: 0,
            copies: 0,
        });
        let at = b.used.next_multiple_of(512);
        let Ok(mut view) = b.from.get_mapped_range_mut(at..at + bytes) else {
            // A lost device must never leave a partially uploaded avatar in the wardrobe.
            self.stopped = true;
            return;
        };
        copy(b, at, &mut view);
        b.used = at + bytes;
        b.copies += 1;
    }
}

impl Upload<'_> {
    pub(super) fn filled(&self, d: &wgpu::Device, label: &str, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let dest = buffer(d, label, data.len(), usage);
        let data = &data[..data.len() & !3];
        match self {
            Self::Now(q) => q.write_buffer(&dest, 0, data),
            Self::Ahead(all) => {
                let mut all = all.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                for (i, chunk) in data.chunks(BYTES as usize).enumerate() {
                    all.put(d, chunk.len() as u64, |b, at, view| {
                        view.copy_from_slice(chunk);
                        b.enc.copy_buffer_to_buffer(&b.from, at, &dest, i as u64 * BYTES, chunk.len() as u64);
                    });
                }
            }
        }
        dest
    }

    pub(super) fn picture(&self, d: &wgpu::Device, label: &str, pixels: Vec<u8>, size: (u32, u32), format: wgpu::TextureFormat) -> wgpu::TextureView {
        let all = match self {
            Self::Now(q) => return pictures::upload(d, q, label, pixels, size, format),
            Self::Ahead(all) => all,
        };
        let texture = pictures::texture(d, label, size, format);
        // Each worker makes its mips independently, before sharing the staging buffer.
        let levels = pictures::levels(pixels, size);
        let mut all = all.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for (mip, (pixels, w, h)) in levels.into_iter().enumerate() {
            let row = w * 4;
            let pitch = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            all.put(d, u64::from(pitch) * u64::from(h), |b, offset, view| {
                if pitch == row {
                    view.copy_from_slice(&pixels);
                } else {
                    for (i, src) in pixels.chunks_exact(row as usize).enumerate() {
                        let at = i * pitch as usize;
                        view.slice(at..at + src.len()).copy_from_slice(src);
                    }
                }
                b.enc.copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo { buffer: &b.from, layout: wgpu::TexelCopyBufferLayout { offset, bytes_per_row: Some(pitch), rows_per_image: Some(h) } },
                    wgpu::TexelCopyTextureInfo { mip_level: mip as u32, ..texture.as_image_copy() },
                    wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                );
            });
        }
        texture.create_view(&Default::default())
    }
}

impl Stage {
    /// Like [`Stage::told`] for a future wearer. Submit each batch of at most 4 MiB through
    /// `send` (false cancels). Wait for the final submission before offering this avatar.
    pub fn ahead(
        d: &wgpu::Device,
        pipes: std::sync::Arc<super::Pipes>,
        c: &super::Character,
        stop: &(dyn Fn() -> bool + Sync),
        mut send: impl FnMut(wgpu::CommandBuffer, u64) -> bool + Send,
    ) -> Result<Option<(Self, super::Player)>, super::Missing> {
        let upload = Upload::Ahead(Mutex::new(Batches { send: &mut send, current: None, stopped: false }));
        let made = Self::of(d, &upload, pipes, c, true, &Made::default(), stop)?;
        let Upload::Ahead(all) = upload else { unreachable!() };
        if made.is_none() || stop() || !all.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner).flush() {
            return Ok(None);
        }
        Ok(made)
    }
}
