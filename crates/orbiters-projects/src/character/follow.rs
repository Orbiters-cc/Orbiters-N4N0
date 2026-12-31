//! What hangs from the body by a constraint (Unity's or VRChat's) instead of by its place in the hierarchy: an eye or a hat that
//! lies beside the armature and follows the head. At rest it is where its file has it; moved, it must go with what it follows.
use super::*;
use orbiters_character::skeleton::Skeleton;

/// Where something is put when the avatar is built, by the bones it goes with.
pub(super) enum Place {
    /// On a bone: at its position, turned as it is.
    On { bone: usize, how: Align },
    Follow(Follow),
}

/// What of it is made the bone's own. `scale`: as large as the bone is, times this.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Align {
    pub position: bool,
    pub rotation: bool,
    pub scale: Option<f32>,
}

/// Unity's class numbers.
pub(crate) const PARENT: u32 = 1773428102;
pub(crate) const POSITION: u32 = 1818360608;
pub(crate) const ROTATION: u32 = 1818360609;

pub(super) struct Follow {
    /// (the bone followed, how much, and for a parent constraint where it is and how it is turned as seen from there).
    sources: Vec<(usize, f32, Vec3, Quat)>,
    position: bool,
    rotation: bool,
    /// A position or rotation constraint's own offset, and which of the two it is.
    offset: Vec3,
    parent: bool,
}

/// Unity's Euler angles: about z, then x, then y.
fn euler(v: Vec3) -> Quat {
    Quat::from_rotation_y(v.y.to_radians()) * Quat::from_rotation_x(v.x.to_radians()) * Quat::from_rotation_z(v.z.to_radians())
}
fn vec3(v: &Value) -> Vec3 {
    Vec3::from(v.vec3().unwrap_or_default())
}

impl Follow {
    /// What a component says, with the object it moves; `None` for anything else, one that is off, and one that follows nothing
    /// of the avatar.
    fn read(v: &Value, o: usize, rig: &Rig) -> Option<(usize, Self)> {
        let all = |keys: [&str; 3]| keys.iter().all(|k| v.get(k).as_bool().unwrap_or(false));
        let bone = |r: &Value| rig.transforms.get(&id(r)).copied();
        let (target, parent, position, rotation, offset, sources, weight);
        if let Some(kind) = v.get("constraint").as_i64() {
            if v.get("m_Active").as_bool().or(v.get("m_IsContraintActive").as_bool()) != Some(true) {
                return None;
            }
            (target, parent, weight) = (o, kind == i64::from(PARENT), v.get("m_Weight").f32_or(1.));
            position = parent || kind == i64::from(POSITION);
            rotation = parent || kind == i64::from(ROTATION);
            offset = vec3(v.get(if position { "m_TranslationOffset" } else { "m_RotationOffset" }));
            let at = |k: &str, i: usize| v.get(k).items().get(i).map_or(Vec3::ZERO, vec3);
            let list = v.get("m_Sources").items();
            sources = (0..list.len())
                .filter_map(|i| Some((bone(list[i].get("sourceTransform"))?, list[i].get("weight").f32_or(0.), at("m_TranslationOffsets", i), euler(at("m_RotationOffsets", i)))))
                .collect::<Vec<_>>();
            let whole = if position { all(["m_AffectTranslationX", "m_AffectTranslationY", "m_AffectTranslationZ"]) } else { true };
            if !whole {
                return None;
            }
        } else {
            if v.get("GlobalWeight").is_null() || v.get("IsActive").as_bool() != Some(true) || v.get("FreezeToWorld").as_bool() == Some(true) {
                return None;
            }
            let (p, r) = (!v.get("PositionAtRest").is_null(), !v.get("RotationAtRest").is_null());
            // One that aims or looks at something turns where it is.
            if !v.get("AimAxis").is_null() || !v.get("UseUpTransform").is_null() || !(p || r) {
                return None;
            }
            (parent, position, rotation, weight) = (p && r, p, r, v.get("GlobalWeight").f32_or(1.));
            target = if id(v.get("TargetTransform")) == 0 { o } else { bone(v.get("TargetTransform"))? };
            offset = vec3(v.get(if p { "PositionOffset" } else { "RotationOffset" }));
            if p && !all(["AffectsPositionX", "AffectsPositionY", "AffectsPositionZ"]) {
                return None;
            }
            sources = v
                .get("Sources")
                .entries()
                .iter()
                .filter(|(k, _)| k.starts_with("source"))
                .map(|(_, s)| s)
                .chain(v.at(&["Sources", "overflowList"]).items())
                .filter_map(|s| Some((bone(s.get("SourceTransform"))?, s.get("Weight").f32_or(0.), vec3(s.get("ParentPositionOffset")), euler(vec3(s.get("ParentRotationOffset"))))))
                .collect();
        }
        let sources: Vec<_> = sources.into_iter().filter(|s| s.1 > 0.).collect();
        (weight > 0.5 && !sources.is_empty() && target != 0).then_some((target, Self { sources, position, rotation, offset, parent }))
    }

