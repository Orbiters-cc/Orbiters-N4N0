//! What an avatar is made of goes to the card through two buffers, filled again and again and let go of when it is there. A graphics
//! driver may keep the memory of every buffer it was ever given, so one for each picture is memory gone for good with each avatar.
//!
//! The copies are submitted by themselves, a little at a time. (A queue's own write belongs to whoever submits next: a whole avatar
//! would go with one picture of the window, or with an eye's.)
use super::{Made, Stage, buffer, pictures};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// One full 1024² RGBA level. A partial write into a fresh texture can also clear the whole level.
const BYTES: u64 = 4 << 20;
const COPIES: usize = 128;
/// One is filled while the card copies from the other.
const BUFFERS: usize = 2;
/// A card that takes longer than this for one of them does not come back.
const PATIENCE: Duration = Duration::from_secs(20);

pub(super) struct Upload<'a>(Mutex<Sender<'a>>);

struct Sender<'a> {
    /// Submits up to [`BYTES`] of copies. False: no more of them.
    send: &'a mut (dyn FnMut(wgpu::CommandBuffer, u64) -> bool + Send),
    stop: &'a (dyn Fn() -> bool + Sync),
    /// For who must have all of it: what no buffer can be had for goes the queue's own way.
    else_by: Option<&'a wgpu::Queue>,
    filling: Option<Batch>,
    /// The ones the card copies from, the oldest first.
    away: VecDeque<wgpu::Buffer>,
    over: bool,
}

struct Batch {
    from: wgpu::Buffer,
    enc: wgpu::CommandEncoder,
    used: u64,
    copies: usize,
}

impl Sender<'_> {
    fn flush(&mut self) {
        if let Some(b) = self.filling.take() {
            b.from.unmap();
            if b.copies > 0 && !self.over {
                self.over = !(self.send)(b.enc.finish(), b.used);
                self.away.push_back(b.from);
            }
        }
    }

    /// The next one to fill: one more, or the oldest once the card is done with it.
    fn empty(&mut self, d: &wgpu::Device) -> Option<wgpu::Buffer> {
        if self.away.len() < BUFFERS {
            return Some(d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("avatar upload"),
                size: BYTES,
                usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            }));
        }
        let oldest = self.away.pop_front()?;
        let said = Arc::new(AtomicU8::new(0));
        let to = said.clone();
        oldest.slice(..).map_async(wgpu::MapMode::Write, move |r| to.store(if r.is_ok() { 1 } else { 2 }, Ordering::Release));
        let began = Instant::now();
        loop {
            // (Never a wait inside the device: the window cannot show its picture meanwhile.)
            let lost = d.poll(wgpu::PollType::Poll).is_err();
            match said.load(Ordering::Acquire) {
                1 => return Some(oldest),
                0 if !lost && !(self.stop)() && began.elapsed() < PATIENCE => std::thread::sleep(Duration::from_millis(1)),
                _ => return None,
            }
        }
    }

    /// False: it did not go, and nothing more will.
    fn put(&mut self, d: &wgpu::Device, bytes: u64, copy: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::Buffer, u64, &mut wgpu::BufferViewMut)) -> bool {
        // DX12 texture placements start on a 512-byte boundary, including the smaller mips.
        if self.filling.as_ref().is_some_and(|b| b.copies >= COPIES || b.used.next_multiple_of(512) + bytes > BYTES) {
            self.flush();
        }
        if self.over {
            return false;
        }
        if self.filling.is_none() {
            self.filling = self.empty(d).map(|from| Batch { from, enc: d.create_command_encoder(&Default::default()), used: 0, copies: 0 });
        }
        if let Some(b) = &mut self.filling {
            let at = b.used.next_multiple_of(512);
            if let Ok(mut view) = b.from.get_mapped_range_mut(at..at + bytes) {
                copy(&mut b.enc, &b.from, at, &mut view);
                (b.used, b.copies) = (at + bytes, b.copies + 1);
                return true;
            }
        }
        // (No memory for it, or the card was lost: what is in it already still goes.)
        self.flush();
        self.over = true;
        false
    }

    fn otherwise(&self) -> Option<&wgpu::Queue> {
        self.else_by.filter(|_| !(self.stop)())
    }
}

impl<'a> Upload<'a> {
    pub(super) fn new(send: &'a mut (dyn FnMut(wgpu::CommandBuffer, u64) -> bool + Send), stop: &'a (dyn Fn() -> bool + Sync), else_by: Option<&'a wgpu::Queue>) -> Self {
        Self(Mutex::new(Sender { send, stop, else_by, filling: None, away: VecDeque::new(), over: false }))
    }

