//! What a few passes cost the GPU, by its own clock: two spans at a time, read back a frame or two later without waiting.
//!
//! The window's device has the clock where the GPU offers it (`TIMESTAMP_QUERY`); without it nothing is measured and nothing
//! is said. [`crate::glass`] asks it whether this GPU keeps up.
//!
//! It gives up rather than cost a frame: what it needs is made, and its marks are read back, under an error scope of its own and
//! in a submission of its own. The first thing the GPU refuses there ends the measuring, and what is drawn goes on.

use egui_wgpu::wgpu;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// Measurements kept.
const KEPT: usize = 9;
/// Fewer than these say nothing: the first ones after a rest are taken while the GPU's clock still rises.
const ENOUGH: usize = 4;

const IDLE: u8 = 0;
const MARKED: u8 = 1;
const ASKED: u8 = 2;
const READABLE: u8 = 3;
const FAILED: u8 = 4;

struct Clock {
    marks: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    read: wgpu::Buffer,
    state: Arc<AtomicU8>,
}

/// What `make` made, unless the GPU refused any of it (the window hears nothing of that).
fn taken<T>(device: &wgpu::Device, make: impl FnOnce() -> T) -> Option<T> {
    let scopes = [wgpu::ErrorFilter::Validation, wgpu::ErrorFilter::OutOfMemory, wgpu::ErrorFilter::Internal].map(|f| device.push_error_scope(f));
    let made = make();
    // (The innermost first. Each is known by now: nothing is waited for.)
    let refused = scopes.into_iter().rev().map(|s| pollster::block_on(s.pop())).filter(Option::is_some).count();
    (refused == 0).then_some(made)
}

/// Times two spans of passes (0 and 1), one after the other.
pub(crate) struct Meter {
    clock: Option<Clock>,
    /// Milliseconds of each span and the pixels they were for.
    took: VecDeque<([f32; 2], f32)>,
    pixels: f32,
    /// The egui pass whose frame holds the marks not asked for yet.
    marked: u64,
}

impl Meter {
    pub fn new(device: &wgpu::Device) -> Self {
        let timed = device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        let clock = timed.then(|| taken(device, || {
            let buffer = |usage| device.create_buffer(&wgpu::BufferDescriptor { label: Some("orbiters meter"), size: 32, usage, mapped_at_creation: false }); // i18n: not shown (names a graphics debugger shows)
            Clock {
                marks: device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("orbiters meter"), ty: wgpu::QueryType::Timestamp, count: 4 }), // i18n: not shown (names a graphics debugger shows)
                resolved: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
                read: buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
                state: Arc::new(AtomicU8::new(IDLE)),
            }
        })).flatten();
        Self { clock, took: VecDeque::new(), pixels: 1.0, marked: 0 }
    }

    /// Whether the passes about to be encoded are timed (`pixels` of them): every pass of both spans then takes its marks, and
    /// [`Meter::end`] follows.
    pub fn start(&mut self, pixels: f32) -> bool {
        let free = self.clock.as_ref().is_some_and(|c| c.state.load(Ordering::Acquire) == IDLE);
        if free {
            self.pixels = pixels.max(1.0);
        }
        free
    }

    /// The marks of a drawn pass of `span`: its beginning, its end or both.
    pub fn drawn(&self, span: u32, first: bool, last: bool) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.clock.as_ref().map(|c| wgpu::RenderPassTimestampWrites {
            query_set: &c.marks,
            beginning_of_pass_write_index: first.then_some(span * 2),
            end_of_pass_write_index: last.then_some(span * 2 + 1),
        })
    }

    /// The marks of a dispatched pass that is all of `span`.
    pub fn dispatched(&self, span: u32) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        self.clock.as_ref().map(|c| wgpu::ComputePassTimestampWrites { query_set: &c.marks, beginning_of_pass_write_index: Some(span * 2), end_of_pass_write_index: Some(span * 2 + 1) })
    }

    /// Every mark is in the commands of egui's `pass`.
    pub fn end(&mut self, pass: u64) {
        self.marked = pass;
        if let Some(c) = &self.clock {
            c.state.store(MARKED, Ordering::Release);
        }
    }

    /// Before each copy of egui's `pass` is encoded: takes what came back, asks for what was marked in an earlier frame. Never for
    /// what this one marked (two copies in one frame): its commands are not submitted yet.
    pub fn read(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pass: u64) {
        let Some(c) = &self.clock else { return };
        match c.state.load(Ordering::Acquire) {
            MARKED if self.marked != pass => {
                c.state.store(ASKED, Ordering::Release);
                let asked = taken(device, || {
                    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("orbiters meter") }); // i18n: not shown (names a graphics debugger shows)
                    encoder.resolve_query_set(&c.marks, 0..4, &c.resolved, 0);
                    encoder.copy_buffer_to_buffer(&c.resolved, 0, &c.read, 0, 32);
                    queue.submit([encoder.finish()]);
                    let state = c.state.clone();
                    c.read.slice(..).map_async(wgpu::MapMode::Read, move |r| state.store(if r.is_ok() { READABLE } else { FAILED }, Ordering::Release));
                });
                if asked.is_none() {
                    self.clock = None;
                }
            }
            READABLE => {
                let marks: Option<[u64; 4]> = taken(device, || {
                    let marks = c.read.slice(..).get_mapped_range().ok().and_then(|b| bytemuck::try_pod_read_unaligned(&b[..]).ok());
                    c.read.unmap();
                    marks
                })
                .flatten();
                let Some(marks) = marks else {
                    self.clock = None;
                    return;
                };
                c.state.store(IDLE, Ordering::Release);
                let ms = |a: u64, b: u64| b.saturating_sub(a) as f32 * queue.get_timestamp_period() / 1e6;
                let took = [ms(marks[0], marks[1]), ms(marks[2], marks[3])];
                // (A clock that was set back between two marks says nothing.)
                if took.iter().all(|t| (0.0..1000.0).contains(t)) {
                    self.took.push_back((took, self.pixels));
                    if self.took.len() > KEPT {
                        self.took.pop_front();
                    }
                }
            }
            FAILED => self.clock = None,
            _ => {}
        }
    }

    /// The last measurement: milliseconds of each span.
    pub fn last(&self) -> Option<[f32; 2]> {
        self.took.back().map(|(t, _)| *t)
    }

    /// What both spans would take for `pixels` (the median of what was measured), once enough is known.
    pub fn expected(&self, pixels: f32) -> Option<f32> {
        if self.took.len() < ENOUGH {
            return None;
        }
        let mut each: Vec<f32> = self.took.iter().map(|(t, p)| (t[0] + t[1]) / p).collect();
        each.sort_by(f32::total_cmp);
        Some(each[each.len() / 2] * pixels)
    }

    /// Its buffers are gone, as after a GPU refused them.
    #[cfg(test)]
    pub fn lose(&mut self) {
        if let Some(c) = &self.clock {
            c.resolved.destroy();
            c.read.destroy();
        }
    }

    #[cfg(test)]
    pub fn gave_up(&self) -> bool {
        self.clock.is_none()
    }

    #[cfg(test)]
    pub fn told(&mut self, ms: f32, pixels: f32) {
        self.took.push_back(([ms, 0.0], pixels));
    }
}
