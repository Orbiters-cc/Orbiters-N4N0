//! The avatar's first picture, for whoever waits for it: its meshes as they are, its materials painted of the small pictures Unity's
//! import left ([`imported`]). The same in all but how sharp it is; the materials of the whole one take the place of these
//! (`orbiters_character::stage::Stage::wear`).
use super::*;

/// The longest side of its pictures.
pub(super) const SIDE: u32 = 512;

pub(super) fn show(c: &Character, loader: &mut Loader, slots: &[prefab::MatSource], looks: &pictures::Looks, owners: &[i64], first: &mut dyn FnMut(Arc<Character>, &[i64])) {
    let _t = takes("  first look");
    // (What the whole one says of itself is said once.)
    let said = (loader.files.len(), loader.missing.len());
    let mut quick = c.clone();
    quick.materials.clear();
    let mut parts = cache::Parts::default();
    parts.owners = owners.to_vec();
    let made = pictures::read(&mut quick, loader, slots, looks, &mut parts, pictures::For::Now);
    loader.files.truncate(said.0);
    loader.missing.truncate(said.1);
    if !matches!(made, Ok(true)) || quick.meshes.is_empty() {
        return;
    }
    mesh::bumps(&mut quick, loader.limits);
    if quick.check().is_ok() && loader.limits.check("").is_ok() {
        first(Arc::new(quick), &parts.owners);
    }
}
