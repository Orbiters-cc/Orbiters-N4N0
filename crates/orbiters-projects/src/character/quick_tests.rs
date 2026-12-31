//! The first picture of an avatar, of the small pictures of Unity's import: it is the avatar in all but how sharp it is, and nothing
//! is shown of an import that is not of the file as it is now.
use super::parts_tests::{aged, picture, project, saved};
use super::*;
use scene::artifact::tests::{install, saw, serialized, F};
use std::fs;

/// The import of a square picture as `format`, `sizes` of it one after the other.
fn import(format: i32, side: i32, sizes: &[Vec<u8>], bumps: bool) -> Vec<u8> {
    let fields = vec![
        F::Text("m_Name", "P"),
        F::Int("m_Width", side),
        F::Int("m_Height", side),
        F::Int("m_TextureFormat", format),
        F::Int("m_MipCount", sizes.len() as i32),
        F::Int("m_LightmapFormat", if bumps { 3 } else { 0 }),
        F::Typeless("image data", sizes.concat()),
        F::Int("m_After", 1),
    ];
    serialized(&[(1, 1006, vec![F::Text("m_Name", "P")]), (2800000, 28, fields)], &[])
}

fn small(import: Vec<u8>, side: u32) -> Result<image::RgbaImage> {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("import");
    fs::write(&file, import).unwrap();
    imported::small(&file, side)
}

#[test]
fn an_import_is_read_in_the_size_that_is_wanted() {
    // Each size in a colour of its own, its lowest row red.
    let size = |side: usize, c: [u8; 4]| -> Vec<u8> { (0..side * side).flat_map(|i| if i < side { [255, 0, 0, 255] } else { c }).collect() };
    let all = [size(8, [9, 9, 9, 255]), size(4, [0, 200, 40, 90]), size(2, [7, 7, 7, 255])];
    let img = small(import(4, 8, &all, false), 4).unwrap();
    assert_eq!((img.dimensions(), img.get_pixel(1, 0).0, img.get_pixel(1, 3).0), ((4, 4), [0, 200, 40, 90], [255, 0, 0, 255]));
    // The largest one where none has as many pixels, and halved where there is but a large one.
    assert_eq!(small(import(4, 8, &all, false), 100).unwrap().dimensions(), (8, 8));
    let img = small(import(4, 8, &all[..1], false), 2).unwrap();
    assert_eq!((img.dimensions(), img.get_pixel(0, 0).0), ((2, 2), [9, 9, 9, 255]));
    let swapped: Vec<u8> = all[1].chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    assert_eq!(small(import(14, 4, &[swapped], false), 4).unwrap().get_pixel(0, 0).0, [0, 200, 40, 90]);

    // Blocks: a colour, an alpha, two values.
    let green = [0xe0, 0x07, 0, 0, 0, 0, 0, 0];
    assert_eq!(small(import(10, 4, &[green.to_vec()], false), 4).unwrap().get_pixel(3, 3).0, [0, 255, 0, 255]);
    let half = [128, 0, 0, 0, 0, 0, 0, 0];
    assert_eq!(small(import(12, 4, &[[half, green].concat()], false), 4).unwrap().get_pixel(2, 1).0, [0, 255, 0, 128]);
    // A bump map gets the colour back that its import leaves out, whichever two it kept.
    let flat = small(import(27, 4, &[[half, half].concat()], true), 4).unwrap().get_pixel(0, 0).0;
    assert!(flat[0] == 128 && flat[1] == 128 && flat[2] >= 254 && flat[3] == 255, "{flat:?}");
    let steep = small(import(4, 1, &[vec![255, 128, 255, 218]], true), 4).unwrap().get_pixel(0, 0).0;
    assert!(steep[0] == 218 && (214..=220).contains(&steep[2]), "{steep:?}");

    // What is not read here, and what is cut short.
    assert!(small(import(28, 4, &[vec![0; 64]], false), 4).is_err());
    assert!(small(import(4, 4, &[vec![0; 60]], false), 4).is_err());
    let whole = import(4, 8, &all, false);
    assert!(small(whole[..whole.len() - 300].to_vec(), 8).is_err());
}

/// What was shown first, if anything was, and the whole of it.
fn shown(s: &Source) -> (Option<Arc<Character>>, Vec<u8>) {
    let _ = fs::remove_file(cache::path(s, &Wearing::default()));
    let mut seen = vec![];
    let whole = load_first(s, &Wearing::default(), &Limits::default(), &mut |c, _, _| seen.push(c)).unwrap();
    assert!(seen.len() < 2);
    (seen.pop(), whole.character.write().unwrap())
}

fn colour(c: &Character) -> [u8; 3] {
    let p = &c.pictures[c.materials[c.meshes[0].submeshes[0].material].picture.unwrap()];
    let img = image::load_from_memory(&p.data).unwrap().into_rgb8();
    img.get_pixel(img.width() / 2, img.height() / 2).0
}

#[test]
fn it_is_the_same_avatar_and_only_of_what_is_there() {
    let (_d, s) = project();
    let whole = load(&s, &Limits::default()).unwrap();
    let bytes = whole.write().unwrap();
    // All of its files are small ones.
    let (first, after) = shown(&s);
    let first = first.expect("a first look");
    assert!(after == bytes, "the first look changes nothing of the whole one");
    let shape = |c: &Character| Character { materials: vec![], pictures: vec![], left_out: vec![], ..c.clone() }.write().unwrap();
    assert!(shape(&first) == shape(&whole));
    let look = |c: &Character| c.materials.iter().map(|m| (m.name.clone(), m.color, m.alpha, m.picture.is_some(), m.emission_picture.is_some(), m.surface_picture.is_some())).collect::<Vec<_>>();
    assert_eq!(look(&first), look(&whole));
    assert_eq!(colour(&first), colour(&whole));

    // One is long to read, and there is no import of it: it is waited for.
    let file = s.project.join("Assets/P5.png");
    let mut long = picture([0, 90, 200, 255]);
    long.resize(1 << 20, 0);
    saved(&file, &long);
    let guid = "5".repeat(32);
    let (first, bytes) = shown(&s);
    assert!(first.is_none());
    // One there is, as blue as the file; the whole one is as it was.
    let blue: Vec<u8> = [0, 90, 200, 255].repeat(64);
    install(&s.project, &guid, &import(4, 8, &[blue], false));
    assert!(shown(&s).0.is_none(), "Unity never saw it");
    let seen = ["Assets/P5.png", "Assets/P5.png.meta"];
    saw(&s.project, &seen);
    let (first, after) = shown(&s);
    assert!(after == bytes);
    let whole = Character::read(&bytes).unwrap();
    assert!(colour(&first.unwrap()).iter().zip(colour(&whole)).all(|(a, b)| a.abs_diff(b) < 4));
    // Unity saw another one, or what it was made of or by has changed; and one it made in another way than the file is.
    aged(&file, 50);
    assert!(shown(&s).0.is_none());
    saw(&s.project, &seen);
    assert!(shown(&s).0.is_some());
    let meta = file.with_file_name("P5.png.meta");
    fs::write(&meta, format!("guid: {guid}\n  isReadable: 1\n")).unwrap();
    aged(&meta, 60);
    assert!(shown(&s).0.is_none());
    saw(&s.project, &seen);
    assert!(shown(&s).0.is_some());
    fs::write(&meta, format!("guid: {guid}\n  alphaUsage: 2\n")).unwrap();
    saw(&s.project, &seen);
    assert!(shown(&s).0.is_none());
}