    /// Sends the last of it and lets go of the buffers. False: not all of it went this way.
    pub(super) fn finish(self) -> bool {
        let mut all = self.0.into_inner().unwrap_or_else(PoisonError::into_inner);
        all.flush();
        !all.over
    }

    pub(super) fn filled(&self, d: &wgpu::Device, label: &str, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        let dest = buffer(d, label, data.len(), usage);
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for (i, part) in data[..data.len() & !3].chunks(BYTES as usize).enumerate() {
            let to = i as u64 * BYTES;
            let went = all.put(d, part.len() as u64, |enc, from, at, view| {
                view.copy_from_slice(part);
                enc.copy_buffer_to_buffer(from, at, &dest, to, part.len() as u64);
            });
            if let Some(q) = all.otherwise().filter(|_| !went) {
                q.write_buffer(&dest, to, part);
            }
        }
        dest
    }

    pub(super) fn picture(&self, d: &wgpu::Device, label: &str, pixels: Vec<u8>, size: (u32, u32), format: wgpu::TextureFormat) -> wgpu::TextureView {
        let texture = pictures::texture(d, label, size, format);
        // Each worker makes its mips independently, before sharing the buffers.
        let levels = pictures::levels(pixels, size);
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for (mip, (pixels, w, _)) in levels.into_iter().enumerate() {
            let row = w * 4;
            let pitch = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let rows = (BYTES / u64::from(pitch)).max(1) as u32;
            for (i, part) in pixels.chunks(row as usize * rows as usize).enumerate() {
                let high = part.len() as u32 / row;
                let to = wgpu::TexelCopyTextureInfo { mip_level: mip as u32, origin: wgpu::Origin3d { x: 0, y: i as u32 * rows, z: 0 }, ..texture.as_image_copy() };
                let much = wgpu::Extent3d { width: w, height: high, depth_or_array_layers: 1 };
                let laid = |offset, pitch| wgpu::TexelCopyBufferLayout { offset, bytes_per_row: Some(pitch), rows_per_image: Some(high) };
                let went = all.put(d, u64::from(pitch) * u64::from(high), |enc, from, at, view| {
                    if pitch == row {
                        view.copy_from_slice(part);
                    } else {
                        for (i, src) in part.chunks_exact(row as usize).enumerate() {
                            let at = i * pitch as usize;
                            view.slice(at..at + src.len()).copy_from_slice(src);
                        }
                    }
                    enc.copy_buffer_to_texture(wgpu::TexelCopyBufferInfo { buffer: from, layout: laid(at, pitch) }, to, much);
                });
                if let Some(q) = all.otherwise().filter(|_| !went) {
                    q.write_texture(to, part, laid(0, row), much);
                }
            }
        }
        texture.create_view(&Default::default())
    }
}

