//! A capture's lamps in its 3D view (batch 1237; `orbiters_reconstruct::lights`). What lighting the splats needs is read once, away from the
//! window's thread ([`Place`]); each renderer then writes the splats' colours again when a light changes ([`Lamps`]), so a frame of a view
//! without lights costs what it did, and one with them only the lamps' own glow and flares more.

use super::{select, BACKGROUND};
use eframe::egui_wgpu::wgpu;
use orbiters_core::reconstruction;
use orbiters_reconstruct::camera::Camera;
use orbiters_reconstruct::edit::Identity;
use orbiters_reconstruct::gaussians::Gaussians;
use orbiters_reconstruct::gpu::{DepthOfField, Gpu, Target};
use orbiters_reconstruct::lights::{self, Lamp, Lights, Surface};
use orbiters_reconstruct::lights_gpu::{Kernels, Relit};
use orbiters_reconstruct::sky::SkyMap;
use orbiters_ui::photo::{CaptureLamp, CaptureLights, Rgba8};
use std::path::Path;
use std::sync::Arc;

/// What lighting a capture's splats needs, and what lights them on the window's device.
pub(in crate::pages) struct Place {
    surface: Surface,
    sky: Option<SkyMap>,
    kernels: Arc<Kernels>,
}

impl Place {
    pub(super) fn new(session: &Path, g: &Gaussians, sky: Option<SkyMap>, device: &wgpu::Device) -> Self {
        Self { surface: Surface::of(g, &lights::cameras(session)), sky, kernels: Arc::new(Kernels::new(device)) }
    }

    /// Of the splats of `session` read again, still those of the PLY the view loaded (`ply`).
    pub(super) fn read(session: &Path, ply: Identity, device: &wgpu::Device) -> anyhow::Result<Self> {
        let (g, sky) = select::read_again(session, Some(ply))?;
        Ok(Self::new(session, &g, sky, device))
    }
}

/// The lights a view shows and the place they are in.
#[derive(Clone)]
pub(in crate::pages) struct Lit {
    pub(super) place: Arc<Place>,
    pub(super) lights: Arc<Lights>,
}

impl PartialEq for Lit {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.place, &other.place) && self.lights == other.lights
    }
}

/// The lights of one renderer's splats.
#[derive(Default)]
pub(in crate::pages) struct Lamps {
    relit: Option<Relit>,
    /// Its renderer is on another device than the window's ([`Lamps::apart`]), and makes its kernels itself.
    apart: Option<Making>,
    shown: Option<Lit>,
    /// The version of the marks they fall by.
    marks: Option<u64>,
    /// How much of the capture's own light its sky map shows.
    sky: Option<f32>,
    /// The place they could not be put in (the splats are not its): not tried at every frame.
    refused: Option<Arc<Place>>,
    /// There are lights to show and no kernels for them yet.
    waiting: bool,
    /// It was asked for a view before: the first one has its lights, however long they take.
    begun: bool,
}

/// The kernels of a renderer on a device of its own.
enum Making {
    No,
    /// On a thread, so that the view goes on meanwhile.
    Now(std::thread::JoinHandle<Kernels>),
    Made(Arc<Kernels>),
}

impl Making {
    /// The kernels, once made: started here, and waited for only with `wait`.
    fn get(&mut self, device: &wgpu::Device, wait: bool) -> anyhow::Result<Option<Arc<Kernels>>> {
        if matches!(self, Self::No) {
            let device = device.clone();
            *self = Self::Now(std::thread::Builder::new().name("lamps on the integrated GPU".into()).spawn(move || Kernels::new(&device))?); // i18n: not shown
        }
        if matches!(self, Self::Now(job) if wait || job.is_finished()) {
            if let Self::Now(job) = std::mem::replace(self, Self::No) {
                let kernels = job.join().map_err(|_| anyhow::anyhow!("{}", orbiters_i18n::tr("it stopped unexpectedly")))?;
                *self = Self::Made(Arc::new(kernels));
            }
        }
        Ok(if let Self::Made(k) = self { Some(k.clone()) } else { None })
    }
}

