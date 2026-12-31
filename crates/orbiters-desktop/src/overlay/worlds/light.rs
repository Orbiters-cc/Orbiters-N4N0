//! Light copies of the 3D pictures kept on this computer, for the show that plays while VRChat starts ([`super::show`]): the ones somebody
//! already looked at in Worlds in 3D, thinned to [`MOST`] splats at most and turned to one place, so that any two can be shown one after the
//! other at once (about 10 MB each). They are made when a picture is downloaded, or a while later in the background for those that were
//! there before; never at the press on Play, and nothing is downloaded for them.
//!
//! **Only what everyone may see**: a picture shared with some players has no light copy, and one that was made goes as soon as the list
//! says that its picture is no longer there for everyone ([`Lights::keep_only`]). Nor have a person's own captures any: somebody may be
//! streaming when they press Play.
//!
//! They lie in the pictures' own folder and count in its cap: the least lately shown go first ([`super::cache::Disk`]).
//!
//! A copy stands with the start eye over the origin, its ground at 0, looking along +Z (Unity's axes). The turn is a whole number of the
//! sky map's columns, so the sky turns with it exactly.

use super::cache::{Disk, Key, Validators};
use super::catalog::{Capture, Entry};
use super::stereo::StartView;
use orbiters_reconstruct::gaussians::Gaussians;
use orbiters_reconstruct::sky::SkyMap;
use orbiters_reconstruct::tree::Tree;

/// Splats in a copy at most.
pub const MOST: usize = 300_000;
/// Copies kept at most.
pub const KEPT: usize = 12;
/// With fewer than this a start has too little to show: some are fetched for it ([`starters`]).
pub const STARTERS: usize = 3;
/// The splats of a picture fetched for that alone: 14 MB to download at most.
const STARTER_SPLATS: std::ops::RangeInclusive<u32> = 100_000..=700_000;
/// The sky maps' width.
pub const SKY: usize = 512;
const PART: &str = "light";
/// Shows that run now: no copy is made beside one, as VRChat is starting.
pub static SHOWING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const MAGIC: &[u8; 8] = b"N4LIGHT1";

/// Who is named with a picture, as Orbiters names them to everyone. It stands beside the copy, not in it: copies made before there was a label
/// for them have it as soon as the list is read, and it follows the list from then on. Nothing is asked for because of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Who {
    /// The world's author.
    pub author: Option<String>,
    /// Who took the picture and shared it. Orbiters' own pictures name nobody.
    pub uploader: Option<String>,
}

