use super::*;
use orbiters_character::physdata::{ColliderSettings, Curve, Key, PhysBoneSettings};

fn f(v: &Value, k: &str) -> f32 {
    v.get(k).f32_or(0.)
}
fn i(v: &Value, k: &str) -> i32 {
    v.get(k).as_i64().unwrap_or_default() as i32
}
fn b(v: &Value, k: &str) -> bool {
    v.get(k).as_bool().unwrap_or(false)
}
fn vec3(v: &Value) -> Vec3 {
    Vec3::from(v.vec3().unwrap_or_default())
}
fn quat(v: &Value) -> Quat {
    rotation(v.quat().unwrap_or_default())
}
fn curve(v: &Value, k: &str) -> Curve {
    Curve {
        keys: v
            .at(&[k, "m_Curve"])
            .items()
            .iter()
            .map(|x| Key {
                time: f(x, "time"),
                value: f(x, "value"),
                in_slope: x.get("inSlope").f32_or(f32::INFINITY),
                out_slope: x.get("outSlope").f32_or(f32::INFINITY),
                weighted_mode: i(x, "weightedMode"),
                in_weight: f(x, "inWeight"),
                out_weight: f(x, "outWeight"),
            })
            .collect(),
    }
}

pub(super) fn read(c: &mut Character, rig: &Rig, components: &[Component], d: &Value) {
    c.view_position = vec3(d.get("ViewPosition"));
    let e = d.get("customEyeLookSettings");
    if b(d, "enableEyeLook") {
        let pair = |k: &str| (quat(e.at(&[k, "left"])), quat(e.at(&[k, "right"])));
        c.eye_look = Some(EyeLook {
            left_eye: rig.transforms.get(&id(e.get("leftEye"))).copied(),
            right_eye: rig.transforms.get(&id(e.get("rightEye"))).copied(),
            straight: pair("eyesLookingStraight"),
            up: pair("eyesLookingUp"),
            down: pair("eyesLookingDown"),
            left: pair("eyesLookingLeft"),
            right: pair("eyesLookingRight"),
        });
    }
    let root = |v: &Value, o| rig.transforms.get(&id(v.get("rootTransform"))).copied().unwrap_or(o);
    let mut collider_of = HashMap::new();
    for &(key, o, enabled, v) in components {
        if enabled {
            if let Some(marker) = v.get("buildTool").as_str() {
                let name = if marker == "mcbInstanceId:" { "MyCustomBase" } else { "My Avatar" };
                c.left_out.push(format!("{name} uses the saved meshes and materials only. Upload-time changes are not applied."));
            }
        }
        if !v.get("GlobalWeight").is_null() || !v.get("FreezeToWorld").is_null() || !v.get("TargetTransform").is_null() {
            c.left_out.push(format!("VRChat constraint on {}", c.skeleton.names[o]));
        }
        if v.get("bonesAsSpheres").is_null() {
            continue;
        }
        collider_of.insert(key, c.colliders.len());
        c.colliders.push(ColliderSettings {
            object: c.skeleton.names[o].clone(),
            enabled,
            shape_type: i(v, "shapeType"),
            inside_bounds: b(v, "insideBounds"),
            radius: f(v, "radius"),
            height: f(v, "height"),
            position: vec3(v.get("position")),
            rotation: quat(v.get("rotation")),
            bones_as_spheres: b(v, "bonesAsSpheres"),
            root: root(v, o),
        });
    }
    for &(_, o, enabled, v) in components {
        if v.get("integrationType").is_null() {
            continue;
        }
        c.phys_bones.push(PhysBoneSettings {
            object: c.skeleton.names[o].clone(),
            enabled,
            version: i(v, "version"),
            integration_type: i(v, "integrationType"),
            root: root(v, o),
            ignore: v.get("ignoreTransforms").items().iter().filter_map(|x| rig.transforms.get(&id(x)).copied()).collect(),
            ignore_other_phys_bones: b(v, "ignoreOtherPhysBones"),
            endpoint_position: vec3(v.get("endpointPosition")),
            multi_child_type: i(v, "multiChildType"),
            pull: f(v, "pull"),
            pull_curve: curve(v, "pullCurve"),
            spring: f(v, "spring"),
            spring_curve: curve(v, "springCurve"),
            stiffness: f(v, "stiffness"),
            stiffness_curve: curve(v, "stiffnessCurve"),
            gravity: f(v, "gravity"),
            gravity_curve: curve(v, "gravityCurve"),
            gravity_falloff: f(v, "gravityFalloff"),
            gravity_falloff_curve: curve(v, "gravityFalloffCurve"),
            immobile_type: i(v, "immobileType"),
            immobile: f(v, "immobile"),
            immobile_curve: curve(v, "immobileCurve"),
            allow_collision: i(v, "allowCollision"),
            radius: f(v, "radius"),
            radius_curve: curve(v, "radiusCurve"),
            colliders: v.get("colliders").items().iter().filter_map(|x| collider_of.get(&id(x)).copied()).collect(),
            limit_type: i(v, "limitType"),
            max_angle_x: f(v, "maxAngleX"),
            max_angle_x_curve: curve(v, "maxAngleXCurve"),
            max_angle_z: f(v, "maxAngleZ"),
            max_angle_z_curve: curve(v, "maxAngleZCurve"),
            limit_rotation: vec3(v.get("limitRotation")),
            limit_rotation_x_curve: curve(v, "limitRotationXCurve"),
            limit_rotation_y_curve: curve(v, "limitRotationYCurve"),
            limit_rotation_z_curve: curve(v, "limitRotationZCurve"),
            allow_grabbing: i(v, "allowGrabbing"),
            allow_posing: i(v, "allowPosing"),
            snap_to_hand: b(v, "snapToHand"),
            grab_movement: f(v, "grabMovement"),
            max_stretch: f(v, "maxStretch"),
            max_stretch_curve: curve(v, "maxStretchCurve"),
            max_squish: f(v, "maxSquish"),
            max_squish_curve: curve(v, "maxSquishCurve"),
            stretch_motion: f(v, "stretchMotion"),
            stretch_motion_curve: curve(v, "stretchMotionCurve"),
            is_animated: b(v, "isAnimated"),
            reset_when_disabled: b(v, "resetWhenDisabled"),
            parameter: v.get("parameter").as_str().unwrap_or("").to_string(),
        });
    }
    c.phys_bones.sort_by_key(|p| p.root);
}