impl Lamps {
    /// Of a renderer on another device than the window's (the integrated GPU), which makes kernels of its own. Said, not looked at: devices
    /// compare by a number each instance of wgpu counts for itself, so two on two graphics cards can be "equal".
    ///
    /// That GPU is slow, too: a change shows at once and its shadows a lamp at a time after it ([`Lamps::due`]).
    pub(in crate::pages) fn apart() -> Self {
        Self { apart: Some(Making::No), ..Default::default() }
    }

    /// The lights last asked for are not in the splats yet: the kernels are still being made.
    pub(in crate::pages) fn waiting(&self) -> bool {
        self.waiting
    }

    /// Something of the lights is still to be done, now or soon.
    pub(in crate::pages) fn behind(&self) -> bool {
        self.waiting || self.relit.as_ref().is_some_and(Relit::behind)
    }

    /// Something of the lights can be done now: the view is worth drawing again.
    pub(in crate::pages) fn due(&self) -> bool {
        if self.waiting {
            return !matches!(&self.apart, Some(Making::Now(job)) if !job.is_finished());
        }
        self.behind()
    }

    /// Lights `gpu`'s splats as `lit` says, `marks` (their version and themselves) left out of the light's way. Whether the picture changed.
    pub(in crate::pages) fn follow(&mut self, gpu: &mut Gpu, lit: Option<&Lit>, marks: Option<(u64, &[u8])>) -> anyhow::Result<bool> {
        let first = !std::mem::replace(&mut self.begun, true);
        self.waiting = false;
        let Some(lit) = lit else { return Ok(false) };
        let known = |p: &Option<Arc<Place>>| p.as_ref().is_some_and(|p| Arc::ptr_eq(p, &lit.place));
        if self.relit.is_none() {
            if known(&self.refused) {
                return Ok(false);
            }
            let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
            let nothing = lit.lights.changes_nothing();
            // The place is read once Edit in 3D opens: the kernels are made from then on, before the first lamp.
            let kernels = match self.apart.as_mut() {
                Some(making) => making.get(&device, first && !nothing)?,
                None => Some(lit.place.kernels.clone()),
            };
            if nothing {
                return Ok(false);
            }
            let Some(kernels) = kernels else {
                self.waiting = true;
                return Ok(false);
            };
            self.relit = Relit::new(&device, &queue, kernels, gpu, &lit.place.surface);
            if self.relit.is_none() {
                self.refused = Some(lit.place.clone());
            }
        }
        let Some(relit) = self.relit.as_mut() else { return Ok(false) };
        let mut again = self.shown.as_ref() != Some(lit);
        if let Some((version, m)) = marks.filter(|(v, _)| self.marks != Some(*v)) {
            self.marks = Some(version);
            again |= relit.set_marks(m);
        }
        if !again {
            let behind = relit.behind();
            if behind {
                relit.go_on();
            }
            return Ok(behind);
        }
        if self.apart.is_some() && !first {
            relit.set_soon(&lit.lights);
        } else {
            relit.set(&lit.lights);
        }
        let own = lit.lights.own_light();
        if let Some(map) = lit.place.sky.as_ref().filter(|_| self.sky.unwrap_or(1.0) != own) {
            let turned;
            let map = if own < 1.0 {
                turned = lit.lights.sky(map);
                &turned
            } else {
                map
            };
            gpu.set_sky(Some((map.width, &map.rgb)))?;
            self.sky = Some(own);
        }
        self.shown = Some(lit.clone());
        Ok(true)
    }

    /// Draws the lamps over `view`, `camera`'s picture of the splats (made with RENDER_ATTACHMENT).
    pub(in crate::pages) fn draw(&self, camera: &Camera, view: &wgpu::TextureView) {
        if let Some(relit) = &self.relit {
            relit.draw(camera, view);
        }
    }
}