impl Who {
    pub fn of(e: &Entry) -> Self {
        let said = |name: &Option<String>| name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned);
        Self { author: said(&e.author), uploader: said(&e.uploader).filter(|_| !e.official) }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A light copy.
#[derive(Clone, Debug)]
pub struct Light {
    /// Its world's name.
    pub world: String,
    pub who: Who,
    pub gaussians: Gaussians,
    /// [`SKY`] across.
    pub sky: Option<SkyMap>,
}

/// The coarsest boxes of `tree` whose left-out detail is under one angle seen from `eye`, that angle the smallest at which they are `most`
/// splats at most: as sharp everywhere as that many allow.
pub fn cut(tree: &Tree, eye: [f32; 3], most: usize) -> Gaussians {
    let nodes = &tree.nodes;
    // The angle at which each box is fine enough by itself.
    let own: Vec<f32> = nodes
        .iter()
        .map(|n| {
            let far = (0..3).map(|i| (n.center[i] - eye[i]).powi(2)).sum::<f32>().sqrt() - n.radius;
            if n.leaf { 0.0 } else { n.error.max(1e-6) / far.max(0.4) }
        })
        .collect();
    let parents: Vec<f32> = nodes.iter().map(|n| n.parent.map_or(f32::INFINITY, |p| own[p as usize])).collect();
    let picked = |i: usize, angle: f32| own[i] <= angle && parents[i] > angle;
    let count = |angle: f32| nodes.iter().enumerate().filter(|(i, _)| picked(*i, angle)).map(|(_, n)| n.count as usize).sum::<usize>();
    let mut angle = 0.0;
    if count(0.0) > most {
        let (mut fine, mut coarse) = (1e-6f32, 100.0f32);
        for _ in 0..40 {
            let middle = (fine * coarse).sqrt();
            if count(middle) > most { fine = middle } else { coarse = middle }
        }
        angle = coarse;
    }
    // (Asked box by box, in their order.)
    let at = std::cell::Cell::new(0);
    tree.select(|_| picked(at.replace(at.get() + 1), angle))
}

/// `sky` [`SKY`] across: each texel the mean of what it covers.
fn smaller(sky: &SkyMap) -> SkyMap {
    let (w, h) = (sky.width as usize, sky.width as usize / 2);
    let mut rgb = Vec::with_capacity(SKY * SKY / 2);
    for y in 0..SKY / 2 {
        let rows = y * h / (SKY / 2)..((y + 1) * h).div_ceil(SKY / 2).min(h);
        for x in 0..SKY {
            let columns = x * w / SKY..((x + 1) * w).div_ceil(SKY).min(w);
            let (mut sum, mut n) = ([0.0f32; 3], 0.0f32);
            for r in rows.clone() {
                for c in columns.clone() {
                    let texel = sky.rgb[r * w + c];
                    (0..3).for_each(|i| sum[i] += texel[i]);
                    n += 1.0;
                }
            }
            rgb.push(sum.map(|s| s / n.max(1.0)));
        }
    }
    SkyMap { width: SKY as u32, rgb }
}

/// `g` and its sky with the start eye over the origin, its ground at 0, looking along +Z.
fn settled(mut g: Gaussians, sky: Option<&SkyMap>, view: &StartView) -> (Gaussians, Option<SkyMap>) {
    let columns = (-view.yaw() / std::f32::consts::TAU * SKY as f32).round();
    let (s, c) = (columns / SKY as f32 * std::f32::consts::TAU).sin_cos();
    let half = columns / SKY as f32 * std::f32::consts::PI;
    let (w, y) = (half.cos(), half.sin());
    let (eye, ground) = (view.eye(), view.ground());
    for m in &mut g.means {
        let d = [m[0] - eye[0], m[1] - ground, m[2] - eye[2]];
        *m = [c * d[0] + s * d[2], d[1], -s * d[0] + c * d[2]];
    }
    for q in &mut g.rotations {
        // (cos, 0, sin, 0) · q.
        let [a, b, e, f] = *q;
        *q = [w * a - y * e, w * b + y * f, w * e + y * a, w * f - y * b];
    }
    let sky = sky.map(|sky| {
        let mut small = smaller(sky);
        let by = (columns as i64).rem_euclid(SKY as i64) as usize;
        small.rgb.chunks_exact_mut(SKY).for_each(|row| row.rotate_right(by));
        small
    });
    (g, sky)
}

impl Light {
    /// Of a downloaded tree.
    pub fn of_tree(tree: &Tree, sky: Option<&SkyMap>, view: &StartView, world: &str) -> Self {
        let (gaussians, sky) = settled(cut(tree, view.eye(), MOST), sky, view);
        Self { world: world.to_string(), who: Who::default(), gaussians, sky }
    }

    pub fn file(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.gaussians.len() * 32 + SKY * SKY / 2 * 3);
        out.extend_from_slice(MAGIC);
        let name = self.world.as_bytes();
        for n in [self.gaussians.len(), self.sky.as_ref().map_or(0, |s| s.width as usize), name.len()] {
            out.extend_from_slice(&(n as u32).to_le_bytes());
        }
        out.extend_from_slice(name);
        for i in 0..self.gaussians.len() {
            orbiters_reconstruct::web::write_splat(&mut out, &self.gaussians, i);
        }
        for texel in self.sky.iter().flat_map(|s| &s.rgb) {
            out.extend(texel.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
        out
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(MAGIC)?;
        let n = |i: usize| rest.get(i * 4..i * 4 + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four")) as usize);
        let (splats, sky, name) = (n(0)?, n(1)?, n(2)?);
        if splats == 0 || splats > MOST || !(sky == 0 || sky == SKY) || name > 4096 {
            return None;
        }
        let rest = rest.get(12..)?;
        let world = String::from_utf8(rest.get(..name)?.to_vec()).ok()?;
        let rest = &rest[name..];
        let gaussians = orbiters_reconstruct::web::read_splat(rest.get(..splats * 32)?).ok()?;
        let texels = &rest[splats * 32..];
        if texels.len() != sky * sky / 2 * 3 {
            return None;
        }
        let sky = (sky > 0).then(|| SkyMap { width: sky as u32, rgb: texels.chunks_exact(3).map(|c| [c[0], c[1], c[2]].map(|v| f32::from(v) / 255.0)).collect() });
        Some(Self { world, who: Who::default(), gaussians, sky })
    }
}

/// Whether everyone may see `e`, and this computer has nothing of its own in it.
pub fn for_everyone(e: &Entry) -> bool {
    e.capture && e.only_for.is_none() && e.local.is_none() && !e.is_shared()
}

/// What is fetched where fewer than [`STARTERS`] of `listed` have a copy among `have`: public pictures that are small to download, Orbiters' own and those of
/// the best liked worlds first.
pub fn starters<'a>(listed: &'a [Entry], have: &[String]) -> Vec<&'a Entry> {
    let mut may: Vec<&Entry> = listed.iter().filter(|e| for_everyone(e) && e.slot.is_some() && STARTER_SPLATS.contains(&e.splats) && !have.contains(&Key::of(e).file(PART))).collect();
    may.sort_by_key(|e| (!e.official, std::cmp::Reverse(e.favorites.unwrap_or(0))));
    may.truncate(STARTERS.saturating_sub(have.len()));
    may
}

/// The light copies on disk.
pub struct Lights<'a>(pub &'a Disk);

