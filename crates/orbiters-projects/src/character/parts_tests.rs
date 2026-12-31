//! A project saved again: what is made of files that are as they were is taken from the character kept before, and is the same as if
//! all of it were read anew. Nothing of a file that changed is.
use super::look_tests::project_by;
use super::*;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

const MAPS: [(&str, &str); 4] = [("_MainTex", "5"), ("_EmissionMap", "8"), ("_EmissionMask", "7"), ("_MochieMetallicMaps", "6")];

/// A painted body with a glow and a map of its surface, its files saved a while ago.
pub(super) fn project() -> (tempfile::TempDir, Source) {
    let floats = "_EnableEmission: 1, _EmissionStrength: 1, _MochieBRDF: 1, _MochieMetallicMultiplier: 1, _MainColorAdjustToggle: 1, _MainBrightness: 0.2";
    let (d, s) = project_by("Hidden/Locked/.poiyomi/Poiyomi Toon/123", "", &MAPS, floats, "_EmissionColor: {r: 1, g: 1, b: 1, a: 1}");
    for e in walkdir::WalkDir::new(&s.project).into_iter().flatten().filter(|e| e.file_type().is_file()) {
        aged(e.path(), 1000);
    }
    (d, s)
}

pub(super) fn aged(path: &Path, seconds: u64) {
    fs::File::options().write(true).open(path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(seconds)).unwrap();
}

/// Saved again, a while after everything else.
pub(super) fn saved(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    aged(path, 100);
}

pub(super) fn picture(color: [u8; 4]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(vec![]);
    image::RgbaImage::from_pixel(8, 8, image::Rgba(color)).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// Read now, with what is kept, and read with nothing kept: which are the same.
fn both(s: &Source) -> Vec<u8> {
    let with = load(s, &Limits::default()).unwrap().write().unwrap();
    let parts = cache::parts(s);
    fs::remove_file(cache::path(s, &Wearing::default())).unwrap();
    let without = load(s, &Limits::default()).unwrap().write().unwrap();
    assert!(with == without, "what was kept is not what it is now");
    assert_eq!(parts, cache::parts(s));
    with
}

#[test]
fn a_project_saved_again_is_the_same_as_read_anew() {
    let (_d, s) = project();
    let file = |name: &str| s.project.join("Assets").join(name);
    let first = both(&s);
    let parts = cache::parts(&s);
    assert!(parts.len() >= 2, "{parts:?}");
    let kept = |parts: &[u64], now: &[u64]| now.iter().filter(|k| parts.contains(k)).count();

    // The scene alone: everything of the pictures is as it was.
    saved(&s.scene_or_prefab, (fs::read_to_string(&s.scene_or_prefab).unwrap() + "\n").as_bytes());
    assert!(both(&s) == first);
    assert_eq!(cache::parts(&s), parts);
    assert_eq!(cache::has_meshes(&s, &Wearing::default()), 1);

    // The base picture, the glow's mask, the surface's map: each is seen, and the others stay.
    let mut before = first;
    for (name, color) in [("P5.png", [0, 90, 200, 255]), ("P7.png", [0, 0, 0, 255]), ("P6.png", [9, 200, 30, 255])] {
        let parts = cache::parts(&s);
        saved(&file(name), &picture(color));
        let now = both(&s);
        assert!(now != before, "{name}");
        let left = kept(&parts, &cache::parts(&s));
        assert!(left < parts.len() && left > 0, "{name}: {left} of {}", parts.len());
        before = now;
    }

    // What Unity's import says of a picture, and the material itself.
    saved(&file("P5.png.meta"), format!("guid: {}\n  sRGBTexture: 0\n", "5".repeat(32)).as_bytes());
    let now = both(&s);
    assert!(now != before);
    let material = fs::read_to_string(file("Surface.asset")).unwrap();
    saved(&file("Surface.asset"), material.replace("_MainBrightness: 0.2", "_MainBrightness: -0.4").as_bytes());
    assert!(both(&s) != now);
}

/// A picture that is gone is not shown from what was kept, and is there again once it is.
#[test]
fn a_picture_that_is_gone_is_not_shown() {
    let (_d, s) = project();
    let first = both(&s);
    let (file, away) = (s.project.join("Assets/P5.png"), s.project.join("Assets/away"));
    fs::rename(&file, &away).unwrap();
    let without = both(&s);
    assert!(without != first);
    fs::rename(&away, &file).unwrap();
    assert!(both(&s) == first);
}

/// Of a kept file that is cut short or of another program nothing is taken, and one that is told to stop leaves no half of one.
#[test]
fn a_damaged_file_and_one_told_to_stop() {
    let (_d, s) = project();
    let first = both(&s);
    let path = cache::path(&s, &Wearing::default());
    let whole = fs::read(&path).unwrap();
    for bytes in [&whole[..whole.len() / 2], &whole[..3], b"nothing of it"] {
        fs::write(&path, bytes).unwrap();
        assert!(both(&s) == first);
    }
    saved(&s.scene_or_prefab, (fs::read_to_string(&s.scene_or_prefab).unwrap() + "\n").as_bytes());
    let before = fs::read(&path).unwrap();
    let stop = std::sync::Arc::new(AtomicBool::new(true));
    assert!(load(&s, &Limits { cancel: Some(stop.clone()), ..Limits::default() }).is_err());
    assert!(fs::read(&path).unwrap() == before);
    stop.store(false, Ordering::Relaxed);
    assert!(load(&s, &Limits { cancel: Some(stop), ..Limits::default() }).is_ok());
}

/// After an update what was kept stands there until the avatar is read anew, by this version and with nothing taken from the other; it is
/// never taken for one of this version.
#[test]
fn what_another_version_kept_stands_there_until_it_is_read_anew() {
    let (_d, s) = project();
    let (wearing, limits) = (Wearing::default(), Limits::default());
    let now = both(&s);
    let path = cache::path(&s, &wearing);
    let mut other = Character::read(&now).unwrap();
    other.materials[0].name = "As it was".into();
    let updated = || {
        cache::rewritten(&s, 15, &other);
        let mut seen = vec![];
        let whole = load_first(&s, &wearing, &limits, &mut |c, _, what| seen.push((c.materials[0].name.clone(), what))).map(|l| {
            l.keep.map(|k| k.write().unwrap());
            l.character.write().unwrap()
        });
        (seen, whole)
    };
    let (seen, whole) = updated();
    assert_eq!(seen, [("As it was".to_string(), Sooner::Before)]);
    assert!(whole.unwrap() == now && cache::is_current(&s, &wearing));
    // Never for whoever does not say so, and not of files that are others now.
    cache::rewritten(&s, 15, &other);
    assert!(!cache::is_current(&s, &wearing) && load(&s, &limits).unwrap().write().unwrap() == now);
    saved(&s.project.join("Assets/P5.png"), &picture([0, 90, 200, 255]));
    assert!(updated().0.iter().all(|s| s.1 != Sooner::Before));
    let _ = fs::remove_file(path);
}