/// `camera`'s picture with `dof` of the splats and `lamps` of `gpu`: RGBA8, encoded sRGB, opaque.
pub(super) fn shoot(gpu: &mut Gpu, lamps: &Lamps, camera: &Camera, dof: DepthOfField) -> anyhow::Result<Rgba8> {
    gpu.dof = dof;
    let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
    let r = crate::pages::splat_worker::Readback::new(&device, camera.width, camera.height);
    let mut tries = 0;
    loop {
        gpu.step(camera, BACKGROUND, Target::None, None)?;
        gpu.present(&r.view);
        lamps.draw(camera, &r.view);
        // The read waits for the GPU, so whether the frame had room for all of its splats is known then.
        let frame = r.read(&device, &queue)?;
        tries += 1;
        if !gpu.needs_redraw() || tries == 3 {
            return Ok(Rgba8::new(camera.width, camera.height, frame.pixels));
        }
    }
}

/// The lights of the capture in `session` as Edit in 3D holds them.
pub(super) fn load(session: &Path) -> CaptureLights {
    held(&Lights::load(session))
}

/// Edit in 3D's lights as everything else has them.
pub(super) fn of(lights: &CaptureLights) -> Lights {
    let CaptureLights { own, lamps } = lights;
    let lamps = lamps
        .iter()
        .map(|l| {
            let CaptureLamp { id, on, at, color, strength, reach, softness, shadows, flare } = l.clone();
            Lamp { id, on, at, color, strength, reach, softness, shadows, flare }
        })
        .collect();
    Lights { own: *own, lamps }
}

fn held(lights: &Lights) -> CaptureLights {
    let lamps = lights
        .lamps
        .iter()
        .map(|l| {
            let Lamp { id, on, at, color, strength, reach, softness, shadows, flare } = l.clone();
            CaptureLamp { id, on, at, color, strength, reach, softness, shadows, flare }
        })
        .collect();
    CaptureLights { own: lights.own, lamps }
}

/// The lights of a view: as they are now, and the place they are in once it was read.
#[derive(Default)]
pub(super) struct ViewLights {
    pub(super) now: Arc<Lights>,
    pub(super) place: Option<Arc<Place>>,
    making: Option<super::Job<Result<Place, String>>>,
    pub(super) error: Option<String>,
}

impl ViewLights {
    /// For a view just loaded: its place at once when the capture has lights, so that its first frame has them.
    pub(super) fn open(session: &Path, g: &Gaussians, sky: Option<&SkyMap>, device: &wgpu::Device) -> Self {
        let now = Lights::load(session);
        let place = (!now.changes_nothing()).then(|| Arc::new(Place::new(session, g, sky.cloned(), device)));
        Self { now: Arc::new(now), place, ..Default::default() }
    }

    /// Reads the place, once, away from the window's thread.
    pub(super) fn prepare(&mut self, ctx: &egui::Context, session: &Path, ply: Identity, device: &wgpu::Device) {
        if self.place.is_some() || self.error.is_some() {
            return;
        }
        let Some(job) = self.making.as_mut() else {
            let (session, device) = (session.to_path_buf(), device.clone());
            self.making = Some(super::Job::spawn(ctx, move || Place::read(&session, ply, &device).map_err(|e| format!("{e:#}"))));
            return;
        };
        match job.take().or_else(|| job.died().then(|| Err(orbiters_i18n::tr("it stopped unexpectedly").to_string()))) {
            Some(Ok(place)) => self.place = Some(Arc::new(place)),
            Some(Err(e)) => self.error = Some(e),
            None => return,
        }
        self.making = None;
    }

    pub(super) fn set(&mut self, lights: &CaptureLights) {
        let lights = of(lights);
        if *self.now != lights {
            self.now = Arc::new(lights);
        }
    }

    /// What the renderer draws, or with `plain` the same splats in their own light only.
    pub(super) fn lit(&self, plain: bool) -> Option<Lit> {
        let place = self.place.clone()?;
        Some(Lit { place, lights: if plain { Arc::default() } else { self.now.clone() } })
    }
}

/// The sky map of the capture in `session` in its lights (what draws it outside a view that edits them).
pub(super) fn sky_of(session: &Path, map: SkyMap) -> SkyMap {
    let lights = Lights::load(session);
    if lights.own_light() < 1.0 { lights.sky(&map) } else { map }
}