impl Lights<'_> {
    pub fn names(&self) -> Vec<String> {
        self.0.names().into_iter().filter(|n| n.ends_with(&format!("-{PART}"))).collect()
    }

    /// `e`'s copy, if everyone may see it: made of its tree, and the oldest of them go beyond [`KEPT`]. Whether there is one now.
    pub fn make(&self, e: &Entry, tree: &Tree, sky: Option<&SkyMap>) -> bool {
        let name = Key::of(e).file(PART);
        if !for_everyone(e) {
            self.0.remove(&name);
            return false;
        }
        if self.0.names().contains(&name) {
            return true;
        }
        let made = self.0.write(&name, &Light::of_tree(tree, sky, &e.view, &e.name).file(), &Validators { url: PART.to_string(), who: Who::of(e), ..Default::default() });
        let mut names = self.names();
        // (As listed: the least lately used first.)
        while names.len() > KEPT {
            let oldest = names.iter().position(|n| *n != name).unwrap_or(0);
            self.0.remove(&names.remove(oldest));
        }
        made
    }

    /// The list was read: a copy whose picture is not in it for everyone any more goes, and those that stay name who the list names.
    pub fn keep_only(&self, listed: &[Entry]) {
        let may: std::collections::HashMap<String, Who> = listed.iter().filter(|e| for_everyone(e)).map(|e| (Key::of(e).file(PART), Who::of(e))).collect();
        for name in self.names() {
            match may.get(&name) {
                None => self.0.remove(&name),
                Some(who) => {
                    if let Some(about) = self.0.about(&name).filter(|a| a.who != *who) {
                        self.0.say(&name, &Validators { who: who.clone(), ..about });
                    }
                }
            }
        }
    }

    pub fn read(&self, name: &str) -> Option<Light> {
        let (bytes, about) = self.0.read(name)?;
        let light = Light::parse(&bytes).map(|l| Light { who: about.who, ..l });
        match light {
            Some(_) => self.0.touch(name),
            None => self.0.remove(name),
        }
        light
    }

    /// Makes the copies the kept pictures of `listed` have none of, one after the other: read from the disk alone. How many it made.
    pub fn catch_up(&self, listed: &[Entry], stop: &dyn Fn() -> bool) -> usize {
        let (kept, have) = (self.0.names(), self.names());
        let mut made = 0;
        for e in listed.iter().filter(|e| for_everyone(e)) {
            let key = Key::of(e);
            if have.len() + made >= KEPT || stop() {
                break;
            }
            if have.contains(&key.file(PART)) || !kept.contains(&key.file("pc")) {
                continue;
            }
            let Some(tree) = self.0.read(&key.file("pc")).filter(|(b, _)| orbiters_reconstruct::tree_file::key(b).is_ok_and(|k| k == e.key)).and_then(|(b, _)| Tree::parse(&b).ok()) else { continue };
            let sky = if e.sky { self.0.read(&key.file("sky")).and_then(|(b, _)| super::catalog::sky_map(&b).ok()) } else { None };
            made += usize::from(self.make(e, &tree, sky.as_ref()));
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
        made
    }
}

