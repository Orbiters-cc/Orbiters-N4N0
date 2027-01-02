//! What a shader lays over an avatar's base picture, eyes drawn by a shader, and what hangs by a constraint. Each made-up case was
//! seen going wrong before.
use super::tests::{fixture, material_fixture};
use super::*;
use std::fs;

const POIYOMI: &str = "Hidden/Locked/.poiyomi/Poiyomi Toon/123";
const RED: [u8; 4] = [200, 0, 0, 255];
const GOLD: [u8; 4] = [255, 200, 40, 255];

/// Pictures: 5 the red base, 6 half gold and half black, 7 a mask that is white on its left half (red channel) and right (green).
fn load_with(shader: &str, textures: &[(&str, &str)], floats: &str, colors: &str) -> Character {
    load_by(shader, "", textures, floats, colors)
}

/// The same with a shader's file that says its version and declares these numbers (`_Name = its default`).
fn load_by(shader: &str, says: &str, textures: &[(&str, &str)], floats: &str, colors: &str) -> Character {
    let (_d, s) = project_by(shader, says, textures, floats, colors);
    Character::clone(&load(&s, &Limits::default()).unwrap())
}

pub(super) fn project_by(shader: &str, says: &str, textures: &[(&str, &str)], floats: &str, colors: &str) -> (tempfile::TempDir, Source) {
    let maps: String = textures
        .iter()
        .map(|(k, g)| format!("    - {k}:\n        m_Texture: {{fileID: 2800000, guid: {}}}\n        m_Scale: {{x: 1, y: 1}}\n        m_Offset: {{x: 0, y: 0}}\n", g.repeat(32)))
        .collect();
    let lines = |t: &str, sep: char| t.split(sep).filter(|v| !v.trim().is_empty()).map(|v| format!("    - {}\n", v.trim())).collect::<String>();
    let (d, s) = material_fixture(shader, &format!("    m_TexEnvs:\n{maps}    m_Floats:\n{}    m_Colors:\n{}", lines(floats, ','), lines(colors, ';')));
    let dir = s.project.join("Assets");
    if let Some((version, numbers)) = says.split_once(':') {
        let numbers: String = numbers.split(',').filter_map(|n| n.split_once('=')).map(|(n, v)| format!("    [ThryToggleUI(true)] {} (\"<size=13><b>A number (0, 1)</b></size>--{{offset:1}}\", Range(0, 1)) = {}\n", n.trim(), v.trim())).collect();
        let label = format!("    [HideInInspector] shader_master_label (\"<color=#E75898ff>Poiyomi {version}</color>\", Float) = 0\n");
        fs::write(dir.join("Style.shader"), format!("Shader \"{shader}\"\n{{\nProperties\n{{\n{label}{numbers}}}\nSubShader {{ }}\n}}\n")).unwrap();
    }
    let halves = |a: [u8; 4], b: [u8; 4]| image::RgbaImage::from_fn(8, 8, |x, _| image::Rgba(if x < 4 { a } else { b }));
    for (guid, img) in [("5", halves(RED, RED)), ("6", halves(GOLD, [0, 0, 0, 255])), ("7", halves([255, 0, 0, 255], [0, 255, 0, 255])), ("8", halves(GOLD, GOLD))] {
        img.save(dir.join(format!("P{guid}.png"))).unwrap();
        fs::write(dir.join(format!("P{guid}.png.meta")), format!("guid: {}\n", guid.repeat(32))).unwrap();
    }
    // Unity's own file of two pictures, 4 by 4, two colours a block, the lowest row first: black, and gold with a black corner
    // at the top right.
    let film = "%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n--- !u!187 &18700000\nTexture2DArray:\n  m_ColorSpace: 1\n  m_Format: 96\n  m_Width: 4\n  m_Height: 4\n  m_Depth: 2\n  image data: 16\n  _typelessdata: 000000000000000045fe000000005050\n";
    fs::write(dir.join("P9.asset"), film).unwrap();
    fs::write(dir.join("P9.asset.meta"), format!("guid: {}\n", "9".repeat(32))).unwrap();
    // The same two in the finer kind, sixteen bytes a block.
    let fine = "400000000000feff0100000000000000c03f800ca000feff0100000000ff00ff";
    let film = film.replace("Format: 96", "Format: 109").replace("data: 16", "data: 32").replace("000000000000000045fe000000005050", fine);
    fs::write(dir.join("PA.asset"), film).unwrap();
    fs::write(dir.join("PA.asset.meta"), format!("guid: {}\n", "a".repeat(32))).unwrap();
    (d, s)
}

fn close(a: [u8; 3], b: [u8; 4]) -> bool {
    (0..3).all(|i| a[i].abs_diff(b[i]) <= 12)
}
/// The base colour at a place of the picture, 0 to 1 from the left.
fn base(c: &Character, x: f32) -> [u8; 3] {
    let m = &c.materials[0];
    let at = m.picture.map_or([255; 3], |p| pixel(c, p, x));
    std::array::from_fn(|i| (f32::from(at[i]) * m.color[i]).round() as u8)
}
fn pixel(c: &Character, picture: usize, x: f32) -> [u8; 3] {
    let img = image::load_from_memory(&c.pictures[picture].data).unwrap().to_rgb8();
    img.get_pixel((x * img.width() as f32) as u32, img.height() / 2).0
}
/// How strongly it glows there.
fn glow(c: &Character, x: f32) -> f32 {
    let m = &c.materials[0];
    m.emission[0] * m.emission_picture.map_or(1., |p| f32::from(pixel(c, p, x)[0]) / 255.)
}

#[test]
fn a_glow_left_over_from_liltoon_does_not_light_a_poiyomi_body() {
    let floats = "_lilToonVersion: 43, _UseEmission: 1, _EmissionBlend: 1, _EnableEmission: 0, _EmissionStrength: 2, _LightingMode: 6";
    let white = "_EmissionColor: {r: 1, g: 1, b: 1, a: 1}";
    let c = load_with(POIYOMI, &[("_MainTex", "5")], floats, white);
    assert!(glow(&c, 0.5) < 0.01, "{}", glow(&c, 0.5));
    assert!(close(base(&c, 0.5), RED));
    assert!(glow(&load_with("lilToon", &[("_MainTex", "5")], floats, white), 0.5) > 0.9);
}

#[test]
fn a_glow_keeps_to_its_mask() {
    let glowing = "_EnableEmission: 1, _EmissionStrength: 1";
    let white = "_EmissionColor: {r: 1, g: 1, b: 1, a: 1}";
    let maps = [("_MainTex", "5"), ("_EmissionMap", "8"), ("_EmissionMask", "7")];
    let c = load_with(POIYOMI, &maps, glowing, white);
    assert!(glow(&c, 0.2) > 0.9 && glow(&c, 0.8) < 0.05, "{} {}", glow(&c, 0.2), glow(&c, 0.8));
    assert!(close(base(&c, 0.5), RED));
    // Its other channel, and turned round.
    let c = load_with(POIYOMI, &maps, &format!("{glowing}, _EmissionMaskChannel: 1"), white);
    assert!(glow(&c, 0.2) < 0.05 && glow(&c, 0.8) > 0.9);
    let c = load_with(POIYOMI, &maps, &format!("{glowing}, _EmissionMaskInvert: 1"), white);
    assert!(glow(&c, 0.2) < 0.05 && glow(&c, 0.8) > 0.9);
    let c = load_with("lilToon", &[("_MainTex", "5"), ("_EmissionMap", "8"), ("_EmissionBlendMask", "7")], "_lilToonVersion: 44, _UseEmission: 1", white);
    assert!(glow(&c, 0.2) > 0.9 && glow(&c, 0.8) > 0.0 && c.materials[0].picture.is_some());
}

/// A matcap as the glow's picture is laid by the view: never its picture over the body by the mesh's UV.
#[test]
fn a_glow_laid_by_the_view_is_no_picture_on_the_body() {
    let c = load_with(
        POIYOMI,
        &[("_MainTex", "5"), ("_EmissionMap", "6")],
        "_EnableEmission: 1, _EmissionStrength: 1, _EmissionMapUV: 9",
        "_EmissionColor: {r: 1, g: 1, b: 1, a: 1}",
    );
    let (l, r) = (glow(&c, 0.2), glow(&c, 0.8));
    assert!((l - r).abs() < 0.02 && (0.4..0.6).contains(&l), "{l} {r}");
}

/// A glow of the base colour is as dark as that is, and one with no strength is none.
#[test]
fn a_glow_takes_the_base_colour_and_its_strength() {
    let white = "_EmissionColor: {r: 1, g: 1, b: 1, a: 1}";
    let c = load_with(POIYOMI, &[("_MainTex", "5")], "_EnableEmission: 1, _EmissionStrength: 1, _EmissionBaseColorAsMap: 1", white);
    assert!(c.materials[0].emission[1] < 0.01 && c.materials[0].emission[0] > 0.3, "{:?}", c.materials[0].emission);
    let c = load_with(POIYOMI, &[("_MainTex", "5"), ("_EmissionMap", "8")], "_EnableEmission: 1", white);
    assert_eq!(c.materials[0].emission, [0.; 3]);
}

