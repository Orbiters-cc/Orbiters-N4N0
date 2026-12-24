//! Queue adapter for the account link. Borrowed sessions live outside the
//! gallery. Only the exact private folder admitted here can start there.
use super::*;
use orbiters_device_reconstruct::{Capacity, Class, FindCopy, Host, Progress, Queue, Reason, Result};

pub(crate) fn host(
    ctl: Shared,
    data: PathBuf,
    key: [u8; 32],
    active: crate::device_pictures::Current,
    copy: FindCopy,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> Host {
    let current = ctl.clone();
    let queue = Arc::new(Desktop { ctl, speed: data.join("speed"), last: Mutex::default(), class: Default::default() });
    Host {
        data,
        key,
        copy,
        wake,
        queue,
        version: orbiters_version::get().to_owned(),
        current: Arc::new(move || active() && current.view().settings.devices.sync),
        free: Arc::new(orbiters_core::disk::free_space),
    }
}
struct Desktop {
    ctl: Shared,
    speed: PathBuf,
    last: Mutex<Option<Option<u32>>>,
    class: std::sync::OnceLock<Class>,
}
impl Desktop {
    // Measured on this machine, including the jobs it did for others. A
    // returned report must never count towards this adapter's throughput.
    fn speed(&self) -> Option<u32> {
        let mut last = self.last.locked();
        let value = last.get_or_insert_with(|| std::fs::read_to_string(&self.speed).ok().and_then(|s| s.parse().ok()));
        if let Some(new) = *self.ctl.reconstruction_speed.locked() {
            if *value != Some(new) {
                let _ = orbiters_pictures::fsx::write_atomic(&self.speed, new.to_string().as_bytes());
                *value = Some(new);
            }
        }
        *value
    }
}
fn class() -> Class {
    #[cfg(windows)]
    {
        (0..8).map_while(|i| orbiters_openvr::gpu::adapter_name(Some(i))).map(|s| Class::from_adapter(&s)).max_by_key(|c| *c as u8).unwrap_or_default()
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
            .ok()
            .map(|out| Class::from_adapter(&String::from_utf8_lossy(&out.stdout)))
            .unwrap_or_default()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    Class::Standard
}
fn battery() -> bool {
    #[cfg(target_os = "macos")]
    {
        !crate::mac_display::on_power()
    }
    #[cfg(windows)]
    {
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: the OS writes to this local structure only for the call.
        unsafe { GetSystemPowerStatus(&mut status).is_ok() && status.ACLineStatus == 0 }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}
impl Controller {
    pub(super) fn borrowed(&self, dir: &Path) -> bool {
        self.borrowed_reconstruction.locked().as_deref() == Some(dir)
    }
    pub(super) fn borrowed_held(&self, dir: &Path) -> bool {
        if !self.borrowed(dir) {
            return false;
        }
        let s = self.view();
        let devices = &s.settings.devices;
        !devices.sync
            || !devices.accept_reconstruction
            || ((s.vrchat.runs_here() || self.game_on_this_mac())
                && (!devices.accept_during_play || s.settings.reconstruct_while_playing == WhilePlaying::AfterVrchat))
    }
}
impl Queue for Desktop {
    fn display_name(&self, device: &str) -> Option<String> {
        self.ctl.view().devices.devices.iter().find(|d| d.id == device).map(|d| d.name.clone())
    }
    fn capacity(&self) -> Capacity {
        let s = self.ctl.view();
        let setting = &s.settings.devices;
        let running = s.reconstruction.as_ref().is_some_and(|j| !s.reconstruct_queue.contains(&j.session_dir));
        Capacity {
            class: *self.class.get_or_init(class),
            measured_ms: self.speed(),
            queue: s.reconstruct_queue.len() as u32 + u32::from(running),
            playing: s.vrchat.runs_here() || self.ctl.game_on_this_mac(),
            allowed_playing: setting.accept_during_play && s.settings.reconstruct_while_playing != WhilePlaying::AfterVrchat,
            off: !setting.accept_reconstruction || !setting.sync,
            battery: battery(),
            capturing: s.is_capturing(),
        }
    }
    fn available(&self, dir: &Path) -> bool {
        let s = self.ctl.view();
        cleanup::session_folder(&s.settings.sessions_dir, dir) && !self.ctl.cleaning(dir) && self.ctl.cleanup_blocked(dir).is_none()
    }
    fn here(&self, dir: &Path) -> Result<()> {
        self.ctl.queue_reconstruction(dir.into()).map(|_| ()).map_err(|_| Reason::Worker)
    }
    fn enqueue(&self, dir: &Path, _from: &str) -> Result<()> {
        {
            let mut slot = self.ctl.borrowed_reconstruction.locked();
            if slot.is_some() {
                return Err(Reason::Busy);
            }
            *slot = Some(dir.into());
        }
        self.ctl.change_queue(|q| q.push_back(dir.into()));
        self.ctl.next_reconstruction();
        Ok(())
    }
    fn progress(&self, dir: &Path) -> Result<Progress> {
        let s = self.ctl.view();
        if let Some(j) = s.reconstruction.as_ref().filter(|j| j.session_dir == dir) {
            if j.paused && !self.ctl.held(dir) {
                self.ctl.next_reconstruction();
            } else if self.ctl.borrowed_held(dir) && !j.paused {
                self.ctl.follow_while_playing()
            }
            return Ok(Progress { permille: (reconstruction_overall_progress(j) * 1000.) as u16, first: j.first, paused: j.paused, ..Default::default() });
        }
        if s.reconstruct_queue.iter().any(|d| d == dir) {
            if !self.ctl.held(dir) {
                self.ctl.next_reconstruction()
            }
            return Ok(Progress { queued: true, ..Default::default() });
        }
        if orbiters_core::reconstruction::read_report(dir).is_some() {
            self.ctl.borrowed_reconstruction.locked().take();
            return Ok(Progress { finished: true, permille: 1000, ..Default::default() });
        }
        Err(Reason::Worker)
    }
    fn cancel(&self, dir: &Path) {
        if !self.ctl.borrowed(dir) {
            return;
        }
        self.ctl.change_queue(|q| q.retain(|d| d != dir));
        {
            let mut running = self.ctl.reconstruction.locked();
            if let Some(r) = running.as_mut().filter(|r| r.dir == dir) {
                r.told = true;
                r.stopped = true;
                r.pausing = None;
                r.handle.cancel();
            }
        }
        self.ctl.update(|s| {
            if s.reconstruction.as_ref().is_some_and(|j| j.session_dir == dir && j.paused) {
                s.reconstruction = None
            }
        });
        self.ctl.borrowed_reconstruction.locked().take();
        self.ctl.reconstruction_failures.locked().remove(dir);
        self.ctl.next_reconstruction();
    }
    fn publish(&self, dir: &Path, first: bool, install: &mut dyn FnMut() -> Result<()>) -> Result<()> {
        {
            let admission = cleanup::admission();
            if !self.available(dir) || cleanup::reserved_in(&admission, dir) {
                return Err(Reason::Changed);
            }
            install()?;
        }
        if first {
            self.ctl.bump_library()
        } else {
            let report = orbiters_core::reconstruction::read_report(dir).ok_or(Reason::Invalid)?;
            self.ctl.finished_view(dir.into(), &report);
            self.ctl.next_reconstruction();
        }
        Ok(())
    }
}