/// `from` giving way to `to` in one set, for [`super::view::View::change_to`]: the ones that go first.
pub fn both(from: &Light, to: &Light) -> Capture {
    let mut g = Gaussians::default();
    for light in [from, to] {
        g.means.extend_from_slice(&light.gaussians.means);
        g.log_scales.extend_from_slice(&light.gaussians.log_scales);
        g.rotations.extend_from_slice(&light.gaussians.rotations);
        g.opacity_logits.extend_from_slice(&light.gaussians.opacity_logits);
        g.colors.extend_from_slice(&light.gaussians.colors);
    }
    let sky = |l: &Light| l.sky.clone().unwrap_or_else(|| {
        let c = orbiters_reconstruct::sky::horizon(&l.gaussians).unwrap_or(super::render::BACKGROUND);
        SkyMap { width: SKY as u32, rgb: vec![c; SKY * SKY / 2] }
    });
    Capture::changing(g, sky(from), sky(to), from.gaussians.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_reconstruct::gaussians::rotation_matrix;

    fn some(n: usize) -> Gaussians {
        let mut g = Gaussians::default();
        for i in 0..n {
            let (a, r) = (i as f32 * 2.399, 0.5 + (i as f32).sqrt() * 0.4);
            g.push([a.sin() * r, (i % 7) as f32 * 0.3, a.cos() * r], [-3.0, -3.4, -4.0], [0.8, 0.1, 0.5, 0.2], 3.0, [0.3, (i % 10) as f32 / 10.0, 0.7]);
        }
        g
    }

    #[test]
    fn a_cut_keeps_within_its_number_and_covers_everything_once() {
        let g = some(6000);
        let tree = orbiters_reconstruct::tree::build(&g, &(0..g.len()).collect::<Vec<_>>());
        let eye = [0.0, 1.6, 0.0];
        assert_eq!(cut(&tree, eye, 100_000).len(), tree.leaf_splats().len(), "all of it where it fits");
        let few = cut(&tree, eye, 2000);
        assert!(few.len() <= 2000 && few.len() > 400, "{}", few.len());
        // As far out as all of it.
        let far = |g: &Gaussians| g.means.iter().map(|m| m[0].hypot(m[2])).fold(0.0, f32::max);
        assert!(far(&few) > far(&g) * 0.85);
    }

    /// Turned with its view: what stood ahead of the start eye stands ahead along +Z, its shape and its sky with it.
    #[test]
    fn a_copy_stands_over_the_origin_looking_ahead_with_its_sky() {
        // Looking along +X in Unity's axes (the view's own Z is the negated one).
        let view = StartView { position: [5.0, 3.6, -2.0], target: [9.0, 3.6, -2.0], floor: Some(2.0), eye_height: None };
        let mut g = Gaussians::default();
        g.push([8.0, 2.0, 2.0], [0.0, -2.0, -3.0], [1.0, 0.0, 0.0, 0.0], 1.0, [1.0; 3]);
        let mut sky = SkyMap { width: SKY as u32, rgb: vec![[0.0; 3]; SKY * SKY / 2] };
        let (ahead, up) = ([1.0f32, 0.1, 0.0], [0.0f32, 0.1, 1.0]);
        sky.rgb[orbiters_reconstruct::sky::texel(ahead, SKY)] = [1.0; 3];
        let (g, sky) = settled(g, Some(&sky), &view);
        let m = g.means[0];
        assert!(m[0].abs() < 0.02 && m[1].abs() < 1e-5 && (m[2] - 3.0).abs() < 0.01, "{m:?}");
        // Its long side lay along +X, away from the eye: it does still.
        let r = rotation_matrix(g.rotations[0]);
        assert!((r[2][0].abs() - 1.0).abs() < 1e-3, "{r:?}");
        let sky = sky.unwrap();
        let lit = sky.rgb.iter().position(|c| c[0] > 0.9).unwrap() as i64;
        let there = orbiters_reconstruct::sky::texel(up, SKY) as i64;
        assert!((lit - there).abs() <= 1, "{lit} {there}");
    }

    #[test]
    fn a_file_comes_back_as_it_was_and_a_broken_one_is_none() {
        let light = Light { world: "Made-up world é".into(), who: Who::default(), gaussians: some(50), sky: Some(SkyMap { width: SKY as u32, rgb: vec![[0.2, 0.4, 0.6]; SKY * SKY / 2] }) };
        let bytes = light.file();
        let back = Light::parse(&bytes).unwrap();
        assert_eq!((back.world.as_str(), back.gaussians.len()), ("Made-up world é", 50));
        assert!((back.gaussians.means[7][2] - light.gaussians.means[7][2]).abs() < 1e-4);
        assert!((back.sky.unwrap().rgb[9][1] - 0.4).abs() < 0.01);
        for broken in [&bytes[..bytes.len() - 1], &bytes[..20], &bytes[1..], &[]] {
            assert!(Light::parse(broken).is_none());
        }
    }

    fn entry(id: u64) -> Entry {
        let mut e = super::super::catalog::entry_for_test(id);
        e.capture = true;
        e
    }

    /// The owner's rule: "if the cache holds copies of pictures shared privately with them, leave those out too".
    #[test]
    fn only_what_everyone_may_see_has_a_copy_and_it_goes_when_that_ends() {
        let dir = std::env::temp_dir().join(format!("orbiters-lights-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let disk = Disk::new(dir.clone(), 1 << 30, 0);
        let lights = Lights(&disk);
        let g = some(500);
        let tree = orbiters_reconstruct::tree::build(&g, &(0..g.len()).collect::<Vec<_>>());
        let (public, mut private) = (entry(1), entry(2));
        private.only_for = Some(vec!["Made-up".into()]);
        assert!(lights.make(&public, &tree, None) && !lights.make(&private, &tree, None));
        assert_eq!(lights.names().len(), 1);
        assert_eq!(lights.read(&lights.names()[0]).unwrap().world, public.name);
        // Never more than the cap.
        for id in 10..10 + KEPT as u64 + 3 {
            assert!(lights.make(&entry(id), &tree, None));
        }
        assert_eq!(lights.names().len(), KEPT);
        let last = entry(10 + KEPT as u64 + 2);
        let mut hidden = last.clone();
        hidden.only_for = Some(Vec::new());
        lights.keep_only(std::slice::from_ref(&last));
        assert_eq!(lights.names().len(), 1);
        lights.keep_only(&[hidden]);
        assert!(lights.names().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Copies made before there was a label for them name who the list names once it is read, and follow it; Orbiters' own name nobody; and a picture no
    /// longer public is gone with the names of who made it. Read again, a copy counts as used no later than it was.
    #[test]
    fn who_is_named_follows_the_list_and_goes_with_the_picture() {
        let dir = std::env::temp_dir().join(format!("orbiters-who-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let disk = Disk::new(dir.clone(), 1 << 30, 0);
        let lights = Lights(&disk);
        let mut e = entry(1);
        (e.author, e.uploader, e.official) = (Some("Mei".into()), Some(" Kite ".into()), false);
        let name = Key::of(&e).file(PART);
        // (As the versions before kept it.)
        assert!(disk.write(&name, &Light { world: e.name.clone(), who: Who::default(), gaussians: some(20), sky: None }.file(), &Validators { url: PART.into(), ..Default::default() }));
        assert!(!String::from_utf8(std::fs::read(dir.join(format!("{name}.json"))).unwrap()).unwrap().contains("who"));
        assert_eq!(lights.read(&name).unwrap().who, Who::default());
        let used = || std::fs::metadata(dir.join(format!("{name}.bin"))).unwrap().modified().unwrap();
        let before = used();
        lights.keep_only(std::slice::from_ref(&e));
        assert_eq!(used(), before);
        assert_eq!(lights.read(&name).unwrap().who, Who { author: Some("Mei".into()), uploader: Some("Kite".into()) });
        (e.author, e.official) = (Some("  ".into()), true);
        lights.keep_only(std::slice::from_ref(&e));
        assert!(lights.read(&name).unwrap().who.is_empty());
        e.official = false;
        lights.keep_only(std::slice::from_ref(&e));
        assert_eq!(lights.read(&name).unwrap().who.uploader.as_deref(), Some("Kite"));
        e.only_for = Some(Vec::new());
        lights.keep_only(&[e]);
        assert!(lights.names().is_empty() && std::fs::read_dir(&dir).unwrap().next().is_none(), "nothing of it is left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_first_start_gets_a_few_small_public_pictures_and_no_other() {
        let of = |id: u64, splats: u32, favorites: u64| {
            let mut e = super::super::catalog::entry_for_test(id);
            (e.splats, e.favorites) = (splats, Some(favorites));
            e
        };
        let mut hidden = of(5, 300_000, 9_000);
        hidden.only_for = Some(Vec::new());
        let listed = [of(1, 300_000, 10), of(2, 2_000_000, 8_000), of(3, 400_000, 500), hidden, of(6, 500_000, 90), of(7, 350_000, 1)];
        let ids = |have: &[String]| starters(&listed, have).iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(&[]), [3, 6, 1]);
        assert_eq!(ids(&[Key::of(&listed[2]).file(PART)]), [6, 1]);
        assert!(ids(&["a", "b", "c"].map(String::from)).is_empty());
    }

    #[test]
    fn two_in_one_set_the_ones_that_go_first() {
        let light = |n, sky| Light { world: String::new(), who: Who::default(), gaussians: some(n), sky };
        let c = both(&light(30, None), &light(20, Some(SkyMap { width: SKY as u32, rgb: vec![[0.5; 3]; SKY * SKY / 2] })));
        assert_eq!(c.gaussians.len(), 50);
        let change = c.change.as_ref().unwrap();
        assert_eq!((change.split, change.to.len()), (30, SKY * SKY / 2));
        assert_eq!((c.within(0.0), c.within(c.farthest())), (0, 50), "none of it before it is ready, then all");
    }
}