/// A mask that cannot be read lets nothing glow and nothing cover: never a body all white.
#[test]
fn a_glow_or_a_layer_whose_mask_cannot_be_read_is_left_out() {
    let white = "_EmissionColor: {r: 1, g: 1, b: 1, a: 1}";
    let glowing = "_EnableEmission: 1, _EmissionStrength: 5";
    let gone = [("_MainTex", "5"), ("_EmissionMask", "f")];
    for more in ["", ", _EmissionMaskInvert: 1", ", _EmissionBaseColorAsMap: 1"] {
        let c = load_with(POIYOMI, &gone, &format!("{glowing}{more}"), white);
        assert_eq!(c.materials[0].emission, [0.; 3], "{more}");
        assert!(close(base(&c, 0.5), RED), "{more}");
    }
    for maps in [[("_MainTex", "5"), ("_Matcap", "8"), ("_MatcapMask", "f")], [("_MainTex", "5"), ("_Matcap", "f"), ("_MatcapMask", "7")]] {
        let c = load_with(POIYOMI, &maps, "_MatcapEnable: 1, _MatcapReplace: 1, _MatcapIntensity: 1", "");
        assert!(close(base(&c, 0.2), RED) && close(base(&c, 0.8), RED) && c.materials[0].rims.is_empty(), "{:?}", base(&c, 0.2));
    }
}

/// Where another UV lays a glow is not known here: it is faint all over, however strong its few places are.
#[test]
fn a_glow_by_another_uv_does_not_light_the_whole_body() {
    let white = "_EmissionColor: {r: 1, g: 1, b: 1, a: 1}";
    for (map, floats) in [("_EmissionMap", "_EmissionMapUV: 1"), ("_EmissionMask", "_EmissionMaskUV: 1")] {
        let c = load_with(POIYOMI, &[("_MainTex", "5"), (map, "6")], &format!("_EnableEmission: 1, _EmissionStrength: 8, {floats}"), white);
        assert!((0.05..0.3).contains(&glow(&c, 0.5)), "{map} {}", glow(&c, 0.5));
        assert!(close(base(&c, 0.5), RED));
    }
}

/// A matcap that is off is nothing, one that is on is the ball it is where its mask lets it, never a picture on the UV.
#[test]
fn a_matcap_is_laid_where_its_mask_is() {
    let maps = [("_MainTex", "5"), ("_Matcap", "6"), ("_MatcapMask", "7")];
    let c = load_with(POIYOMI, &maps, "_MatcapEnable: 0, _MatcapReplace: 1", "");
    assert!(close(base(&c, 0.2), RED) && close(base(&c, 0.8), RED));
    let c = load_with(POIYOMI, &maps, "_MatcapEnable: 1, _MatcapReplace: 1, _MatcapIntensity: 1", "");
    // Nothing of it is in the body's own picture.
    assert!(close(base(&c, 0.2), RED) && close(base(&c, 0.8), RED), "{:?}", base(&c, 0.2));
    let [ball, laid] = c.materials[0].rims[..] else { panic!("{:?}", c.materials[0].rims) };
    assert!(ball.blend == RimBlend::Ball && laid.blend == RimBlend::Replace && laid.laid == 1. && laid.glow == 0., "{laid:?}");
    // Half gold, half black, as it is in the file; and where its mask is red.
    assert!(close(pixel(&c, ball.picture.unwrap(), 0.2), GOLD) && close(pixel(&c, ball.picture.unwrap(), 0.8), [0, 0, 0, 255]));
    let mask = image::load_from_memory(&c.pictures[laid.picture.unwrap()].data).unwrap().to_rgba8();
    assert!(mask.get_pixel(mask.width() / 8, 0).0[3] > 250 && mask.get_pixel(mask.width() * 7 / 8, 0).0[3] < 5);
    // One that cannot be shown so, by the reflection or with two blends, is its middle colour, alike all over.
    for floats in ["_MatcapUVMode: 2", "_MatcapAdd: 0.01"] {
        let c = load_with(POIYOMI, &maps, &format!("_MatcapEnable: 1, _MatcapReplace: 1, _MatcapIntensity: 1, {floats}"), "");
        let (a, b) = (base(&c, 0.1), base(&c, 0.3));
        assert!(a[1] > 100 && a[0].abs_diff(b[0]) < 6 && c.materials[0].rims.is_empty(), "{floats} {a:?} {b:?}");
    }
    // What glows of it is laid with it, and what comes after takes the colour the body has without.
    let c = load_with(POIYOMI, &maps, "_MatcapEnable: 1, _MatcapReplace: 1, _MatcapEmissionStrength: 2, _Matcap2Enable: 1, _Matcap2EmissionStrength: 1, _Matcap2BaseColorMix: 1", "");
    assert!(c.materials[0].rims[1].glow == 2. && glow(&c, 0.5) > 0.3 && c.materials[0].emission[1] < 0.02, "{:?}", c.materials[0].emission);
    let lil = load_with("lilToon", &[("_MainTex", "5"), ("_MatCapTex", "6")], "_lilToonVersion: 44, _UseMatCap: 1, _MatCapBlendMode: 3, _MatCapBlend: 0.5", "");
    assert!(lil.materials[0].rims.len() == 2 && lil.materials[0].rims[1].blend == RimBlend::Multiply && lil.materials[0].rims[1].laid == 0.5, "{:?}", lil.materials[0].rims);
}

/// What a matcap makes glow is in the colour of the body it is laid on, however strong: dark fur stays dark and stripes keep their
/// colour, never white all over.
#[test]
fn a_matcap_glows_in_the_colour_under_it() {
    let light = |c: &Character, x: f32| {
        let m = &c.materials[0];
        let at = m.emission_picture.map_or([255; 3], |p| pixel(c, p, x));
        (0..3).map(|i| m.emission[i] * scene::material::srgb_to_linear(f32::from(at[i]) / 255.)).collect::<Vec<_>>()
    };
    let gold = |i: usize| scene::material::srgb_to_linear(f32::from(GOLD[i]) / 255.);
    // Half gold, half black, and a white matcap that only glows: by its own strength and by what it adds to the light.
    let glows = "_MatcapEnable: 1, _MatcapReplace: 0, _MatcapEmissionStrength: 3, _MatcapAddToLight: 1, _MatcapBaseColorMix";
    let c = load_with(POIYOMI, &[("_MainTex", "6")], &format!("{glows}: 1"), "");
    let (l, r) = (light(&c, 0.2), light(&c, 0.8));
    assert!((0..3).all(|i| (l[i] - 4. * gold(i)).abs() < 0.2 && r[i] < 0.05), "{l:?} {r:?}");
    let c = load_with(POIYOMI, &[("_MainTex", "6")], &format!("{glows}: 0"), "");
    assert!(light(&c, 0.8).iter().all(|v| (v - 4.).abs() < 0.05), "{:?}", light(&c, 0.8));
    // The second takes the colour the first has left, and one whose picture is gone changes nothing of that.
    let second = "_Matcap2Enable: 1, _Matcap2EmissionStrength: 2, _Matcap2BaseColorMix: 1";
    let blue = "_MatcapColor: {r: 0, g: 0, b: 1, a: 1}";
    let c = load_with(POIYOMI, &[("_MainTex", "6")], &format!("_MatcapEnable: 1, _MatcapReplace: 1, {second}"), blue);
    assert!((0..3).all(|i| (light(&c, 0.8)[i] - [0., 0., 2.][i]).abs() < 0.05), "{:?}", light(&c, 0.8));
    let c = load_with(POIYOMI, &[("_MainTex", "6"), ("_Matcap", "f")], &format!("_MatcapEnable: 1, _MatcapReplace: 1, {second}"), blue);
    assert!(light(&c, 0.8)[2] < 0.05 && light(&c, 0.2)[0] > 1.8, "{:?} {:?}", light(&c, 0.2), light(&c, 0.8));
}

/// All the blends of one matcap lay the same colour, that of the body before any of them.
#[test]
fn the_blends_of_a_matcap_lay_one_colour() {
    let half = "_MatcapColor: {r: 0.5, g: 0.5, b: 0.5, a: 1}";
    let c = load_with(POIYOMI, &[("_MainTex", "6")], "_MatcapEnable: 1, _MatcapReplace: 1, _MatcapAdd: 1, _MatcapBaseColorMix: 1", half);
    // Half as light, and that added once more: as light as it was.
    let grey = scene::material::srgb_to_linear(0.5);
    let want: [f32; 3] = std::array::from_fn(|i| 2. * grey * scene::material::srgb_to_linear(f32::from(GOLD[i]) / 255.));
    let got = base(&c, 0.2);
    assert!((0..3).all(|i| (scene::material::srgb_to_linear(f32::from(got[i]) / 255.) - want[i]).abs() < 0.04), "{got:?} {want:?}");
}

/// A glow that takes the base's place is laid there and glows, and one for the dark is not lost in the light.
#[test]
fn a_glow_in_place_of_the_base_and_one_for_the_dark() {
    let maps = [("_MainTex", "5"), ("_EmissionMask", "7")];
    let half = "_EmissionColor: {r: 0.5, g: 0.5, b: 0.5, a: 1}";
    let c = load_with(POIYOMI, &maps, "_EnableEmission: 1, _EmissionStrength: 1, _EmissionReplace0: 1", half);
    // Half as bright as white, and that laid over half of the red: 0.5 + 0.5 x 0.5.
    assert!((glow(&c, 0.2) - 0.75).abs() < 0.05 && glow(&c, 0.8) < 0.02, "{} {}", glow(&c, 0.2), glow(&c, 0.8));
    assert!(base(&c, 0.2)[0] < 160 && close(base(&c, 0.8), RED), "{:?}", base(&c, 0.2));
    let dark = "_EnableEmission: 1, _EmissionStrength: 2, _EnableGITDEmission: 1, _GITDEMinEmissionMultiplier: 1, _GITDEMaxEmissionMultiplier: 0";
    let c = load_with(POIYOMI, &maps, dark, "_EmissionColor: {r: 1, g: 1, b: 1, a: 1}");
    assert!((glow(&c, 0.2) - 1.).abs() < 0.05, "{}", glow(&c, 0.2));
}