/// Puts the saved lights of the capture in `session` onto its splats, as every file made of it has them.
pub(super) fn bake(session: &Path, g: &mut Gaussians) {
    lights::apply(&reconstruction::result_dir(session), g);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A renderer on another device than the window's lights its splats as the window's does (both devices are the first of their instance, so
    /// they compare as equal: the integrated GPU's view died on the first lamp), a lamp added to a view already shown too. Opens three GPU devices.
    #[test]
    fn a_renderer_on_another_device_has_kernels_of_its_own() {
        use crate::gpu::testing;
        let Some((device, queue, _gpu)) = testing::device("a_renderer_on_another_device_has_kernels_of_its_own") else { return };
        let (Some(other), Some(third)) = (testing::fresh("the other device"), testing::fresh("a third device")) else { return };
        let mut g = Gaussians::default();
        for i in 0..400 {
            g.push([(i % 20) as f32 * 0.1 - 1.0, (i / 20) as f32 * 0.1 - 1.0, 3.0], [(0.08f32).ln(); 3], [1.0, 0.0, 0.0, 0.0], 4.0, [0.5; 3]);
        }
        let place = Arc::new(Place::new(Path::new("no such capture"), &g, None, &device));
        let unlit = Lit { place: place.clone(), lights: Arc::default() };
        let lit = Lit { place, lights: Arc::new(Lights { own: 0.3, lamps: vec![Lamp { at: [0.0, 0.0, 2.0], color: [255, 0, 0], ..Default::default() }] }) };
        let camera = Camera::look([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 1.0, 64, 64);
        let pictures = [((device, queue), Lamps::default(), false), (other, Lamps::apart(), false), (third, Lamps::apart(), true)].map(|((device, queue), mut lamps, shown)| {
            let mut gpu = Gpu::renderer(device, queue);
            gpu.upload(&g);
            let own = shoot(&mut gpu, &lamps, &camera, DepthOfField::default()).unwrap();
            if shown {
                assert!(!lamps.follow(&mut gpu, Some(&unlit), None).unwrap(), "nothing to light yet");
                let began = std::time::Instant::now();
                while !lamps.follow(&mut gpu, Some(&lit), None).unwrap() || lamps.behind() {
                    assert!(began.elapsed().as_secs() < 60, "lit in the end");
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            } else {
                assert!(lamps.follow(&mut gpu, Some(&lit), None).unwrap() && !lamps.behind(), "lit from the first frame");
            }
            (own, shoot(&mut gpu, &lamps, &camera, DepthOfField::default()).unwrap())
        });
        let [(own, window), (_, apart), (_, later)] = &pictures;
        assert!(own.pixels != window.pixels, "the lamp shows");
        for other in [apart, later] {
            assert!(window.pixels.iter().zip(&other.pixels).all(|(a, b)| a.abs_diff(*b) <= 2), "the same on each");
        }
    }

    /// Edit in 3D's lights and the saved ones are the same fields, names and defaults: each reads what the other writes.
    #[test]
    fn the_editors_lights_are_the_captures() {
        assert_eq!(of(&CaptureLights::default()), Lights::default());
        assert_eq!(orbiters_ui::photo::capture_lights::MAX_LAMPS, lights::MAX);
        let lamp = CaptureLamp { id: 3, on: false, at: [1.0, -2.0, 0.5], color: [1, 2, 3], strength: 0.9, reach: 3.5, softness: 0.1, shadows: false, flare: 0.6 };
        let mine = CaptureLights { own: 0.4, lamps: vec![lamp, CaptureLamp::default()] };
        let theirs = of(&mine);
        assert_eq!(serde_json::to_value(&mine).unwrap(), serde_json::to_value(&theirs).unwrap());
        assert_eq!(serde_json::to_value(CaptureLamp::default()).unwrap(), serde_json::to_value(Lamp::default()).unwrap());
        assert_eq!(held(&theirs), mine);
    }
}
