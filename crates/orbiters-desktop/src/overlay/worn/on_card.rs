//! What the card does with one picture of the avatar's, as the card itself times it.
use eframe::wgpu;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// The card's clock is held against the computer's again this often.
const CLOCKS_EVERY: Duration = Duration::from_secs(5);

/// The computer's clock, as the card's is held against it.
fn ticks() -> i64 {
    let mut now = 0;
    // SAFETY: a valid out parameter.
    let _ = unsafe { QueryPerformanceCounter(&mut now) };
    now
}

/// When the card began with a picture and when it was done, in its own time.
pub struct Marks {
    set: wgpu::QuerySet,
    there: wgpu::Buffer,
    read: wgpu::Buffer,
    /// Seconds one tick takes: the card's, the computer's.
    tick: [f64; 2],
    /// The card's clock and the computer's at one moment, and when that was.
    clocks: Option<(u64, u64, Instant)>,
    sent: i64,
}

impl Marks {
    /// None where the card has no clock.
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue) -> Option<Self> {
        if !d.features().contains(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS) {
            return None;
        }
        let mut a_second = 0;
        // SAFETY: a valid out parameter.
        unsafe { QueryPerformanceFrequency(&mut a_second) }.ok()?;
        let buffer = |usage| d.create_buffer(&wgpu::BufferDescriptor { label: Some("worn avatar times"), size: 16, usage, mapped_at_creation: false }); // i18n: not shown (a GPU debug label)
        Some(Self {
            set: d.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Timestamp, count: 2 }),
            there: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            read: buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ),
            tick: [f64::from(q.get_timestamp_period()) * 1e-9, 1.0 / a_second.max(1) as f64],
            clocks: None,
            sent: 0,
        })
    }

    /// Before everything else in it.
    pub fn begins(&self, enc: &mut wgpu::CommandEncoder) {
        enc.write_timestamp(&self.set, 0);
    }

    pub fn ends(&self, enc: &mut wgpu::CommandEncoder) {
        enc.write_timestamp(&self.set, 1);
        enc.resolve_query_set(&self.set, 0..2, &self.there, 0);
        enc.copy_buffer_to_buffer(&self.there, 0, &self.read, 0, 16);
    }

    /// Its commands are the card's from now on.
    pub fn sent(&mut self, q: &wgpu::Queue) {
        self.sent = ticks();
        if self.clocks.is_none_or(|c| c.2.elapsed() > CLOCKS_EVERY) {
            let (mut card, mut computer) = (0, 0);
            // SAFETY: the queue behind a DX12 wgpu queue, asked for its clock alone; valid out parameters.
            let told = unsafe { q.as_hal::<wgpu::hal::api::Dx12>().is_some_and(|q| q.as_raw().GetClockCalibration(&mut card, &mut computer).is_ok()) };
            self.clocks = told.then(|| (card, computer, Instant::now()));
        }
    }

    /// Of a picture that is done, seconds: from being sent until the card began with it, and how long the card was at it. (With what else had the
    /// card in between: another program's picture can come before the end of this.)
    pub fn read(&mut self, d: &wgpu::Device) -> Option<(Option<f64>, f64)> {
        let open = Arc::new(AtomicBool::new(false));
        let to = open.clone();
        self.read.slice(..).map_async(wgpu::MapMode::Read, move |r| to.store(r.is_ok(), Ordering::Relaxed));
        let _ = d.poll(wgpu::PollType::Poll);
        let times = open.load(Ordering::Relaxed).then(|| self.read.slice(..).get_mapped_range().ok().map(|b| bytemuck::pod_read_unaligned::<[u64; 2]>(&b[..]))).flatten();
        // (Not there yet: it is asked for no more, or the next picture could not write it.)
        self.read.unmap();
        let [from, to] = times.filter(|[from, to]| *from > 0 && to >= from)?;
        let queued = self.clocks.map(|(card, computer, _)| {
            let began = (computer as i64).wrapping_sub(self.sent) as f64 * self.tick[1] + (from as i64).wrapping_sub(card as i64) as f64 * self.tick[0];
            began.max(0.0)
        });
        Some((queued, (to - from) as f64 * self.tick[0]))
    }
}