/// An eye played from a stack of pictures has the picture it stands at, never a white ball.
#[test]
fn a_film_shows_the_picture_it_stands_at() {
    for kind in ["9", "a"] {
        let film = |more: &str| load_with(POIYOMI, &[("_FlipbookTexArray", kind)], &format!("_EnableFlipbook: 1, _FlipbookReplace: 1{more}"), "");
        let c = film("");
        assert!(close(base(&c, 0.2), [0; 4]) && close(base(&c, 0.8), [0; 4]), "{kind} {:?}", base(&c, 0.2));
        let c = film(", _FlipbookManualFrameControl: 1, _FlipbookCurrentFrame: 1");
        // (So small a picture loses a little colour beside the black when it is packed.)
        let gold = |x| (0..3).all(|i| base(&c, x)[i].abs_diff(GOLD[i]) <= 20);
        assert!(gold(0.2) && gold(0.8), "{kind} {:?} {:?}", base(&c, 0.2), base(&c, 0.8));
        let top = image::load_from_memory(&c.pictures[c.materials[0].picture.unwrap()].data).unwrap().to_rgb8();
        assert!(top.get_pixel(3, 0).0.iter().all(|v| *v < 60), "{kind} {:?}", top.get_pixel(3, 0));
    }
}

/// A decal lies in its own rectangle.
#[test]
fn a_decal_lies_where_it_is_put() {
    let c = load_with(
        POIYOMI,
        &[("_MainTex", "5"), ("_DecalTexture", "8")],
        "_DecalEnabled: 1, _DecalBlendAlpha: 1",
        "_DecalPosition: {r: 0.25, g: 0.5, b: 0, a: 0}; _DecalScale: {r: 0.5, g: 1, b: 1, a: 0}",
    );
    assert!(close(base(&c, 0.2), GOLD) && close(base(&c, 0.8), RED), "{:?} {:?}", base(&c, 0.2), base(&c, 0.8));
}

/// lilToon's second picture that has not dissolved in yet is not on the body.
#[test]
fn a_dissolved_picture_is_only_where_it_shows() {
    let maps = [("_MainTex", "5"), ("_Main2ndTex", "8")];
    let dissolve = |border: f32| {
        let c = load_with(
            "lilToon",
            &maps,
            "_UseMain2ndTex: 1, _lilToonVersion: 45",
            &format!("_Main2ndDissolveParams: {{r: 2, g: 1, b: {border}, a: 0.01}}; _Main2ndDissolvePos: {{r: 0, g: 0, b: 0, a: 0}}"),
        );
        (base(&c, 0.2), base(&c, 0.8))
    };
    let (left, right) = dissolve(1.);
    assert!(close(left, RED) && close(right, RED), "{left:?} {right:?}");
    let (left, right) = dissolve(0.5);
    assert!(close(left, RED) && close(right, GOLD), "{left:?} {right:?}");
}

/// The colours people choose in the material, not those of the bare picture.
#[test]
fn a_shifted_hue_is_seen() {
    let c = load_with(
        POIYOMI,
        &[("_MainTex", "5")],
        "_MainColorAdjustToggle: 1, _MainHueShiftToggle: 1, _MainHueShift: 0.3333333, _MainHueShiftColorSpace: 1, _MainHueShiftReplace: 1",
        "",
    );
    assert!(close(base(&c, 0.5), [0, 200, 0, 255]), "{:?}", base(&c, 0.5));
    let c = load_with("lilToon", &[("_MainTex", "5")], "_lilToonVersion: 44", "_MainTexHSVG: {r: 0.6666667, g: 1, b: 1, a: 1}");
    assert!(close(base(&c, 0.5), [0, 0, 200, 255]), "{:?}", base(&c, 0.5));
}

/// One hue shift is another colour in every generation of Poiyomi. Its material does not say which: its shader's file does, and
/// a number saved before the shader had it has the shader's own default.
#[test]
fn a_hue_is_turned_as_its_shader_turns_it() {
    let red = [("_MainTex", "5")];
    let shifted = |says: &str, more: &str| base(&load_by(POIYOMI, says, &red, &format!("_MainColorAdjustToggle: 1, _MainHueShiftToggle: 1{more}"), ""), 0.5);
    const HAS: &str = "_MainColorAdjustToggle = 0, _MainHueShiftToggle = 0, _MainHueShift = 0";
    // A third of a turn, from red: green, or OKLab's.
    let (plain, lab) = ([0, 200, 0, 255], [0, 136, 0, 255]);
    let third = ", _MainHueShift: 0.3333333";
    for (says, more, wanted) in [
        (format!("8.0.426: {HAS}"), "", plain),
        (format!("9.0.57: {HAS}"), "", lab),
        // (Left by a newer shader.)
        (format!("9.0.57: {HAS}"), ", _MainHueShiftColorSpace: 1", lab),
        (format!("9.3.64: {HAS}, _MainHueShiftColorSpace = 0"), "", lab),
        (format!("9.3.64: {HAS}, _MainHueShiftColorSpace = 0"), ", _MainHueShiftColorSpace: 1", plain),
        // Switched on in the material, and no part of the shader it has now.
        ("9.3.64: _EnableEmission = 0".into(), "", RED),
    ] {
        let c = shifted(&says, &format!("{third}{more}"));
        assert!(close(c, wanted), "{says}{more}: {c:?}");
    }
    // The oldest turns about grey, a sixth of a turn from red no full yellow, and has no switch for the rest.
    let sixth = |says: &str| base(&load_by(POIYOMI, says, &red, "_MainHueShiftToggle: 1, _MainHueShift: 0.1666667", ""), 0.5);
    let c = sixth("V7.0.17: _MainHueShiftToggle = 0");
    assert!(close(c, [167, 167, 0, 255]), "{c:?}");
    let c = sixth("Pro V7.3.050: _MainHueShiftToggle = 0");
    assert!(close(c, [200, 200, 0, 255]), "{c:?}");
    // Its saturation is always there and comes before the colour; the next one's is part of the switch.
    for (version, wanted) in [("V7.0.17", [115, 0, 0, 255]), ("Pro V7.3.050", RED)] {
        let c = load_by(POIYOMI, &format!("{version}: _MainHueShiftToggle = 0, _Saturation = 0"), &red, "_MainHueShiftToggle: 0, _Saturation: -1", "_Color: {r: 1, g: 0, b: 0, a: 1}");
        assert!(close(base(&c, 0.5), wanted), "{version}: {:?}", base(&c, 0.5));
    }
}

/// Brightness was added before Poiyomi 9 and multiplies since; each part of the colour adjustment has its own mask.
#[test]
fn a_colour_adjustment_is_that_of_its_shader() {
    const HAS: &str = "_MainColorAdjustToggle = 0, _MainBrightness = 0, _Saturation = 0, _MainBrightnessGlobalMask = 0, _ColorGradingToggle = 0";
    let adjusted = |version: &str, maps: &[(&str, &str)], more: &str| {
        let c = load_by(POIYOMI, &format!("{version}: {HAS}"), maps, &format!("_MainColorAdjustToggle: 1, {more}"), "");
        (base(&c, 0.2), base(&c, 0.8))
    };
    let red = [("_MainTex", "5")];
    let (c, _) = adjusted("8.0.426", &red, "_MainBrightness: 0.2");
    assert!(close(c, [225, 124, 124, 255]), "{c:?}");
    let (c, _) = adjusted("9.1.30", &red, "_MainBrightness: -0.5");
    assert!(close(c, [147, 0, 0, 255]), "{c:?}");
    // Darker only where the first global mask's green says: on the right.
    let (left, right) = adjusted("9.1.30", &[("_MainTex", "5"), ("_GlobalMaskTexture0", "7")], "_MainBrightness: -1, _MainBrightnessGlobalMask: 2");
    assert!(close(left, RED) && close(right, [0; 4]), "{left:?} {right:?}");
    // A gradient in place of the colours: gold for the dark, black for the bright.
    let maps = [("_MainTex", "5"), ("_MainGradationTex", "6")];
    let (c, _) = adjusted("9.1.30", &maps, "_ColorGradingToggle: 1, _MainGradationStrength: 1");
    assert!(close(c, [0, 147, 5, 255]), "{c:?}");
    let (c, _) = adjusted("9.1.30", &maps, "_ColorGradingToggle: 0, _MainGradationStrength: 1");
    assert!(close(c, RED), "{c:?}");
}

