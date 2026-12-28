//! A made-up Unity project: one avatar with everything the reader opens, and around it as many other files as a real one has. Those
//! are empty but for their `.meta`, at a real one's length: holes on a Mac, room on the disk where a file system has none.
use crate::fbx::{self, N, P, named, p70};
use orbiters_projects::scene::model::file_id;
use std::{fmt::Write as _, fs, path::Path};
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self) -> f64 {
        (self.next() % 100_000) as f64 / 100_000.
    }
}
pub fn guid(r: &mut Rng) -> String {
    format!("{:016x}{:016x}", r.next(), r.next())
}
struct Bone {
    name: String,
    parent: usize,
    at: [f64; 3],
}
fn bones() -> Vec<Bone> {
    let mut b: Vec<Bone> = vec![Bone { name: "Armature".into(), parent: usize::MAX, at: [0.; 3] }];
    let mut add = |n: &str, p: usize, at: [f64; 3]| {
        b.push(Bone { name: n.into(), parent: p, at });
        b.len() - 1
    };
    let hips = add("Hips", 0, [0., 100., 0.]);
    let spine = add("Spine", hips, [0., 115., 0.]);
    let chest = add("Chest", spine, [0., 130., 0.]);
    let neck = add("Neck", chest, [0., 148., 0.]);
    let head = add("Head", neck, [0., 155., 0.]);
    add("LeftEye", head, [3., 162., 8.]);
    add("RightEye", head, [-3., 162., 8.]);
    for (s, x) in [("Left", 1.), ("Right", -1.)] {
        let ul = add(&format!("{s}UpperLeg"), hips, [9. * x, 95., 0.]);
        let ll = add(&format!("{s}LowerLeg"), ul, [9. * x, 50., 0.]);
        let f = add(&format!("{s}Foot"), ll, [9. * x, 8., 0.]);
        add(&format!("{s}Toes"), f, [9. * x, 1., 10.]);
        let sh = add(&format!("{s}Shoulder"), chest, [4. * x, 144., 0.]);
        let ua = add(&format!("{s}UpperArm"), sh, [15. * x, 143., 0.]);
        let la = add(&format!("{s}LowerArm"), ua, [40. * x, 143., 0.]);
        let h = add(&format!("{s}Hand"), la, [64. * x, 143., 0.]);
        for (k, f) in ["Thumb", "Index", "Middle", "Ring", "Little"].iter().enumerate() {
            let mut p = h;
            for (j, part) in ["Proximal", "Intermediate", "Distal"].iter().enumerate() {
                p = add(&format!("{s}{f}{part}"), p, [(68. + 3. * j as f64) * x, 143., 4. - 2. * k as f64]);
            }
        }
    }
    for c in 0..20 {
        let mut p = if c < 12 { head } else { hips };
        let a = c as f64 * 0.7;
        for j in 0..5 {
            p = add(&format!("Strand{c}_{j}"), p, [12. * a.sin(), if c < 12 { 165. } else { 98. } - 6. * j as f64, 12. * a.cos()]);
        }
    }
    b
}
/// name, columns, rows, centre height, height, radius, shapes, first and last bone
const MESHES: [(&str, usize, usize, f64, f64, f64, usize, usize, usize); 9] = [
    ("Body", 130, 150, 80., 150., 16., 60, 1, 60),
    ("Head", 90, 90, 163., 24., 10., 150, 4, 7),
    ("Hair", 120, 80, 165., 30., 13., 6, 60, 119),
    ("Jacket", 110, 70, 125., 50., 18., 12, 2, 40),
    ("Trousers", 100, 60, 60., 90., 17., 8, 1, 20),
    ("Boots", 80, 40, 12., 24., 14., 0, 8, 12),
    ("Gloves", 80, 40, 143., 12., 8., 0, 20, 55),
    ("Tail", 60, 60, 90., 40., 7., 2, 100, 158),
    ("Jewels", 70, 30, 150., 8., 12., 0, 4, 5),
];
const FACE: [&str; 15] = ["sil", "PP", "FF", "TH", "DD", "kk", "CH", "SS", "nn", "RR", "aa", "E", "ih", "oh", "ou"];
const ARKIT: [&str; 24] = [
    "eyeBlinkLeft",
    "eyeBlinkRight",
    "eyeWideLeft",
    "eyeWideRight",
    "eyeSquintLeft",
    "eyeSquintRight",
    "jawOpen",
    "mouthSmileLeft",
    "mouthSmileRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthPucker",
    "mouthFunnel",
    "browInnerUp",
    "browDownLeft",
    "browDownRight",
    "browOuterUpLeft",
    "browOuterUpRight",
    "cheekPuff",
    "noseSneerLeft",
    "noseSneerRight",
    "tongueOut",
    "jawLeft",
    "jawRight",
];
fn shape_name(m: &str, i: usize) -> String {
    if m == "Head" && i < 15 {
        format!("vrc.v_{}", FACE[i])
    } else if m == "Head" && i < 39 {
        ARKIT[i - 15].into()
    } else {
        format!("{m} fit {i}")
    }
}
fn model(id: i64, name: &str, kind: &str, t: [f64; 3]) -> N {
    N(
        "Model",
        vec![P::L(id), named(name, "Model"), P::S(kind.into())],
        vec![N("Version", vec![P::I(232)], vec![]), p70(vec![("Lcl Translation", "Lcl Translation", t.map(P::D).into_iter().collect())])],
    )
}
fn matrix(t: [f64; 3]) -> P {
    P::Ds(vec![1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., t[0], t[1], t[2], 1.])
}
fn body_fbx(b: &[Bone], r: &mut Rng) -> (Vec<u8>, usize) {
    let (mut o, mut c, mut next, mut tris) = (vec![], vec![], 1_000_000i64, 0);
    let mut id = || {
        next += 1;
        next
    };
    let link = |c: &mut Vec<N>, a: i64, b: i64| c.push(N("C", vec![P::S("OO".into()), P::L(a), P::L(b)], vec![]));
    let bone_ids: Vec<i64> = b.iter().map(|_| id()).collect();
    for (i, x) in b.iter().enumerate() {
        let p = if i == 0 { [0.; 3] } else { b[x.parent].at };
        o.push(model(bone_ids[i], &x.name, if i == 0 { "Null" } else { "LimbNode" }, std::array::from_fn(|k| x.at[k] - p[k])));
        link(&mut c, bone_ids[i], if i == 0 { 0 } else { bone_ids[x.parent] });
    }
    for (name, w, h, y, tall, rad, shapes, b0, b1) in MESHES {
        let (g, m, mat) = (id(), id(), id());
        let mut pos = vec![];
        let mut nrm = vec![];
        for v in 0..=h {
            for u in 0..w {
                let a = u as f64 / w as f64 * std::f64::consts::TAU;
                let q = rad * (1. + 0.15 * (v as f64 * 0.3).sin() + 0.03 * r.f());
                pos.push([q * a.sin(), y + tall * (v as f64 / h as f64 - 0.5), q * a.cos()]);
                nrm.push([a.sin(), 0., a.cos()]);
            }
        }
        let (mut idx, mut cn, mut uvi, mut uv) = (vec![], vec![], vec![], vec![]);
        for v in 0..=h {
            for u in 0..=w {
                uv.extend([u as f64 / w as f64, v as f64 / h as f64])
            }
        }
        for v in 0..h {
            for u in 0..w {
                let q = [(u, v), ((u + 1) % w, v), ((u + 1) % w, v + 1), (u, v + 1)].map(|(a, b)| b * w + a);
                idx.extend([q[0] as i32, q[1] as i32, q[2] as i32, !(q[3] as i32)]);
                for i in q {
                    cn.extend(nrm[i])
                }
                let k = |a: usize, b: usize| (b * (w + 1) + a) as i32;
                uvi.extend([k(u, v), k(u + 1, v), k(u + 1, v + 1), k(u, v + 1)]);
            }
        }
        tris += 2 * w * h;
        let s = |v: &str| vec![P::S(v.into())];
        o.push(N(
            "Geometry",
            vec![P::L(g), named(name, "Geometry"), P::S("Mesh".into())],
            vec![
                N("Vertices", vec![P::Ds(pos.iter().flatten().copied().collect())], vec![]),
                N("PolygonVertexIndex", vec![P::Is(idx)], vec![]),
                N(
                    "LayerElementNormal",
                    vec![P::I(0)],
                    vec![
                        N("MappingInformationType", s("ByPolygonVertex"), vec![]),
                        N("ReferenceInformationType", s("Direct"), vec![]),
                        N("Normals", vec![P::Ds(cn)], vec![]),
                    ],
                ),
                N(
                    "LayerElementUV",
                    vec![P::I(0)],
                    vec![
                        N("Name", s("UVMap"), vec![]),
                        N("MappingInformationType", s("ByPolygonVertex"), vec![]),
                        N("ReferenceInformationType", s("IndexToDirect"), vec![]),
                        N("UV", vec![P::Ds(uv)], vec![]),
                        N("UVIndex", vec![P::Is(uvi)], vec![]),
                    ],
                ),
                N(
                    "LayerElementMaterial",
                    vec![P::I(0)],
                    vec![
                        N("MappingInformationType", s("AllSame"), vec![]),
                        N("ReferenceInformationType", s("IndexToDirect"), vec![]),
                        N("Materials", vec![P::Is(vec![0])], vec![]),
                    ],
                ),
                N(
                    "Layer",
                    vec![P::I(0)],
                    ["LayerElementNormal", "LayerElementUV", "LayerElementMaterial"]
                        .iter()
                        .map(|t| N("LayerElement", vec![], vec![N("Type", s(t), vec![]), N("TypedIndex", vec![P::I(0)], vec![])]))
                        .collect(),
                ),
            ],
        ));
        o.push(model(m, name, "Mesh", [0.; 3]));
        o.push(N("Material", vec![P::L(mat), named(name, "Material"), P::S("".into())], vec![]));
        link(&mut c, m, 0);
        link(&mut c, g, m);
        link(&mut c, mat, m);
        let skin = id();
        o.push(N("Deformer", vec![P::L(skin), named(name, "Deformer"), P::S("Skin".into())], vec![]));
        link(&mut c, skin, g);
        let n = b1.min(b.len() - 1) - b0;
        let mut per: Vec<(Vec<i32>, Vec<f64>)> = (0..=n).map(|_| Default::default()).collect();
        for i in 0..pos.len() {
            let at = i as f64 / pos.len() as f64 * n as f64;
            let (k, t) = (at as usize, at.fract());
            per[k].0.push(i as i32);
            per[k].1.push(1. - t * 0.9);
            if k < n {
                per[k + 1].0.push(i as i32);
                per[k + 1].1.push(t * 0.9)
            }
        }
        for (k, (i, wt)) in per.into_iter().enumerate() {
            if i.is_empty() {
                continue;
            }
            let (cl, bone) = (id(), b0 + k);
            o.push(N(
                "Deformer",
                vec![P::L(cl), named(&b[bone].name, "SubDeformer"), P::S("Cluster".into())],
                vec![
                    N("Indexes", vec![P::Is(i)], vec![]),
                    N("Weights", vec![P::Ds(wt)], vec![]),
                    N("Transform", vec![matrix(b[bone].at.map(|x| -x))], vec![]),
                    N("TransformLink", vec![matrix(b[bone].at)], vec![]),
                ],
            ));
            link(&mut c, cl, skin);
            link(&mut c, bone_ids[bone], cl);
        }
        for k in 0..shapes {
            let (bs, ch, sh) = (id(), id(), id());
            let nm = shape_name(name, k);
            let count = pos.len() / if name == "Head" { 3 } else { 6 };
            let start = r.next() as usize % (pos.len() - count);
            let i: Vec<i32> = (start..start + count).map(|x| x as i32).collect();
            let d: Vec<f64> = i
                .iter()
                .flat_map(|&x| {
                    let q = 0.4 * (x as f64 * 0.01 + k as f64).sin() + 0.05 * r.f();
                    [q * 0.3, q, q * 0.5]
                })
                .collect();
            o.push(N("Deformer", vec![P::L(bs), named(&nm, "Deformer"), P::S("BlendShape".into())], vec![]));
            o.push(N(
                "Deformer",
                vec![P::L(ch), named(&nm, "SubDeformer"), P::S("BlendShapeChannel".into())],
                vec![N("DeformPercent", vec![P::D(0.)], vec![]), N("FullWeights", vec![P::Ds(vec![100.])], vec![])],
            ));
            o.push(N(
                "Geometry",
                vec![P::L(sh), named(&nm, "Geometry"), P::S("Shape".into())],
                vec![
                    N("Indexes", vec![P::Is(i)], vec![]),
                    N("Normals", vec![P::Ds(d.iter().map(|x| x * 0.1).collect())], vec![]),
                    N("Vertices", vec![P::Ds(d)], vec![]),
                ],
            ));
            link(&mut c, bs, g);
            link(&mut c, ch, bs);
            link(&mut c, sh, ch);
        }
    }
    let i1 = |n: &'static str, v: i32| (n, "int", vec![P::I(v)]);
    (
        fbx::write(vec![
            N("FBXHeaderExtension", vec![], vec![N("FBXVersion", vec![P::I(7400)], vec![])]),
            N(
                "GlobalSettings",
                vec![],
                vec![p70(vec![
                    i1("UpAxis", 1),
                    i1("UpAxisSign", 1),
                    i1("FrontAxis", 2),
                    i1("FrontAxisSign", 1),
                    i1("CoordAxis", 0),
                    i1("CoordAxisSign", 1),
                    ("UnitScaleFactor", "double", vec![P::D(1.)]),
                ])],
            ),
            N("Objects", vec![], o),
            N("Connections", vec![], c),
        ]),
        tris,
    )
}
fn picture(path: &Path, side: u32, alpha: bool, r: &mut Rng) {
    let mut b = vec![0u8; (side * side * 4) as usize];
    for (i, p) in b.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i as u32 % side) as f32 / side as f32, (i as u32 / side) as f32 / side as f32);
        let n = if i % 2 == 0 { r.next() } else { r.0 >> 9 };
        p[0] = (120. + 80. * (x * 21.).sin() * (y * 13.).cos()) as u8 + (n & 7) as u8;
        p[1] = (110. + 70. * (x * 9. + y * 17.).sin()) as u8 + (n >> 3 & 7) as u8;
        p[2] = (130. + 60. * (y * 30.).sin()) as u8 + (n >> 6 & 7) as u8;
        p[3] = if alpha && (x * 40.).sin() > 0.6 { 40 } else { 255 };
    }
    if alpha {
        image::save_buffer(path, &b, side, side, image::ColorType::Rgba8).unwrap()
    } else {
        let rgb: Vec<u8> = b.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        image::save_buffer(path, &rgb, side, side, image::ColorType::Rgb8).unwrap()
    }
}
struct Files<'a> {
    root: &'a Path,
    all: Vec<(String, String)>,
    r: Rng,
}
impl Files<'_> {
    fn meta(&mut self, rel: &str, body: &str) -> String {
        let g = guid(&mut self.r);
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(self.root.join(format!("{rel}.meta")), format!("fileFormatVersion: 2\nguid: {g}\n{body}")).unwrap();
        self.all.push((g.clone(), rel.into()));
        g
    }
    fn put(&mut self, rel: &str, body: &str, bytes: &[u8]) -> String {
        let g = self.meta(rel, body);
        fs::write(self.root.join(rel), bytes).unwrap();
        g
    }
}
pub fn project(root: &Path) {
    let mut f = Files { root, all: vec![], r: Rng(0x9e37_79b9_7f4a_7c15) };
    let native = "NativeFormatImporter:\n  externalObjects: {}\n  mainObjectFileID: 11400000\n  userData: \n  assetBundleName: \n  assetBundleVariant: \n";
    let mono = "MonoImporter:\n  externalObjects: {}\n  serializedVersion: 2\n  defaultReferences: []\n  executionOrder: 0\n  icon: {instanceID: 0}\n  userData: \n  assetBundleName: \n  assetBundleVariant: \n";
    let long = format!("TextureImporter:\n{}", "  aSetting: 1\n  anotherSetting: {x: 0, y: 0}\n".repeat(55));
    // Everything a project has beside the avatar: metas are real in size; the files' own data is a hole, since nothing reads it.
    let kinds: [(&str, &str, usize, u64); 9] = [
        ("cs", mono, 5200, 7_000),
        ("shader", mono, 700, 60_000),
        ("cginc", mono, 1900, 22_000),
        ("png", &long, 2600, 900_000),
        ("mat", native, 1500, 7_000),
        ("prefab", native, 900, 70_000),
        ("anim", native, 1300, 40_000),
        ("asset", native, 1400, 30_000),
        ("fbx", &long, 320, 4_000_000),
    ];
    let roots = [
        "Packages/com.vrchat.avatars",
        "Packages/com.vrchat.base",
        "Packages/com.poiyomi.toon",
        "Packages/com.vrcfury.vrcfury",
        "Packages/com.clothes.tool",
        "Library/PackageCache/com.unity.collab@2.0",
        "Assets/Shop/Outfits",
        "Assets/Shop/Hair",
        "Assets/Shop/Props",
        "Assets/Worlds",
        "Assets/Tools",
        "Assets/Old",
    ];
    for (ext, meta, count, size) in kinds {
        for i in 0..count {
            let r = f.r.next() as usize;
            let rel = format!("{}/Group{}/Part{}/File{i}.{ext}", roots[r % roots.len()], r / 16 % 9, r / 256 % 14);
            f.meta(&rel, meta);
            fs::File::create(root.join(&rel)).unwrap().set_len(size).unwrap();
        }
    }
    let b = bones();
    let (data, tris) = body_fbx(&b, &mut f.r);
    let mut human = String::from(
        "ModelImporter:\n  serializedVersion: 22200\n  meshes:\n    globalScale: 1\n    useFileScale: 1\n    importBlendShapes: 1\n  humanDescription:\n    human:\n",
    );
    for x in &b[1..] {
        if !x.name.starts_with("Strand") {
            let _ = write!(human, "    - boneName: {0}\n      humanName: {0}\n      limit:\n        useDefaultValues: 1\n", x.name);
        }
    }
    human += "  animationType: 3\n";
    println!("fbx {} KB, {tris} triangles, {} bones", data.len() >> 10, b.len());
    let body = f.put("Assets/Paper/Models/Paper.fbx", &human, &data);
    let shader = f.put(
        "Assets/Paper/Shaders/Toon.shader",
        mono,
        format!("Shader \".poiyomi/Poiyomi Toon\" {{\n{}}}\n", "  // a line of a long shader\n".repeat(20_000)).as_bytes(),
    );
    let mut mats = vec![];
    for (i, m) in MESHES.iter().enumerate() {
        let mut tex = String::new();
        for (k, side, use_) in [("_MainTex", if i < 4 { 4096 } else { 2048 }, true), ("_BumpMap", 2048, true), ("_EmissionMap", 2048, i % 3 == 0)] {
            if !use_ {
                continue;
            }
            let rel = format!("Assets/Paper/Textures/{}{k}.png", m.0);
            let g = f.meta(&rel, &long);
            picture(&root.join(&rel), side, k == "_MainTex" && i % 4 == 2, &mut f.r);
            let _ = write!(
                tex,
                "    - {k}:\n        m_Texture: {{fileID: 2800000, guid: {g}, type: 3}}\n        m_Scale: {{x: 1, y: 1}}\n        m_Offset: {{x: 0, y: 0}}\n"
            );
        }
        let floats: String = (0..900).map(|k| format!("    - _Setting{k}: 0\n")).collect();
        let text = format!(
            "%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n--- !u!21 &2100000\nMaterial:\n  m_Name: {}\n  m_Shader: {{fileID: 4800000, guid: {shader}, type: 3}}\n  m_ValidKeywords: []\n  m_CustomRenderQueue: -1\n  m_SavedProperties:\n    serializedVersion: 3\n    m_TexEnvs:\n{tex}    m_Floats:\n{floats}    m_Colors:\n    - _Color: {{r: 1, g: 1, b: 1, a: 1}}\n",
            m.0
        );
        mats.push(f.put(&format!("Assets/Paper/Materials/{}.mat", m.0), native, text.as_bytes()));
    }
    // FX: sixty layers, each a toggle of one clip, and the long tail of states a real controller has.
    let (mut fx, mut layers) = (String::from("%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n"), String::new());
    for i in 0..60 {
        let clip = format!(
            "%YAML 1.1\n--- !u!74 &7400000\nAnimationClip:\n  m_Name: Clip{i}\n  m_FloatCurves:\n  - curve:\n      serializedVersion: 2\n      m_Curve:\n      - serializedVersion: 3\n        time: 0\n        value: 1\n    attribute: m_IsActive\n    path: Jewels\n    classID: 1\n    script: {{fileID: 0}}\n"
        );
        let g = f.put(&format!("Assets/Paper/FX/Clip{i}.anim"), native, clip.as_bytes());
        let _ = write!(
            layers,
            "  - serializedVersion: 5\n    m_Name: Layer{i}\n    m_StateMachine: {{fileID: {}}}\n    m_Mask: {{fileID: 0}}\n    m_BlendingMode: 0\n    m_DefaultWeight: 1\n",
            5000 + i
        );
        let _ = write!(
            fx,
            "--- !u!1107 &{}\nAnimatorStateMachine:\n  m_Name: Layer{i}\n  m_EntryTransitions: []\n  m_AnyStateTransitions: []\n  m_StateMachineBehaviours: []\n  m_DefaultState: {{fileID: {}}}\n--- !u!1102 &{}\nAnimatorState:\n  m_Name: On\n  m_StateMachineBehaviours: []\n  m_Transitions: []\n  m_Motion: {{fileID: 7400000, guid: {g}, type: 2}}\n",
            5000 + i,
            6000 + i,
            6000 + i
        );
    }
    for i in 0..6000 {
        let _ = write!(
            fx,
            "--- !u!1101 &{}\nAnimatorStateTransition:\n  m_ObjectHideFlags: 1\n  m_CorrespondingSourceObject: {{fileID: 0}}\n  m_Name: \n  m_Conditions:\n  - m_ConditionMode: 1\n    m_ConditionEvent: Toggle{}\n    m_EventTreshold: 0\n  m_DstStateMachine: {{fileID: 0}}\n  m_DstState: {{fileID: 6000}}\n  m_Solo: 0\n  m_Mute: 0\n  m_IsExit: 0\n  serializedVersion: 3\n  m_TransitionDuration: 0\n  m_HasExitTime: 0\n",
            100_000 + i,
            i % 60
        );
    }
    let _ = write!(fx, "--- !u!91 &9100000\nAnimatorController:\n  m_Name: FX\n  m_AnimatorParameters: []\n  m_AnimatorLayers:\n{layers}");
    let fxg = f.put("Assets/Paper/FX/FX.controller", native, fx.as_bytes());
    // The avatar's prefab.
    let mut t = String::from("%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n");
    let go = |t: &mut String, i: usize, name: &str, parent: usize, p: [f64; 3], extra: &str| {
        let _ = write!(
            t,
            "--- !u!1 &{0}\nGameObject:\n  m_ObjectHideFlags: 0\n  serializedVersion: 6\n  m_Component:\n  - component: {{fileID: {1}}}\n{extra}  m_Layer: 0\n  m_Name: {name}\n  m_TagString: Untagged\n  m_IsActive: 1\n--- !u!4 &{1}\nTransform:\n  m_GameObject: {{fileID: {0}}}\n  m_LocalRotation: {{x: 0, y: 0, z: 0, w: 1}}\n  m_LocalPosition: {{x: {2}, y: {3}, z: {4}}}\n  m_LocalScale: {{x: 1, y: 1, z: 1}}\n  m_Father: {{fileID: {5}}}\n",
            10_000 + i,
            20_000 + i,
            -p[0] / 100.,
            p[1] / 100.,
            p[2] / 100.,
            if parent == usize::MAX { 0 } else { 20_000 + parent }
        );
    };
    go(&mut t, 0, "Paper", usize::MAX, [0.; 3], "");
    for (i, x) in b.iter().enumerate() {
        let q = if i == 0 { [0.; 3] } else { b[x.parent].at };
        go(&mut t, i + 1, &x.name, if i == 0 { 0 } else { x.parent + 1 }, std::array::from_fn(|k| x.at[k] - q[k]), "");
    }
    for (i, m) in MESHES.iter().enumerate() {
        let k = 1000 + i;
        go(&mut t, k, m.0, 0, [0.; 3], "");
        let bones: String = (m.7..=m.8.min(b.len() - 1)).map(|j| format!("  - {{fileID: {}}}\n", 20_001 + j)).collect();
        let _ = write!(
            t,
            "--- !u!137 &{}\nSkinnedMeshRenderer:\n  m_GameObject: {{fileID: {}}}\n  m_Enabled: 1\n  m_Materials:\n  - {{fileID: 2100000, guid: {}, type: 2}}\n  m_Mesh: {{fileID: {}, guid: {body}, type: 3}}\n  m_Bones:\n{bones}  m_BlendShapeWeights: []\n  m_RootBone: {{fileID: 20002}}\n",
            30_000 + i,
            10_000 + k,
            mats[i],
            file_id("Mesh", m.0, 0)
        );
    }
    let vis: String = FACE.iter().map(|v| format!("  - vrc.v_{v}\n")).collect();
    let _ = write!(
        t,
        "--- !u!114 &501\nMonoBehaviour:\n  m_GameObject: {{fileID: 10000}}\n  m_Enabled: 1\n  blueprintId: avtr_paper\n--- !u!114 &502\nMonoBehaviour:\n  m_GameObject: {{fileID: 10000}}\n  m_Enabled: 1\n  ViewPosition: {{x: 0, y: 1.62, z: 0.08}}\n  VisemeSkinnedMesh: {{fileID: 30001}}\n  VisemeBlendShapes:\n{vis}  baseAnimationLayers:\n  - isEnabled: 0\n    type: 5\n    animatorController: {{fileID: 9100000, guid: {fxg}, type: 2}}\n    mask: {{fileID: 0}}\n    isDefault: 0\n  customEyeLookSettings:\n    eyelidsSkinnedMesh: {{fileID: 30001}}\n    eyelidsBlendshapes: 0f000000ffffffffffffffff\n"
    );
    for c in 0..20 {
        let root = 61 + c * 5;
        let _ = write!(
            t,
            "--- !u!114 &{}\nMonoBehaviour:\n  m_GameObject: {{fileID: {}}}\n  m_Enabled: 1\n  integrationType: 1\n  rootTransform: {{fileID: {}}}\n  pull: 0.2\n  spring: 0.4\n  gravity: 0.1\n  radius: 0.02\n  ignoreTransforms: []\n",
            600 + c,
            10_000 + root,
            20_000 + root
        );
    }
    let prefab = f.put("Assets/Paper/Paper.prefab", native, t.as_bytes());
    // A scene with other things in it.
    let mut s = String::from("%YAML 1.1\n%TAG !u! tag:unity3d.com,2011:\n");
    for i in 0..4000 {
        go(&mut s, 100_000 + i, &format!("Thing{i}"), if i % 8 == 0 { usize::MAX } else { 100_000 + i - i % 8 }, [i as f64, 0., 0.], "");
    }
    let _ = write!(
        s,
        "--- !u!1001 &1024\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 0}}\n    m_Modifications:\n    - target: {{fileID: 20000, guid: {prefab}, type: 3}}\n      propertyPath: m_LocalPosition.x\n      value: 1\n      objectReference: {{fileID: 0}}\n  m_SourcePrefab: {{fileID: 100100000, guid: {prefab}, type: 3}}\n"
    );
    f.put("Assets/Paper/Stage.unity", "DefaultImporter:\n", s.as_bytes());
    println!("{} assets with a .meta, scene {} KB, prefab {} KB, FX {} KB", f.all.len(), s.len() >> 10, t.len() >> 10, fx.len() >> 10);
    database(root, &f.all);
}
/// `SourceAssetDB` as the reader reads it: an LMDB file with the table GuidToPath, and room as a real one has.
fn database(root: &Path, all: &[(String, String)]) {
    const S: usize = 4096;
    let leaf = |items: &[(Vec<u8>, u16, Vec<u8>)]| {
        let mut p = vec![0u8; S];
        p[10..12].copy_from_slice(&2u16.to_le_bytes());
        p[12..14].copy_from_slice(&((16 + 2 * items.len()) as u16).to_le_bytes());
        let mut at = S;
        for (i, (k, fl, v)) in items.iter().enumerate() {
            at -= (8 + k.len() + v.len() + 1) & !1;
            p[16 + 2 * i..18 + 2 * i].copy_from_slice(&(at as u16).to_le_bytes());
            p[at..at + 2].copy_from_slice(&(v.len() as u16).to_le_bytes());
            p[at + 4..at + 6].copy_from_slice(&fl.to_le_bytes());
            p[at + 6..at + 8].copy_from_slice(&(k.len() as u16).to_le_bytes());
            p[at + 8..at + 8 + k.len()].copy_from_slice(k);
            p[at + 8 + k.len()..at + 8 + k.len() + v.len()].copy_from_slice(v);
        }
        p
    };
    let mut items: Vec<(Vec<u8>, u16, Vec<u8>)> = all
        .iter()
        .map(|(g, rel)| {
            (
                (0..16)
                    .map(|i| {
                        let h = |c: u8| (c as char).to_digit(16).unwrap() as u8;
                        let b = g.as_bytes();
                        h(b[2 * i]) | h(b[2 * i + 1]) << 4
                    })
                    .collect(),
                0,
                [rel.as_bytes(), &[0]].concat(),
            )
        })
        .collect();
    items.sort();
    let mut pages = vec![vec![0u8; S]; 2];
    let mut level = vec![];
    for c in items.chunks(24) {
        level.push(pages.len() as u64);
        pages.push(leaf(c))
    }
    while level.len() > 1 {
        let mut up = vec![];
        for c in level.chunks(200) {
            let mut p = vec![0u8; S];
            p[10..12].copy_from_slice(&1u16.to_le_bytes());
            p[12..14].copy_from_slice(&((16 + 2 * c.len()) as u16).to_le_bytes());
            for (i, &pg) in c.iter().enumerate() {
                let at = S - 8 * (i + 1);
                p[16 + 2 * i..18 + 2 * i].copy_from_slice(&(at as u16).to_le_bytes());
                p[at..at + 2].copy_from_slice(&(pg as u16).to_le_bytes());
            }
            up.push(pages.len() as u64);
            pages.push(p);
        }
        level = up;
    }
    let mut v = vec![0u8; 48];
    v[40..48].copy_from_slice(&level[0].to_le_bytes());
    let main = pages.len() as u64;
    pages.push(leaf(&[(b"GuidToPath\0".to_vec(), 2, v)]));
    for m in 0..2 {
        let p = &mut pages[m];
        p[16..20].copy_from_slice(&0xBEEF_C0DEu32.to_le_bytes());
        p[40..44].copy_from_slice(&(S as u32).to_le_bytes());
        p[128..136].copy_from_slice(&main.to_le_bytes());
        p[144..152].copy_from_slice(&(m as u64 + 1).to_le_bytes());
    }
    let mut out = pages.concat();
    let mut r = Rng(7);
    while out.len() < 40 << 20 {
        out.extend(r.next().to_le_bytes())
    }
    fs::create_dir_all(root.join("Library")).unwrap();
    fs::write(root.join("Library/SourceAssetDB"), out).unwrap();
}