impl Stage {
    /// Like [`Stage::told`] for who says when each part of it goes. Submit each batch of at most 4 MiB through
    /// `send` (false cancels). Wait for the final submission before offering this avatar.
    pub fn ahead(
        d: &wgpu::Device,
        pipes: Arc<super::Pipes>,
        c: &super::Character,
        stop: &(dyn Fn() -> bool + Sync),
        mut send: impl FnMut(wgpu::CommandBuffer, u64) -> bool + Send,
    ) -> Result<Option<(Self, super::Player)>, super::Missing> {
        let upload = Upload::new(&mut send, stop, None);
        let made = Self::of(d, &upload, pipes, c, true, &Made::default(), stop)?;
        // (A lost device must never leave a partially uploaded avatar in the wardrobe.)
        Ok(made.filter(|_| !stop() && upload.finish()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Light, Pipes, Shot, tests::device};
    use super::*;
    use crate::format::{Character, Picture};
    use crate::made_up::{Build, character};

    /// One with `n` pictures of this size more, each on a material of its own.
    fn with_pictures(n: usize, size: u32) -> Character {
        let mut c = character(Build::DIGITIGRADE);
        for k in 0..n {
            let seen = image::RgbaImage::from_fn(size, size, |x, y| image::Rgba([(x * 3 + k as u32 * 40) as u8, (y * 5) as u8, (x ^ y) as u8, 255]));
            let mut png = std::io::Cursor::new(vec![]);
            seen.write_to(&mut png, image::ImageFormat::Png).unwrap();
            c.pictures.push(Picture { width: size, height: size, linear: false, data: png.into_inner() });
            let many = c.materials.len();
            let m = &mut c.materials[k % many];
            *(if k < many { &mut m.picture } else { &mut m.emission_picture }) = Some(c.pictures.len() - 1);
        }
        c
    }

    /// What is there to send from now, by this crate and by the library, bytes. None where that is not counted.
    fn sending(d: &wgpu::Device) -> Option<u64> {
        let all = d.generate_allocator_report()?.allocations;
        Some(all.iter().filter(|a| a.name.contains("upload") || a.name.contains("Staging")).map(|a| a.size).sum())
    }

    fn seen((stage, player): &mut (Stage, super::super::Player), d: &wgpu::Device, q: &wgpu::Queue) -> Vec<u8> {
        player.advance(0.1);
        stage.taken(d, q, player, &Light::default(), &Shot { page: [320.0, 320.0], x: 160.0, floor: 300.0, tall: 260.0 }).unwrap()
    }

    /// A page that is left and opened again makes its avatar anew. What that takes to send is two buffers, whatever the avatar weighs,
    /// and nothing of it is left behind.
    #[test]
    fn however_often_it_comes_it_is_sent_through_two_buffers() {
        let Some((d, q)) = device() else { return };
        let pipes = Arc::new(Pipes::new(&d));
        let c = with_pictures(6, 1024);
        let mut left = vec![];
        for n in 0..8 {
            let made = Stage::new(&d, &q, pipes.clone(), &c, &|| false).unwrap().unwrap();
            assert!(made.0.bytes() > 2 * BUFFERS as u64 * BYTES, "{}", made.0.bytes());
            // (Nothing was drawn since: it would take what is still to go with it.)
            let Some(now) = sending(&d) else { return };
            assert!(now <= BUFFERS as u64 * BYTES, "return {n}: {now} bytes wait to be sent");
            drop(made);
            d.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            assert_eq!(sending(&d), Some(0), "return {n}");
            left.push(d.generate_allocator_report().unwrap().total_reserved_bytes);
        }
        assert!(left[7] <= left[1], "{left:?}");
    }

    /// Sent through the buffers, by the queue alone, and with the buffers gone halfway: the same picture, to the last bit. A picture
    /// larger than a buffer goes in parts.
    #[test]
    fn whichever_way_it_goes_it_looks_the_same() {
        let Some((d, q)) = device() else { return };
        let pipes = Arc::new(Pipes::new(&d));
        let c = with_pictures(3, 2048);
        let made = Made { largest: [2048; 2], without: &[] };
        let by = |most: usize| {
            let mut parts = vec![];
            let mut send = |copies, bytes| {
                parts.push(bytes);
                q.submit([copies]);
                parts.len() < most
            };
            let upload = Upload::new(&mut send, &|| false, Some(&q));
            upload.0.lock().unwrap().over = most == 0;
            let mut stage = Stage::of(&d, &upload, pipes.clone(), &c, false, &made, &|| false).unwrap().unwrap();
            assert_eq!(upload.finish(), most == usize::MAX);
            let all = seen(&mut stage, &d, &q);
            (all, parts)
        };
        let (buffers, parts) = by(usize::MAX);
        assert!(buffers.chunks_exact(4).filter(|p| p[3] > 0).count() > 1000);
        assert!(parts.len() > 12 && parts.iter().all(|n| *n <= BYTES), "{parts:?}");
        let (queue, parts) = by(0);
        assert!(queue == buffers && parts.is_empty());
        let (both, parts) = by(3);
        assert!(both == buffers && parts.len() == 3);
    }

    /// The card is taken away while it is sent: making it ends, and soon. One that must be whole is not there then.
    #[test]
    fn a_card_lost_halfway_keeps_nobody_waiting() {
        for whole in [false, true] {
            let Some((d, q)) = device() else { return };
            d.on_uncaptured_error(Arc::new(|_| {}));
            let pipes = Arc::new(Pipes::new(&d));
            let c = with_pictures(6, 1024);
            let mut n = 0;
            let mut send = |copies, _| {
                q.submit([copies]);
                n += 1;
                if n == 3 {
                    d.destroy();
                }
                true
            };
            let began = Instant::now();
            if whole {
                assert!(Stage::ahead(&d, pipes, &c, &|| false, send).unwrap().is_none());
            } else {
                let upload = Upload::new(&mut send, &|| false, Some(&q));
                assert!(Stage::of(&d, &upload, pipes, &c, false, &Made::default(), &|| false).unwrap().is_some());
                assert!(!upload.finish());
            }
            assert!(began.elapsed() < PATIENCE, "{whole}");
        }
    }
}