/// Colours chosen once for the whole material, and those laid by the channels of one mask.
#[test]
fn theme_and_mask_colours_are_seen() {
    let theme = "_GlobalThemeColor1: {r: 0, g: 0, b: 2, a: 1}; _Color: {r: 1, g: 1, b: 1, a: 1}";
    let has = "_ColorThemeIndex = 0, _GlobalThemeHue1 = 0, _GlobalThemeValue1 = 0";
    let c = load_by(POIYOMI, &format!("9.3.64: {has}"), &[], "_ColorThemeIndex: 2", theme);
    assert!(c.materials[0].color[0] < 0.01 && c.materials[0].color[2] >= 1., "{:?}", c.materials[0].color);
    let c = load_by(POIYOMI, &format!("9.3.64: {has}"), &[], "_ColorThemeIndex: 2, _GlobalThemeHue1: 0.3333333, _GlobalThemeValue1: -0.75", theme);
    // From blue on to red, a quarter as bright.
    let m = c.materials[0].color;
    assert!((m[0] - 0.735).abs() < 0.02 && m[1] < 0.01 && m[2] < 0.01, "{m:?}");

    let maps = [("_MainTex", "5"), ("_RGBMask", "7")];
    let colors = "_RedColor: {r: 0, g: 0, b: 1, a: 1}; _GreenColor: {r: 1, g: 1, b: 1, a: 1}; _BlueColor: {r: 0, g: 1, b: 0, a: 0}; _AlphaColor: {r: 0, g: 1, b: 0, a: 0}";
    let c = load_by(POIYOMI, "8.0.426: _RGBMaskEnabled = 0", &maps, "_RGBMaskEnabled: 1", colors);
    assert!(close(base(&c, 0.2), [0, 0, 255, 255]) && close(base(&c, 0.8), [255; 4]), "{:?} {:?}", base(&c, 0.2), base(&c, 0.8));
    // Each switched on by itself, in the way it says (2: times), by the channel it says.
    let has = "9.3.64: _RGBMaskEnabled = 0, _RGBARedEnable = 0, _RGBAGreenEnable = 0, _RGBAGreenBlendType = 0, _RgbGreenMaskChannel = 0";
    let c = load_by(POIYOMI, has, &maps, "_RGBMaskEnabled: 1, _RGBARedEnable: 0, _RGBAGreenEnable: 1, _RGBAGreenBlendType: 2, _RgbGreenMaskChannel: 1", colors.replace("_GreenColor: {r: 1", "_GreenColor: {r: 0").as_str());
    assert!(close(base(&c, 0.2), RED) && close(base(&c, 0.8), [0; 4]), "{:?} {:?}", base(&c, 0.2), base(&c, 0.8));
}

/// A detail picture, a glow and a decal of another hue, and the last word on the whole picture.
#[test]
fn what_else_changes_a_colour_is_seen() {
    let red = [("_MainTex", "5")];
    let c = load_by(POIYOMI, "9.3.64: _DetailEnabled = 0, _DetailBrightness = 1", &red, "_DetailEnabled: 1, _DetailBrightness: 0.5", "");
    assert!(close(base(&c, 0.5), [147, 0, 0, 255]), "{:?}", base(&c, 0.5));
    let glowing = "_EnableEmission: 1, _EmissionStrength: 1, _EmissionHueShiftEnabled: 1, _EmissionHueShift: 0.3333333";
    let has = "8.0.426: _EnableEmission = 0, _EmissionHueShiftEnabled = 0";
    let c = load_by(POIYOMI, has, &red, glowing, "_EmissionColor: {r: 1, g: 0, b: 0, a: 1}");
    let e = c.materials[0].emission;
    assert!(e[0] < 0.02 && e[1] > 0.95 && e[2] < 0.02, "{e:?}");
    let c = load_by(
        POIYOMI,
        "8.0.426: _DecalEnabled = 0, _DecalHueShiftEnabled = 0",
        &[],
        "_DecalEnabled: 1, _DecalBlendAlpha: 1, _DecalHueShiftEnabled: 1, _DecalHueShift: 0.3333333",
        "_DecalColor: {r: 1, g: 0, b: 0, a: 1}",
    );
    assert!(close(base(&c, 0.5), [0, 255, 0, 255]), "{:?}", base(&c, 0.5));
    let c = load_by(POIYOMI, "9.3.64: _PostProcess = 0, _PPSaturation = 1, _PPBrightness = 1", &[], "_PostProcess: 1, _PPSaturation: 0, _PPBrightness: 0.5", "_Color: {r: 0, g: 1, b: 0, a: 1}");
    // 0.59 of white, half as bright.
    assert!(close(base(&c, 0.5), [148, 148, 148, 255]), "{:?}", base(&c, 0.5));
}

/// lilToon corrects the picture and tints it then; VRChat's own toon shader has a hue and four colours of its own.
#[test]
fn the_other_toon_shaders_colours_are_seen() {
    let c = load_with("lilToon", &[("_MainTex", "5")], "_lilToonVersion: 44", "_MainTexHSVG: {r: 0.3333333, g: 1, b: 1, a: 1}; _Color: {r: 0, g: 1, b: 0, a: 1}");
    assert!(close(base(&c, 0.5), [0, 200, 0, 255]), "{:?}", base(&c, 0.5));
    let c = load_with("lilToon", &[("_MainTex", "5"), ("_MainGradationTex", "6")], "_lilToonVersion: 44, _MainGradationStrength: 1", "");
    assert!(close(base(&c, 0.5), [0, 147, 5, 255]), "{:?}", base(&c, 0.5));
    let toon = |keyword: &str, maps: &[(&str, &str)], floats: &str, colors: &str| {
        load_with("VRChat/Mobile/Toon Standard", maps, floats, &format!("{colors}\n  m_ValidKeywords:\n  - {keyword}"))
    };
    let maps = [("_MainTex", "5"), ("_ColorMask", "7")];
    let c = toon("USE_HUE_SHIFT", &[("_MainTex", "5"), ("_HueShiftMask", "7")], "_HueShift: 1.0471976, _HueShiftMaskChannel: 3", "_Color: {r: 1, g: 1, b: 1, a: 1}");
    assert!(close(base(&c, 0.5), [167, 167, 0, 255]), "{:?}", base(&c, 0.5));
    let blue = "_ColorMaskColor1: {r: 0, g: 0, b: 1, a: 1}; _ColorMaskColor2: {r: 0, g: 0, b: 1, a: 0}; _ColorMaskColor3: {r: 0, g: 0, b: 1, a: 0}; _ColorMaskColor4: {r: 0, g: 0, b: 1, a: 0}";
    let c = toon("USE_COLOR_MASK", &maps, "", blue);
    // The red's own grey, 0.3 of it, in blue.
    assert!(close(base(&c, 0.2), [0, 0, 116, 255]) && close(base(&c, 0.8), RED), "{:?} {:?}", base(&c, 0.2), base(&c, 0.8));
}

const ASTRAL: &str = "_PupilSize: 0.45, _PupilMergeStrength: 0.1, _VerticalLineLength: 0.5, _VerticalLineThickness: 0.5, _HorizontalLineLength: 0.5, _HorizontalLineThickness: 0.25, _DotCount: 3, _DotDistance: 0.4, _DotSize: 0.5, _VignetteThickness: 0.4, _VignetteFalloff: 0.1, _Contrast: 0.5, _MinValue: 1, _VignetteTransparency: 0";

/// An eye its shader draws alone has a dark pupil and its colour, and is not a white ball.
#[test]
fn an_eye_drawn_by_its_shader_has_its_colours() {
    for shader in ["!Neon/Eye Shaders/Revamped Astral", "!Neon/Eye Shaders/Astral"] {
        let c = load_with(shader, &[], ASTRAL, "_Color: {r: 1, g: 1, b: 1, a: 1}; _MainColor: {r: 0.5, g: 1.5, b: 10, a: 1}; _MainColor2: {r: 0.5, g: 1.5, b: 10, a: 1}");
        let m = &c.materials[0];
        let img = image::load_from_memory(&c.pictures[m.picture.expect("a painted eye")].data).unwrap().to_rgb8();
        let sum = |p: &image::Rgb<u8>| p.0.iter().map(|v| u32::from(*v)).sum::<u32>();
        let n = (img.width() * img.height()) as f32;
        let white = img.pixels().filter(|p| p.0.iter().all(|v| *v > 220)).count() as f32 / n;
        let blue = img.pixels().filter(|p| p.0[2] > 60 && p.0[2] > p.0[0].saturating_mul(2)).count() as f32 / n;
        assert!(white < 0.1 && blue > 0.1, "{shader}: white {white} blue {blue}");
        // (This made-up mesh has its UV from 0 to 1.)
        assert!(sum(img.get_pixel(img.width() / 2, img.height() / 2)) < 60, "{shader}: no pupil");
        assert_eq!((m.shading, m.emission), (Shading::Unlit, [0.; 3]));
    }
}

/// A shader nobody knows: what its own file declares, and not what the shader before it left in the material.
#[test]
fn an_unknown_shader_shows_what_it_declares() {
    let mine = |properties: &str| format!("Mine/Gem\" {{ Properties {{\n{properties}\n}} SubShader {{ }} }} // \"");
    let left = "_Color: {r: 1, g: 1, b: 1, a: 1}; _IrisColor: {r: 0.2, g: 0.4, b: 0.8, a: 1}; _RimColor: {r: 1, g: 0, b: 0, a: 1}";
    let c = load_with(&mine("[HDR] _RimColor (\"Rim\", Color) = (1,1,1,1)\n[Header(Eye)] _IrisColor (\"Iris (front)\", Color) = (1,1,1,1)"), &[("_MainTex", "5")], "_X: 0", left);
    assert_eq!((c.materials[0].picture, c.materials[0].color), (None, [0.2, 0.4, 0.8, 1.]));
    assert!(c.left_out.iter().any(|l| l.contains("mine/gem") && l.contains("colour")), "{:?}", c.left_out);
    let c = load_with(&mine("_NoiseTex (\"Noise\", 2D) = \"white\" {}\n_IrisTex (\"Iris\", 2D) = \"white\" {}"), &[("_NoiseTex", "7"), ("_IrisTex", "8"), ("_MainTex", "5")], "_X: 0", left);
    assert!(close(base(&c, 0.5), GOLD), "{:?}", base(&c, 0.5));
    // One that declares the usual picture has it as before.
    let c = load_with(&mine("_MainTex (\"Texture\", 2D) = \"white\" {}"), &[("_MainTex", "5")], "_X: 0", "");
    assert!(close(base(&c, 0.5), RED));
}