    fn main(&self) -> usize {
        self.sources.iter().max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |s| s.0)
    }

    fn at(&self, world: &[Mat4], turned: &[Quat]) -> (Option<Vec3>, Option<Quat>) {
        let all: f32 = self.sources.iter().map(|s| s.1).sum();
        let (mut at, mut q) = (Vec3::ZERO, Quat::from_xyzw(0., 0., 0., 0.));
        for &(b, w, pos, rot) in &self.sources {
            let of = if self.parent { turned[b] * pos } else { Vec3::ZERO };
            at += (world[b].w_axis.truncate() + of) * (w / all);
            let r = turned[b] * if self.parent { rot } else { Quat::IDENTITY };
            q = if q.dot(r) < 0. { q + r * -w } else { q + r * w };
        }
        let q = if q.length_squared() > 1e-10 { q.normalize() } else { Quat::IDENTITY };
        if self.parent { (Some(at), Some(q)) } else { (self.position.then_some(at + self.offset), self.rotation.then(|| q * euler(self.offset))) }
    }
}

/// Hangs what follows the body from what it follows. A bone of the figure itself is never moved, nor anything that goes with
/// the same part of the body already.
pub(super) fn read(c: &mut Character, rig: &mut Rig, components: &[Component]) {
    let mut rest = 0;
    let mut found = vec![];
    for &(_, o, enabled, v) in components {
        let constraint = !v.get("constraint").is_null() || !v.get("GlobalWeight").is_null();
        if !constraint {
            continue;
        }
        match Follow::read(v, o, rig).filter(|_| enabled) {
            Some(f) => found.push(f),
            None => rest += 1,
        }
    }
    let s = &c.skeleton;
    let human: Vec<usize> = c.humanoid.iter().map(|h| h.1).collect();
    let part = |rig: &Rig, i: usize| rig.chain(s, i).into_iter().find(|b| human.contains(b));
    // A parent constraint says it all; the others only when nothing else hangs it.
    found.sort_by_key(|(_, f)| !f.parent);
    for (i, f) in found {
        let to = f.main();
        let body = human.iter().any(|&h| s.under(h, i));
        if body || rig.target[i] != i || rig.hung.contains_key(&i) || rig.chain(s, to).contains(&i) {
            rest += 1;
            continue;
        }
        // (An ear is not a part of the figure, and what follows it does more than go with the head.)
        if part(rig, i) == part(rig, to) && !f.parent && (human.contains(&to) || rig.chain(s, i).contains(&to)) {
            rest += 1;
            continue;
        }
        // Turned with something it does not lie on, it stays where it is.
        if !f.position && s.world_pos(i).distance(s.world_pos(to)) > 0.02 {
            rest += 1;
            continue;
        }
        rig.hung.insert(i, to);
        rig.places.push((i, Place::Follow(f)));
    }
    if rest > 0 {
        c.left_out.push(format!("{rest} constraints are shown as they rest"));
    }
}

/// Where every bone is once the ones with a place of their own are there: its world transform.
pub(super) fn placed(s: &Skeleton, places: &[(usize, Place)]) -> Vec<Mat4> {
    let (mut world, mut turned) = (s.world.clone(), s.world_rot.clone());
    let size = |m: &Mat4| Vec3::new(m.x_axis.length(), m.y_axis.length(), m.z_axis.length());
    let sized: HashMap<usize, (usize, f32)> = places.iter().filter_map(|(i, p)| if let Place::On { bone, how } = p { Some((*i, (*bone, how.scale?))) } else { None }).collect();
    if places.is_empty() {
        return world;
    }
    // One may follow another: a few times over is enough for any chain people make.
    for _ in 0..4 {
        let mut own: HashMap<usize, (Option<Vec3>, Option<Quat>)> = HashMap::new();
        for (i, place) in places {
            own.insert(
                *i,
                match place {
                    Place::On { bone, how } => (how.position.then(|| world[*bone].w_axis.truncate()), how.rotation.then(|| turned[*bone])),
                    Place::Follow(f) => f.at(&world, &turned),
                },
            );
        }
        for i in 1..s.len() {
            let p = s.parents[i] as usize;
            let (w, q) = (world[p] * s.local(i), (turned[p] * s.local_rot[i]).normalize());
            let Some((at, turn)) = own.get(&i) else {
                (world[i], turned[i]) = (w, q);
                continue;
            };
            let grown = sized.get(&i).map(|(bone, times)| size(&world[*bone]) * *times / size(&w)).filter(|g| g.is_finite() && g.min_element() > 0.);
            let w = grown.map_or(w, |g| w * Mat4::from_scale(g));
            let from = w.w_axis.truncate();
            let (at, turn) = (at.unwrap_or(from), turn.unwrap_or(q));
            // Moved whole, with the size it has.
            world[i] = Mat4::from_rotation_translation(turn * q.inverse(), at) * Mat4::from_translation(-from) * w;
            turned[i] = turn;
        }
    }
    world
}
