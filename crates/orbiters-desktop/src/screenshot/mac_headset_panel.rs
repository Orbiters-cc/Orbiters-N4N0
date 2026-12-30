//! `--only mac-headset`: Home as a headset on a Mac gets it from `overlay::headset`, painted on the CPU, handed over through the panel's file and read back from it as the
//! headset's side does: the page with Play in VR, and VRChat's launch options opened with a hand's trigger. No engine, headset or network is there.

use super::{vrchat_kept, Scenario};
use crate::backend::{Ctl, Local};
use crate::controller::Controller;
use crate::overlay::{headset, tab};
use orbiters_ui::offscreen::save_png;
use std::path::Path;

pub(super) fn shots(out: &Path, scenarios: &[Scenario]) -> anyhow::Result<()> {
    let scene = scenarios.iter().find(|s| s.name == "mac-b1268-settings-home-on").expect("the scene of the setting");
    let folder = std::env::temp_dir().join(format!("orbiters-headset-pictures-{}", std::process::id()));
    for (name, press) in [("mac-headset-home", None), ("mac-headset-options", Some("Options"))] {
        let ctl = Controller::new(scene.snapshot.settings.clone());
        vrchat_kept::member(&ctl, scene);
        ctl.set_snapshot(scene.snapshot.clone());
        let backend: Ctl = std::sync::Arc::new(Local::new(ctl));
        let presses: Vec<&str> = press.into_iter().collect();
        let picture = headset::picture(&folder.join("panel"), &backend, &presses)?;
        let path = out.join(format!("{name}.png"));
        save_png(&path, &egui::ColorImage::from_rgba_premultiplied([tab::PX[0] as usize, tab::PX[1] as usize], &picture))?;
        println!("{}", path.display());
    }
    let _ = std::fs::remove_dir_all(folder);
    Ok(())
}