/// A locked shader ends in its material's name, which is the person's own.
#[test]
fn the_log_names_no_material() {
    use crate::scene::material::public_name;
    assert_eq!(public_name("hidden/locked/.poiyomi/poiyomi toon/my secret fox"), ".poiyomi/poiyomi toon");
    assert_eq!(public_name("!neon/eye shaders/astral"), "!neon/eye shaders/astral");
}

/// The avatar of `fixture` with an eye that lies beside the armature, at `y` metres, and the component that hangs it.
fn with_eye(y: f32, component: &str) -> Arc<Character> {
    let (_d, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let mut text = fs::read_to_string(&file).unwrap();
    text += &format!("--- !u!1 &150\nGameObject:\n  m_Name: Eyeball\n  m_IsActive: 1\n  m_TagString: Untagged\n--- !u!4 &250\nTransform:\n  m_GameObject: {{fileID: 150}}\n  m_Father: {{fileID: 200}}\n  m_LocalPosition: {{x: 0.03, y: {y}, z: 0.1}}\n  m_LocalScale: {{x: 0.5, y: 0.5, z: 0.5}}\n--- !u!137 &350\nSkinnedMeshRenderer:\n  m_GameObject: {{fileID: 150}}\n  m_Enabled: 1\n  m_Mesh: {{fileID: 10202, guid: 0000000000000000e000000000000000, type: 0}}\n  m_Materials:\n  - {{fileID: 10303, guid: 0000000000000000f000000000000000, type: 0}}\n{component}");
    fs::write(&file, text).unwrap();
    load(&s, &Limits::default()).unwrap()
}
/// Where the eye is now, and where once the head has moved and turned.
fn eye(c: &Character) -> (Vec3, Vec3, Vec3) {
    let m = c.meshes.iter().find(|m| m.name == "Eyeball").unwrap();
    let at = |s: &orbiters_character::skeleton::Skeleton| (s.world[m.skin_bones[0]] * m.bind_poses[0]).transform_point3(Vec3::ZERO);
    let head = c.bone(HumanBone::Head).unwrap();
    let mut moved = c.skeleton.clone();
    moved.local_pos[head] += Vec3::new(0.1, -0.4, 0.3);
    moved.local_rot[head] = Quat::from_rotation_x(0.6);
    moved.update_world();
    let there = moved.world[head] * c.skeleton.world[head].inverse();
    (at(&c.skeleton), at(&moved), there.transform_point3(at(&c.skeleton)))
}

#[test]
fn an_eye_follows_the_head_its_constraint_names() {
    let unity = |active: u8| format!("--- !u!1773428102 &450\nParentConstraint:\n  m_GameObject: {{fileID: 150}}\n  m_Enabled: 1\n  m_Weight: 1\n  m_TranslationOffsets:\n  - {{x: 0.03, y: 0.05, z: 0.1}}\n  m_RotationOffsets:\n  - {{x: 0, y: 0, z: 0}}\n  m_AffectTranslationX: 1\n  m_AffectTranslationY: 1\n  m_AffectTranslationZ: 1\n  m_Active: {active}\n  m_IsLocked: 1\n  m_Sources:\n  - sourceTransform: {{fileID: 203}}\n    weight: 1\n");
    let vrchat = "--- !u!114 &451\nMonoBehaviour:\n  m_GameObject: {fileID: 101}\n  m_Enabled: 1\n  IsActive: 1\n  GlobalWeight: 1\n  TargetTransform: {fileID: 250}\n  FreezeToWorld: 0\n  Locked: 1\n  Sources:\n    source0:\n      SourceTransform: {fileID: 203}\n      Weight: 1\n      ParentPositionOffset: {x: 0.03, y: 0.05, z: 0.1}\n      ParentRotationOffset: {x: 0, y: 0, z: 0}\n    source1:\n      SourceTransform: {fileID: 0}\n      Weight: 0\n  PositionAtRest: {x: 0, y: 0, z: 0}\n  AffectsPositionX: 1\n  AffectsPositionY: 1\n  AffectsPositionZ: 1\n  RotationAtRest: {x: 0, y: 0, z: 0}\n";
    for component in [unity(1), vrchat.to_string()] {
        // Saved where it belongs, and saved where somebody left it: VRChat puts it there either way.
        for y in [1.8, 0.4] {
            let (rest, moved, wanted) = eye(&with_eye(y, &component));
            assert!(rest.distance(Vec3::new(0.03, 1.8, 0.1)) < 1e-4, "at rest {rest}");
            assert!(moved.distance(wanted) < 1e-4, "{moved} for {wanted}");
        }
    }
    // One that is off leaves it where it is.
    let (rest, moved, _) = eye(&with_eye(0.4, &unity(0)));
    assert!(rest.distance(Vec3::new(0.03, 0.4, 0.1)) < 1e-4 && moved == rest);
}

/// An eye nothing readable holds, there where the avatar looks from, goes with the head; what lies elsewhere stays.
#[test]
fn an_eye_held_by_nothing_goes_with_the_head() {
    let (rest, moved, wanted) = eye(&with_eye(1., ""));
    assert!(rest.distance(Vec3::new(0.03, 1., 0.1)) < 1e-4 && moved.distance(wanted) < 1e-4, "{rest} {moved} for {wanted}");
    let (rest, moved, _) = eye(&with_eye(0.4, ""));
    assert_eq!(rest, moved);
}

/// A constraint on the figure's own bones changes nothing, and one that would close a ring is left.
#[test]
fn a_constraint_never_takes_the_figure_apart() {
    let on = |object: i64, source: i64| format!("--- !u!1773428102 &450\nParentConstraint:\n  m_GameObject: {{fileID: {object}}}\n  m_Enabled: 1\n  m_Weight: 1\n  m_AffectTranslationX: 1\n  m_AffectTranslationY: 1\n  m_AffectTranslationZ: 1\n  m_Active: 1\n  m_Sources:\n  - sourceTransform: {{fileID: {source}}}\n    weight: 1\n");
    let plain = with_eye(1.8, "");
    for (object, source) in [(102, 203), (101, 250), (150, 250)] {
        let c = with_eye(1.8, &on(object, source));
        let head = |c: &Character| c.skeleton.world_pos(c.bone(HumanBone::Head).unwrap());
        assert_eq!(head(&c), head(&plain));
        assert_eq!(c.skeleton.len(), plain.skeleton.len());
    }
}

/// Modular Avatar puts a proxy at its bone when it builds, wherever it was left.
#[test]
fn a_bone_proxy_at_its_root_is_put_there() {
    let c = with_eye(0.2, "--- !u!114 &452\nMonoBehaviour:\n  m_GameObject: {fileID: 150}\n  m_Enabled: 1\n  boneReference: 10\n  subPath: \n  attachmentMode: 1\n");
    let (rest, moved, wanted) = eye(&c);
    assert!(rest.distance(c.skeleton.world_pos(c.bone(HumanBone::Head).unwrap())) < 1e-4, "{rest}");
    assert!(moved.distance(wanted) < 1e-4);
}

#[test]
fn the_log_has_kinds_and_no_names() {
    let left = [
        "Shader !A/Known shader is not known, shown by its colour",
        "11 constraints are shown as they rest",
        "My secret body has weights on missing bones",
        "Private/My secret prefab.prefab: a mesh that is not in the project (0123)",
        "Private/My secret model.fbx: broken",
        "Picture 0123: missing picture",
        "Picture 0124: missing picture",
    ];
    let kinds = kinds(&left.map(String::from));
    assert_eq!(kinds[..2], left[..2]);
    assert!(kinds.iter().any(|k| k == "2 pictures that could not be read") && kinds.len() == 6, "{kinds:?}");
    assert!(!kinds.iter().any(|k| k.contains("secret") || k.contains("0123")), "{kinds:?}");
}

/// Each Poiyomi has its own names for a rim; its mask is in its picture, and its brightness past white is kept.
#[test]
fn a_rim_is_that_of_its_shader() {
    let magenta = "_RimLightColor: {r: 1, g: 0, b: 1, a: 1}";
    let has = "_EnableRimLighting=0, _EnableRim2Lighting=0, _RimWidth=0.8, _RimSharpness=0.25, _RimStrength=0";
    let maps = [("_MainTex", "5"), ("_RimMask", "7")];
    let rim = |says: &str, floats: &str| {
        let c = load_by(POIYOMI, &format!("{says}, {has}"), &maps, &format!("_EnableRimLighting: 1, _RimWidth: 0.5, _RimSharpness: 0.1, _RimStrength: 2, {floats}"), magenta);
        assert!(close(base(&c, 0.5), RED));
        let rim = c.materials[0].rims[0];
        let there = image::load_from_memory(&c.pictures[rim.picture.unwrap()].data).unwrap().to_rgba8();
        let at = |x: u32| there.get_pixel(there.width() * x / 8, 0).0;
        let ([r, g, _, much], [.., none]) = (at(1), at(7));
        assert!(rim.color[0] > 1.9 && r > 250 && g < 5 && much > 250 && none < 5, "{says} {rim:?} {:?}", at(1));
        rim
    };
    let new = rim("9.2.0:_RimPoiBlendMode=0, _RimBrightness=1", "_RimPoiBlendMode: 3, _RimBlendMode: 1, _RimBrightness: 3");
    assert!(new.blend == RimBlend::Mixed && new.glow == 2. && (new.begins - 0.475).abs() < 1e-3 && !new.outward, "{new:?}");
    assert_eq!(rim("8.1.0:_RimBlendMode=0, _RimBrightness=1", "_RimPoiBlendMode: 3, _RimBlendMode: 1, _RimBrightness: 3").blend, RimBlend::Replace);
    let old = rim("7.3.0:_RimLightColorBias=1, _RimBrighten=0", "_RimLightColorBias: 0.5, _RimBrighten: 1");
    assert!(old.blend == RimBlend::Replace && (old.color[3] - 0.5).abs() < 0.01, "{old:?}");
    let two = load_by(POIYOMI, &format!("9.2.0:_RimPoi2BlendMode=0, {has}"), &maps, "_EnableRimLighting: 0, _EnableRim2Lighting: 1, _RimPoi2BlendMode: 4", "_Rim2LightColor: {r: 0, g: 1, b: 0, a: 1}");
    assert!(two.materials[0].rims.len() == 1 && two.materials[0].rims[0].blend == RimBlend::Screen);
    let lil = load_with("lilToon", &maps, "_lilToonVersion: 44, _UseRim: 1, _RimBlendMode: 2, _RimFresnelPower: 3", "_RimColor: {r: 0, g: 0, b: 1, a: 1}");
    let lil = lil.materials[0].rims[0];
    assert!(lil.outward && lil.blend == RimBlend::Screen && lil.color[2] > 0.9 && lil.color[0] < 0.01, "{lil:?}");
}

/// A glint over an eye is white on black, added to it: its black must not hide the eye, whatever queue it was given.
#[test]
fn light_laid_over_an_eye_does_not_cover_it() {
    let glint = |floats: &str| {
        let (_d, s) = material_fixture(POIYOMI, &format!("    m_Floats:\n{floats}\n  m_CustomRenderQueue: 2100"));
        load(&s, &Limits::default()).unwrap().materials[0].alpha
    };
    assert_eq!(glint("    - _Mode: 4\n    - _SrcBlend: 1\n    - _DstBlend: 1"), Alpha::Add);
    assert_eq!(glint("    - _Mode: 2\n    - _SrcBlend: 5\n    - _DstBlend: 10"), Alpha::Blend);
    assert_eq!(glint("    - _Mode: 0\n    - _SrcBlend: 1\n    - _DstBlend: 0"), Alpha::Opaque);
}

/// A material whose picture has these two alphas, one on each half, and of whose shader's file `file` stands before its first program.
fn laid(shader: &str, file: &str, queue: i64, floats: &str, alphas: [u8; 2]) -> Material {
    let maps = "    m_TexEnvs:\n    - _MainTex:\n        m_Texture: {fileID: 2800000, guid: 44444444444444444444444444444444}\n        m_Scale: {x: 1, y: 1}\n        m_Offset: {x: 0, y: 0}\n";
    let floats: String = floats.split(", ").map(|f| format!("    - {f}\n")).collect();
    let (_d, s) = material_fixture(shader, &format!("{maps}    m_Floats:\n{floats}  m_CustomRenderQueue: {queue}"));
    image::RgbaImage::from_fn(8, 8, |x, _| image::Rgba([0, 72, 255, alphas[x as usize / 4]])).save(s.project.join("Assets/Masks.png")).unwrap();
    fs::write(s.project.join("Assets/Style.shader"), format!("Shader \"{shader}\"\n{{\nProperties {{\n    _MainTex (\"Picture\", 2D) = \"white\" {{}}\n}}\nSubShader {{\n{file}\nPass {{\nCGPROGRAM\nENDCG\n}}\nPass {{\nBlend One One\nCGPROGRAM\nENDCG\n}}\n}}\n}}\n")).unwrap();
    load(&s, &Limits::default()).unwrap().materials[0].clone()
}
const LIL: &str = "_lilToonVersion: 44, _Cutoff: 0.001, _ZWrite: 1, _SrcBlend";

/// What lies over an eye with its alpha is seen through, whatever queue it is drawn in: lilToon keeps its see-through mode among the
/// cut-out ones, and taken for one of those its faint shine was a plain white eye.
#[test]
fn a_soft_layer_over_an_eye_does_not_cover_it() {
    let alpha = |shader: &str, file: &str, queue: i64, floats: &str| laid(shader, file, queue, floats, [40, 190]).alpha;
    assert_eq!(alpha("Hidden/lilToonTransparent", "", 2460, &format!("{LIL}: 1, _DstBlend: 10")), Alpha::Soft);
    assert_eq!(alpha("Hidden/lilToonTransparent", "", 2460, &format!("{LIL}: 1, _DstBlend: 1")), Alpha::Add);
    assert_eq!(alpha(POIYOMI, "", 2460, "_Mode: 9, _SrcBlend: 5, _DstBlend: 10, _ZWrite: 1"), Alpha::Soft);
    assert_eq!(alpha("Standard", "", 2900, "_Mode: 2, _SrcBlend: 5, _DstBlend: 10, _ZWrite: 0\n  m_ShaderKeywords: _ALPHABLEND_ON"), Alpha::Blend);
    // One this does not know, by what its file says before its first program.
    let own = |file: &str| alpha("Unlit/Eye Shine", file, -1, "_SrcBlend: 5");
    assert_eq!(own("Tags { \"RenderType\"=\"Transparent\" \"Queue\" = \"Transparent+1\" }\nCull Off ZWrite Off Blend [_SrcBlend] OneMinusSrcAlpha"), Alpha::Blend);
    assert_eq!(own("Tags { \"Queue\" = \"Transparent\" }\nBlend One One"), Alpha::Add);
    assert_eq!(own("Tags { \"Queue\" = \"Geometry\" }"), Alpha::Opaque);
    // (Its shader leaves nothing out, whatever cut-off another left in the material.)
    let lens = laid("Somebody/Lens", "Blend SrcAlpha OneMinusSrcAlpha", -1, "_Mode: 0", [40, 190]);
    assert_eq!((lens.alpha, lens.cutoff), (Alpha::Soft, 0.));
}

/// The numbers of a see-through material stay in one that is opaque or cut out now, and its picture may have any alpha; and hair whose
/// picture is all or nothing is cut out with its ends crisp, though its shader mixes them.
#[test]
fn what_is_solid_stays_solid() {
    let left = format!("{LIL}: 1, _DstBlend: 10");
    let mixed = "_SrcBlend: 5, _DstBlend: 10, _ZWrite: 1";
    let faint = [40, 190];
    let cases = [
        ("lilToon", "", 2000, left.clone(), faint, Alpha::Opaque),
        ("Hidden/lilToonCutout", "", 2450, left.clone(), faint, Alpha::Cutout),
        ("Standard", "", 2450, mixed.into(), faint, Alpha::Cutout),
        ("VRM/MToon", "", 2450, format!("_ShadeToony: 1, _ShadeColor: 1, {mixed}"), faint, Alpha::Cutout),
        ("UnityChanToonShader/Toon_DoubleShadeWithFeather", "Blend [_SrcBlend] [_DstBlend]", 2000, format!("_1st_ShadeColor: 1, {mixed}"), faint, Alpha::Opaque),
        ("Hidden/lilToonTransparent", "", 2460, left, [255, 0], Alpha::Cutout),
        (POIYOMI, "", 2460, format!("_Mode: 9, {mixed}"), [255, 0], Alpha::Cutout),
        ("Somebody/Fur", "Blend SrcAlpha OneMinusSrcAlpha", -1, "_Mode: 0".into(), [255, 255], Alpha::Opaque),
    ];
    let wrong: Vec<_> = cases.iter().map(|(shader, file, queue, floats, alphas, right)| (shader, laid(shader, file, *queue, floats, *alphas).alpha, right)).filter(|(_, is, right)| is != *right).collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// The avatar of `fixture` with an ear (120, 220) on its head and a tuft of fur (121, 221) beside the armature, which `how` hangs. In
/// `how`, TUFT at its start is what more the tuft's renderer says.
fn with_tuft(at: Vec3, parent: i64, how: &str) -> Arc<Character> {
    let (_d, s) = fixture();
    let file = s.project.join("Assets/Model.prefab");
    let mut text = fs::read_to_string(&file).unwrap();
    let mut part = |k: i64, name: &str, father: i64, at: Vec3, size: f32, more: &str| {
        text += &format!("--- !u!1 &{k}\nGameObject:\n  m_Name: {name}\n  m_IsActive: 1\n  m_TagString: Untagged\n--- !u!4 &{}\nTransform:\n  m_GameObject: {{fileID: {k}}}\n  m_Father: {{fileID: {father}}}\n  m_LocalPosition: {{x: {}, y: {}, z: {}}}\n  m_LocalScale: {{x: {size}, y: {size}, z: {size}}}\n--- !u!137 &{}\nSkinnedMeshRenderer:\n  m_GameObject: {{fileID: {k}}}\n  m_Enabled: 1\n{more}  m_Mesh: {{fileID: 10202, guid: 0000000000000000e000000000000000, type: 0}}\n  m_Materials:\n  - {{fileID: 10303, guid: 0000000000000000f000000000000000, type: 0}}\n", k + 100, at.x, at.y, at.z, k + 200);
    };
    part(120, "Ear", 203, Vec3::new(0.1, 0.1, 0.), 0.1, "");
    let (renderer, how) = how.strip_prefix("TUFT").map_or(("", how), |more| more.split_at(more.find("---").unwrap_or(more.len())));
    part(121, "TuftEar", parent, at, 0.1, renderer);
    fs::write(&file, text + how).unwrap();
    // A triangle skinned to one bone.
    let channels: String = (0..14).map(|k| (if k == 13 { 8 } else { 0 }, [3, 1, 0][if k == 0 { 0 } else { 1 + usize::from(k < 12) }])).map(|(at, n)| format!("    - {{stream: 0, offset: {at}, format: 0, dimension: {n}}}\n")).collect();
    let skinned = format!("%YAML 1.1\n--- !u!43 &4300000\nMesh:\n  m_Name: Tri\n  m_SubMeshes:\n  - serializedVersion: 2\n    firstByte: 0\n    indexCount: 3\n    topology: 0\n    baseVertex: 0\n  m_IndexFormat: 0\n  m_IndexBuffer: 000001000200\n  m_BindPose:\n  - e00: 1\n    e11: 1\n    e22: 1\n    e33: 1\n  m_VertexData:\n    m_VertexCount: 3\n    m_Channels:\n{channels}    m_DataSize: 36\n    _typelessdata: 000000000000000000000000000080400000000000000000000000000000803f00000000\n");
    fs::write(s.project.join("Assets/Tri.asset"), skinned).unwrap();
    fs::write(s.project.join("Assets/Tri.asset.meta"), format!("guid: {}\n", "6".repeat(32))).unwrap();
    load(&s, &Limits::default()).unwrap()
}

/// Where the tuft's middle is at rest, and how far it is from where the ear would take it once that has bent.
fn bent(c: &Character) -> (Vec3, f32) {
    let m = c.meshes.iter().find(|m| m.name == "TuftEar").unwrap();
    let at = |s: &orbiters_character::skeleton::Skeleton| (s.world[m.skin_bones[0]] * m.bind_poses[0]).transform_point3(Vec3::ZERO);
    let ear = c.skeleton.find("Ear").unwrap();
    let mut moved = c.skeleton.clone();
    moved.local_pos[ear] += Vec3::new(0.1, -0.2, 0.);
    moved.local_rot[ear] = Quat::from_rotation_z(0.8);
    moved.update_world();
    let there = moved.world[ear] * c.skeleton.world[ear].inverse();
    (at(&c.skeleton), at(&moved).distance(there.transform_point3(at(&c.skeleton))))
}

/// Whatever holds a tuft in an ear in the avatar's build holds it here too: a link of any version of VRCFury, on or off, or a renderer's
/// root bone.
#[test]
fn a_tuft_goes_with_its_ear_however_it_is_held() {
    let away = Vec3::new(0.3, 2.4, 0.);
    let entry = |data: &str| format!("    RefIds:\n    - rid: 42\n      type: {{class: ArmatureLink, ns: VF.Model.Feature, asm: VRCFury}}\n      data:\n        propBone: {{fileID: 121}}\n        {}\n", data.replace(", ", "\n        "));
    let word = format!("--- !u!1 &122\nGameObject:\n  m_Name: TuftHead\n  m_IsActive: 1\n  m_TagString: Untagged\n--- !u!4 &222\nTransform:\n  m_GameObject: {{fileID: 122}}\n  m_Father: {{fileID: 200}}\n--- !u!114 &520\nMonoBehaviour:\n  m_GameObject: {{fileID: 122}}\n  references:\n{}", entry("version: 7, recursive: 1, linkTo:, - useBone: 1,   bone: 10").replace("121", "122"));
    let link = |object: i64, enabled: u8, data: &str| format!("--- !u!114 &520\nMonoBehaviour:\n  m_GameObject: {{fileID: {object}}}\n  m_Enabled: {enabled}\n  references:\n    version: 2\n{}", entry(data));
    let old = "version: 5, boneOnAvatar: 10, bonePathOnAvatar: Hips/Spine/Head/Ear, fallbackBones: , keepBoneOffsets2: 1, linkMode: 3";
    let now = "version: 7, recursive: 0, linkTo:, - useBone: 0,   useObj: 1,   obj: {fileID: 120},   offset: ";
    let before = format!("--- !u!114 &520\nMonoBehaviour:\n  m_GameObject: {{fileID: 121}}\n  references:\n    version: 1\n    00000002:\n      type: {{class: ArmatureLink, ns: VF.Model.Feature, asm: VRCFury}}\n      data:\n        propBone: {{fileID: 121}}\n        {}\n", now.replace(", ", "\n        "));
    let cases = [
        ("an old link", away, 200, link(121, 1, old)),
        ("a link as it is now", away, 200, link(121, 1, now)),
        ("a link as Unity 2019 kept it", away, 200, before),
        ("a link on what is off", away, 200, link(111, 1, now)),
        ("a link that is off", away, 200, link(121, 0, now)),
        ("clothing with a word more in its bones' names", away, 222, word),
        ("a root bone", away, 200, "TUFT  m_RootBone: {fileID: 220}\n".into()),
    ];
    let wrong: Vec<_> = cases.iter().map(|(name, at, parent, how)| (name, bent(&with_tuft(*at, *parent, how)).1)).filter(|w| w.1 > 1e-4).collect();
    assert!(wrong.is_empty(), "left in the air: {wrong:?}");
}

/// What a link puts on its bone is there, turned and as large as it, and one to a part of the body that is not there takes the nearest.
#[test]
fn a_link_is_built_as_vrcfury_builds_it() {
    let link = |data: &str| format!("--- !u!114 &520\nMonoBehaviour:\n  m_GameObject: {{fileID: 121}}\n  m_Enabled: 1\n  references:\n    version: 2\n    RefIds:\n    - rid: 42\n      type: {{class: ArmatureLink, ns: VF.Model.Feature, asm: VRCFury}}\n      data:\n        propBone: {{fileID: 121}}\n        {}\n", data.replace(", ", "\n        "));
    // An older one that keeps no offsets: it is put where the ear is, as the ear is turned and as large.
    let c = with_tuft(Vec3::new(0.3, 2.4, 0.), 200, &link("version: 5, boneOnAvatar: 54, bonePathOnAvatar: Hips/Spine/Head/Ear, keepBoneOffsets2: 2, linkMode: 3, skinRewriteScalingFactor: 2"));
    let (rest, off) = bent(&c);
    assert!(rest.distance(Vec3::new(0.1, 1.85, 0.)) < 1e-4 && off < 1e-4, "{rest} {off}");
    let wide = |c: &Character| {
        let m = c.meshes.iter().find(|m| m.name == "TuftEar").unwrap();
        (c.skeleton.world[m.skin_bones[0]] * m.bind_poses[0]).x_axis.length()
    };
    assert!((wide(&c) - 0.2).abs() < 1e-4, "{}", wide(&c));
    // Modular Avatar's Scale Adjuster makes what is skinned to the ear three times as large, and leaves the ear's own size.
    let skinned = "TUFT  m_Bones:\n  - {fileID: 220}\n  m_Mesh: {fileID: 4300000, guid: 66666666666666666666666666666666, type: 2}\n--- !u!114 &520\nMonoBehaviour:\n  m_GameObject: {fileID: 120}\n  m_Scale: {x: 3, y: 3, z: 3}\n  legacyScaleProxy: {fileID: 0}\n";
    let c = with_tuft(Vec3::ZERO, 200, skinned);
    assert!((wide(&c) - 0.3).abs() < 1e-4 && (c.skeleton.world[c.skeleton.find("Ear").unwrap()].x_axis.length() - 0.1).abs() < 1e-4, "{}", wide(&c));
    // A part of the body it has not got: the nearest it has.
    let c = with_tuft(Vec3::new(0.3, 2.4, 0.), 200, &link("version: 7, recursive: 0, linkTo:, - useBone: 1,   bone: 54"));
    let tuft = c.meshes.iter().find(|m| m.name == "TuftEar").unwrap().skin_bones[0];
    assert!(c.skeleton.under(tuft, c.bone(HumanBone::Spine).unwrap()));
}

/// What nothing holds stays where it is, however near it lies: a thing beside the body is meant to.
#[test]
fn what_is_free_stays_where_it_is() {
    let c = with_tuft(Vec3::new(0.11, 1.86, 0.), 200, "");
    let tuft = c.meshes.iter().find(|m| m.name == "TuftEar").unwrap().skin_bones[0];
    let mut moved = c.skeleton.clone();
    for b in [c.bone(HumanBone::Head).unwrap(), c.skeleton.find("Ear").unwrap()] {
        moved.local_pos[b] += Vec3::new(0.1, -0.2, 0.);
    }
    moved.update_world();
    assert_eq!(moved.world[tuft], c.skeleton.world[tuft]);
}

/// Links that name each other, close a ring or name one thing twice: the avatar is there, with the first of them.
#[test]
fn no_link_keeps_an_avatar_away() {
    // (Each hangs one object on another, and puts it there if it is told to.)
    let links = |all: &[(i64, i64, u8)]| -> String {
        all.iter().enumerate().map(|(i, (from, to, put))| format!("--- !u!114 &{}\nMonoBehaviour:\n  m_GameObject: {{fileID: {from}}}\n  m_Enabled: 1\n  references:\n    version: 2\n    RefIds:\n    - rid: 42\n      type: {{class: ArmatureLink, ns: VF.Model.Feature, asm: VRCFury}}\n      data:\n        propBone: {{fileID: {from}}}\n        version: 7\n        recursive: 0\n        alignPosition: {put}\n        linkTo:\n        - useBone: 0\n          useObj: 1\n          obj: {{fileID: {to}}}\n          offset: \n", 520 + i)).collect()
    };
    let more = |k: i64| format!("--- !u!1 &{k}\nGameObject:\n  m_Name: More{k}\n  m_IsActive: 1\n  m_TagString: Untagged\n--- !u!4 &{}\nTransform:\n  m_GameObject: {{fileID: {k}}}\n  m_Father: {{fileID: 200}}\n", k + 100);
    let away = Vec3::new(0.3, 2.4, 0.);
    for all in [vec![(121, 122, 1), (122, 121, 1)], vec![(121, 122, 1), (122, 123, 1), (123, 121, 1)]] {
        let c = with_tuft(away, 200, &(more(122) + &more(123) + &links(&all)));
        assert!(c.meshes.iter().any(|m| m.name == "TuftEar"), "{all:?}");
    }
    // Of two for the tuft the first says both what it hangs from and where it is.
    let c = with_tuft(away, 200, &(more(122) + &links(&[(121, 120, 1), (121, 122, 0)])));
    let (rest, off) = bent(&c);
    let ear = c.skeleton.world_pos(c.skeleton.find("Ear").unwrap());
    assert!(off < 1e-4 && rest.distance(ear) < 1e-4, "{rest} {off}");
}

/// A picture of its own for a test, 16 by 16, as the file `guid` of the project.
fn draw(s: &Source, guid: &str, at: impl Fn(u32, u32) -> [u8; 4]) {
    let file = s.project.join(format!("Assets/P{guid}.png"));
    image::RgbaImage::from_fn(16, 16, |x, y| image::Rgba(at(x, y))).save(&file).unwrap();
    fs::write(file.with_extension("png.meta"), format!("guid: {}\n", guid.repeat(32))).unwrap();
}

/// A lens before an eye: white, with no picture, thinner by a number alone, a dark ball with a bright window laid over it. It is seen
/// through, whether what is animated on it has its shader's name for it or, locked, one of the material's own.
#[test]
fn a_lens_before_an_eye_is_seen_through() {
    let white = "_Color: {r: 1, g: 1, b: 1, a: 1}";
    let lens = |k: &str, more: &str, tags: &str| {
        let has = format!("9.0.62: _AlphaMod{k} = 0, _MatcapEnable{k} = 0, _MatcapReplace = 1, _MatcapApplyToAlphaEnabled = 0, _MatcapApplyToAlphaBlendType = 0, _MatcapApplyToAlphaBlending = 1");
        let floats = format!("_Mode: 2, _Cutoff: 0, _SrcBlend: 5, _DstBlend: 10, _ZWrite: 0, _AlphaMod{k}: -0.503, _MatcapEnable{k}: 1, _MatcapReplace: 1{more}");
        let (_d, s) = project_by(POIYOMI, &has, &[("_Matcap", "b")], &floats, &format!("{white}{tags}"));
        draw(&s, "b", |x, y| if (4..7).contains(&x) && (4..7).contains(&y) { [255; 4] } else { [10, 10, 10, 255] });
        load(&s, &Limits::default()).unwrap().materials[0].clone()
    };
    let m = lens("", "", "");
    assert!(m.alpha == Alpha::Blend && (m.color[3] - 0.497).abs() < 0.01, "{:?} {:?}", m.alpha, m.color);
    let m = lens("_Surface", "", "\n  stringTagMap:\n    _AlphaModAnimated: 2\n    _MatcapEnableAnimated: 2");
    assert!((m.color[3] - 0.497).abs() < 0.01 && m.color[0] < 0.1, "{:?}", m.color);
    // As much of it as its matcap is bright: next to nothing but for the window.
    let m = lens("", ", _MatcapApplyToAlphaEnabled: 1, _MatcapApplyToAlphaBlendType: 1", "");
    assert!(m.color[3] < 0.02, "{:?}", m.color);
}

/// The window in a matcap is brighter than white in one place. Which is not known here, and all of the eye is not lit by it.
#[test]
fn a_glint_does_not_light_the_whole_eye() {
    let (_d, s) = project_by(POIYOMI, "", &[("_MainTex", "5"), ("_Matcap", "b")], "_MatcapEnable: 1, _MatcapReplace: 0, _MatcapAddToLight: 1, _MatcapIntensity: 12", "");
    draw(&s, "b", |x, y| if (4..7).contains(&x) && (4..7).contains(&y) { [255; 4] } else { [0, 0, 0, 255] });
    let c = load(&s, &Limits::default()).unwrap();
    assert!(glow(&c, 0.5) < 0.05 && close(base(&c, 0.5), RED), "{} {:?}", glow(&c, 0.5), base(&c, 0.5));
}

/// An eye whose shader lays a small iris in the middle and draws the white itself: the white is there, and the iris no larger.
#[test]
fn a_small_iris_is_not_all_of_the_eye() {
    let colors = "_Scelera: {r: 0.8, g: 0.8, b: 0.8, a: 0}; _Blood: {r: 0.8, g: 0.8, b: 0.8, a: 0}; _IrisRing: {r: 0, g: 0, b: 0, a: 0}";
    let left = "_IrisSize: 0.4, _IrisBlend: 0.02, _Metallic: 1, _Glossiness: 1";
    let (_d, s) = project_by("Vilar/EyeV2", "", &[("_MainTex", "b"), ("_Albedo", "b")], left, colors);
    // A wide pupil in a golden iris.
    draw(&s, "b", |x, y| if (4..12).contains(&x) && (4..12).contains(&y) { [0, 0, 0, 255] } else { GOLD });
    let c = load(&s, &Limits::default()).unwrap();
    let at = [0.5, 0.36, 0.1].map(|x| base(&c, x));
    assert!(close(at[0], [0; 4]) && close(at[1], GOLD) && close(at[2], [204, 204, 204, 255]), "{at:?}");
    assert_eq!(c.materials[0].metallic, 0.);
}

/// What an eye's unknown shader is shown by comes out black, and its file names something that does not. Anything else that is black is so
/// because somebody wants it: cloth, lashes, a glow that nobody switched on, a dark colour that was chosen.
#[test]
fn an_unknown_eye_is_not_black_when_it_has_more() {
    let shown = |name: &str, properties: &str, floats: &str| {
        let shader = format!("Mine/{name}\" {{ Properties {{\n_MainTex (\"Texture\", 2D) = \"white\" {{}}\n{properties}\n}} SubShader {{ }} }} // \"");
        let (_d, s) = project_by(&shader, "", &[("_MainTex", "b"), ("_Lens", "8"), ("_Emission", "8")], floats, "");
        draw(&s, "b", |_, _| [0, 0, 0, 255]);
        load(&s, &Limits::default()).unwrap()
    };
    let lens = "_Lens (\"Front\", 2D) = \"white\" {}";
    assert!(close(base(&shown("Eye Two", lens, "_X: 0"), 0.5), GOLD));
    let power = "_Emission (\"Light\", 2D) = \"black\" {}\n_EmissionPower (\"Power\", Range(0, 1)) = 0";
    let c = shown("Eye Three", power, "_EmissionPower: 0.5");
    assert!((glow(&c, 0.5) - 0.5).abs() < 0.01, "{}", glow(&c, 0.5));
    let switched = "[HDR]_EmissionColor (\"Colour\", Color) = (1,1,1,1)\n[Toggle(_EMISSION)] _Glows (\"Emission\", Float) = 0\n[Toggle(_EMISSION)] _EmissionOn (\"Lit\", Float) = 0";
    for (name, properties, floats) in [("Cloth", lens, "_X: 0"), ("Eyelashes", lens, "_X: 0"), ("Eye Brow", lens, "_X: 0"), ("Greyed", lens, "_X: 0"), ("Leather", switched, "_X: 0"), ("Eye", switched, "_X: 0"), ("Eye", power, "_X: 0"), ("Cloth", power, "_EmissionPower: 0.5")] {
        let c = shown(name, properties, floats);
        assert!(close(base(&c, 0.5), [0; 4]) && c.materials[0].emission == [0.; 3], "{name} {:?} {:?}", base(&c, 0.5), c.materials[0].emission);
    }
}

/// Locked for Poiyomi once, and drawn by another shader now: what was renamed for the locked one is nobody's any more.
#[test]
fn what_a_locked_shader_renamed_counts_for_it_alone() {
    let red = |shader: &str| {
        let tags = "_Color: {r: 1, g: 1, b: 1, a: 1}\n  stringTagMap:\n    _MetallicAnimated: 2";
        let (_d, s) = project_by(shader, "", &[], "_Metallic: 0.1, _Metallic_Surface: 1", tags);
        load(&s, &Limits::default()).unwrap().materials[0].metallic
    };
    assert!((red("Standard") - 0.1).abs() < 0.05, "{}", red("Standard"));
}

/// Numbers that are none, and hardly any: an avatar is drawn all the same, each of its corners somewhere and looking some way.
#[test]
fn numbers_that_are_none_do_no_harm() {
    for side in [(0, 0), (0, 4), (4, 0)] {
        assert_eq!([0u8; 4].get(soft::texel(Vec2::new(f32::NAN, 0.5), [1.; 2], [f32::INFINITY, 0.], side) + 64), None);
    }
    use orbiters_character::made_up::{character, Build};
    let mut c = character(Build::HUMAN);
    let m = &mut c.meshes[0];
    m.normals[0] = Vec3::NAN;
    m.normals[1] = Vec3::splat(1e-30);
    let odd = |weight: f32, by: Vec3| orbiters_character::format::Shape { name: "Odd".into(), weight, offsets: vec![(0, by, by), (1, by, by)] };
    m.shapes.extend([odd(f32::NAN, Vec3::X), odd(1e-30, Vec3::X), odd(1., Vec3::NAN), odd(1., Vec3::X), odd(f32::INFINITY, Vec3::X)]);
    let mut worn = [c.meshes[0].clone()];
    mesh::shape_normals(&mut worn, &[0], &Limits::default()).unwrap();
    assert!(worn[0].shapes.iter().flat_map(|s| &s.offsets).all(|o| o.2.is_finite() && o.2.length() < 3e3));
}
