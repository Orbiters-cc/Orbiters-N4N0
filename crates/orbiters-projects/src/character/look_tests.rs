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
    let maps: String = textures
        .iter()
        .map(|(k, g)| format!("    - {k}:\n        m_Texture: {{fileID: 2800000, guid: {}}}\n        m_Scale: {{x: 1, y: 1}}\n        m_Offset: {{x: 0, y: 0}}\n", g.repeat(32)))
        .collect();
    let lines = |t: &str, sep: char| t.split(sep).filter(|v| !v.trim().is_empty()).map(|v| format!("    - {}\n", v.trim())).collect::<String>();
    let (_d, s) = material_fixture(shader, &format!("    m_TexEnvs:\n{maps}    m_Floats:\n{}    m_Colors:\n{}", lines(floats, ','), lines(colors, ';')));
    let dir = s.project.join("Assets");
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
    Character::clone(&load(&s, &Limits::default()).unwrap())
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

/// A matcap that is off is nothing, one that is on is its colour where its mask lets it, never a picture on the UV.
#[test]
fn a_matcap_is_laid_where_its_mask_is() {
    let maps = [("_MainTex", "5"), ("_Matcap", "6"), ("_MatcapMask", "7")];
    let c = load_with(POIYOMI, &maps, "_MatcapEnable: 0, _MatcapReplace: 1", "");
    assert!(close(base(&c, 0.2), RED) && close(base(&c, 0.8), RED));
    let c = load_with(POIYOMI, &maps, "_MatcapEnable: 1, _MatcapReplace: 1, _MatcapIntensity: 1", "");
    assert!(close(base(&c, 0.8), RED), "{:?}", base(&c, 0.8));
    // Half gold, half black: the colour between, alike all over.
    let (a, b) = (base(&c, 0.1), base(&c, 0.3));
    assert!(a[1] > 100 && a[0].abs_diff(b[0]) < 6, "{a:?} {b:?}");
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
