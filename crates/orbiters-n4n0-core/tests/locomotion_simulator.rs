//! Unity Animator-level simulator tests for kit-free OSC locomotion pose carry.
//!
//! Loads the real state-machine graphs extracted from the prefab `.unitypackage`
//! controllers (`tests/fixtures/locomotion-controllers.json`), steps every layer
//! at 60 fps (`16 ms` ticks) honoring `m_EntryTransitions`, `m_AnyStateTransitions`,
//! `m_Transitions`, `m_StateMachineTransitions`, `m_HasExitTime` / `m_ExitTime`,
//! clip durations & speeds, and `VRCAvatarParameterDriver` behaviours on both states
//! AND sub-state machines (write-defaults-independent parameter/state logic only;
//! no animation clips, no real folders, no network).

use orbiters_core::osc::OscValue;
use orbiters_n4n0_core::locomotion::{
    AvatarParamSchema, AvatarSchema, CarryAction, CarryReport, Catalog, DriverOutcome, ExactOrigin, Facing,
    NeutralPose, ParamType, PoseCarryMachine, PoseDef, PoseKind, PosePlayback, PosePlan,
    PoseSelector, PostureSlot, SystemDef, TraceEvent,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

const FIXTURE_JSON: &str = include_str!("fixtures/locomotion-controllers.json");

#[derive(Deserialize)]
struct FixtureRoot {
    systems: BTreeMap<String, FixtureSystem>,
}

#[derive(Deserialize)]
struct FixtureSystem {
    expression_parameters: Vec<FixtureExprParam>,
    #[serde(default)]
    inherits_layers: Option<String>,
    animator_parameters: Vec<FixtureAnimParam>,
    layers: Vec<FixtureLayer>,
}

#[derive(Deserialize)]
struct FixtureExprParam {
    name: String,
    param_type: String,
    default: serde_json::Value,
}

#[derive(Deserialize)]
struct FixtureAnimParam {
    name: String,
    param_type: String,
    default: serde_json::Value,
}

#[derive(Deserialize, Clone)]
struct FixtureLayer {
    name: String,
    root_sm: usize,
    sms: Vec<FixtureSm>,
    states: Vec<FixtureState>,
}

#[derive(Deserialize, Clone)]
struct FixtureSm {
    #[allow(dead_code)]
    name: String,
    default_state: Option<usize>,
    #[serde(default)]
    parent: Option<usize>,
    #[serde(default)]
    entry: Vec<FixtureTrans>,
    #[serde(default)]
    any: Vec<FixtureTrans>,
    #[serde(default)]
    sm_exit: BTreeMap<String, Vec<FixtureTrans>>,
    #[serde(default)]
    drivers: Vec<FixtureDriver>,
    #[serde(default)]
    disable_loco: Option<bool>,
}

#[derive(Deserialize, Clone)]
struct FixtureState {
    name: String,
    sm: usize,
    #[serde(default = "one_f32")]
    speed: f32,
    #[serde(default = "default_clip_s")]
    clip_s: f32,
    #[serde(default)]
    trans: Vec<FixtureTrans>,
    #[serde(default)]
    drivers: Vec<FixtureDriver>,
    #[serde(default)]
    disable_loco: Option<bool>,
}

fn one_f32() -> f32 {
    1.0
}
fn default_clip_s() -> f32 {
    0.01667
}

#[derive(Deserialize, Clone)]
struct FixtureTrans {
    #[serde(default)]
    conds: Vec<FixtureCond>,
    #[serde(default)]
    dst_state: Option<usize>,
    #[serde(default)]
    dst_sm: Option<usize>,
    #[serde(default)]
    is_exit: bool,
    #[serde(default)]
    has_exit_time: bool,
    #[serde(default)]
    exit_time: f32,
    #[serde(default)]
    can_self: Option<bool>,
}

#[derive(Deserialize, Clone)]
struct FixtureCond {
    mode: String,
    param: String,
    #[serde(default)]
    threshold: f32,
}

#[derive(Deserialize, Clone)]
struct FixtureDriver {
    op: String,
    param: String,
    #[serde(default)]
    value: f32,
    #[serde(default)]
    source: String,
    #[serde(default)]
    min: f32,
    #[serde(default)]
    max: f32,
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Bool(bool),
    Int(i32),
    Float(f32),
}

impl Val {
    fn from_json(param_type: &str, v: &serde_json::Value) -> Self {
        match param_type {
            "bool" => Self::Bool(v.as_bool().unwrap_or_else(|| v.as_f64().unwrap_or(0.0) != 0.0)),
            "int" => Self::Int(v.as_i64().unwrap_or_else(|| v.as_f64().unwrap_or(0.0) as i64) as i32),
            _ => Self::Float(v.as_f64().unwrap_or(0.0) as f32),
        }
    }

    fn as_f32(&self) -> f32 {
        match self {
            Val::Bool(b) => if *b { 1.0 } else { 0.0 },
            Val::Int(i) => *i as f32,
            Val::Float(f) => *f,
        }
    }

    fn as_bool(&self) -> bool {
        match self {
            Val::Bool(b) => *b,
            Val::Int(i) => *i != 0,
            Val::Float(f) => *f > 0.5,
        }
    }

    fn to_osc(&self) -> OscValue {
        match self {
            Val::Bool(b) => OscValue::Bool(*b),
            Val::Int(i) => OscValue::Int(*i),
            Val::Float(f) => OscValue::Float(*f),
        }
    }

    fn assign_f32(&mut self, v: f32) -> bool {
        match self {
            Val::Bool(b) => {
                let nb = v != 0.0;
                let c = *b != nb;
                *b = nb;
                c
            }
            Val::Int(i) => {
                let ni = v.round() as i32;
                let c = *i != ni;
                *i = ni;
                c
            }
            Val::Float(f) => {
                let c = (*f - v).abs() > 1e-5;
                *f = v;
                c
            }
        }
    }

    fn assign_osc(&mut self, v: &OscValue) -> bool {
        match v {
            OscValue::Bool(b) => self.assign_f32(if *b { 1.0 } else { 0.0 }),
            OscValue::Int(i) => self.assign_f32(*i as f32),
            OscValue::Float(f) => self.assign_f32(*f),
            _ => false,
        }
    }
}

#[derive(Clone)]
struct LayerRuntime {
    layer: FixtureLayer,
    state: usize,
    state_time: f32,
    visited: Vec<String>,
}

struct AnimatorSim {
    params: BTreeMap<String, Val>,
    expr_params: BTreeSet<String>,
    /// Expression-parameter types as exposed by VRChat OSC (`VRCExpressionParameters.asset`),
    /// which may be `Int`/`Bool` even when the AnimatorController BlendTree declares them `Float`.
    expr_param_types: BTreeMap<String, ParamType>,
    /// Maps external OSC parameter name -> internal animator parameter name (for Go/VRCEmote, VF1_*).
    osc_to_anim: BTreeMap<String, String>,
    anim_to_osc: BTreeMap<String, String>,
    layers: Vec<LayerRuntime>,
    locomotion_disabled: bool,
    pending_echoes: Vec<(String, OscValue)>,
}

impl AnimatorSim {
    fn load(root: &FixtureRoot, system_id: &str, vr_mode: bool, eye_height_m: f32) -> Self {
        Self::load_with_remap(root, system_id, vr_mode, eye_height_m, BTreeMap::new())
    }

    fn load_with_remap(
        root: &FixtureRoot,
        system_id: &str,
        vr_mode: bool,
        eye_height_m: f32,
        anim_to_osc_override: BTreeMap<String, String>,
    ) -> Self {
        let spec = root
            .systems
            .get(system_id)
            .unwrap_or_else(|| panic!("missing fixture system {system_id}"));
        let mut params = BTreeMap::new();
        let mut layers_spec = Vec::new();
        if let Some(parent_id) = &spec.inherits_layers {
            let parent = root.systems.get(parent_id).unwrap();
            for p in &parent.animator_parameters {
                params.insert(p.name.clone(), Val::from_json(&p.param_type, &p.default));
            }
            layers_spec.extend(parent.layers.clone());
        }
        for p in &spec.animator_parameters {
            params
                .entry(p.name.clone())
                .or_insert_with(|| Val::from_json(&p.param_type, &p.default));
        }
        let mut expr_params = BTreeSet::new();
        let mut expr_param_types = BTreeMap::new();
        for p in &spec.expression_parameters {
            expr_params.insert(p.name.clone());
            let pt = match p.param_type.as_str() {
                "bool" => ParamType::Bool,
                "int" => ParamType::Int,
                _ => ParamType::Float,
            };
            expr_param_types.insert(p.name.clone(), pt);
            params
                .entry(p.name.clone())
                .or_insert_with(|| Val::from_json(&p.param_type, &p.default));
            // Apply VRCExpressionParameters defaults (which override AnimatorController defaults in VRChat).
            if let Some(slot) = params.get_mut(&p.name) {
                let d = Val::from_json(&p.param_type, &p.default);
                slot.assign_f32(d.as_f32());
            }
        }
        layers_spec.extend(spec.layers.clone());

        // Standard VRChat built-in local avatar parameters.
        let builtins: [(&str, Val); 16] = [
            ("IsLocal", Val::Bool(true)),
            ("TrackingType", Val::Int(3)),
            ("VRMode", Val::Int(if vr_mode { 1 } else { 0 })),
            ("Grounded", Val::Bool(true)),
            ("Upright", Val::Float(1.0)),
            ("VelocityMagnitude", Val::Float(0.0)),
            ("VelocityX", Val::Float(0.0)),
            ("VelocityY", Val::Float(0.0)),
            ("VelocityZ", Val::Float(0.0)),
            ("Seated", Val::Bool(false)),
            ("AFK", Val::Bool(false)),
            ("InStation", Val::Bool(false)),
            ("EyeHeightAsMeters", Val::Float(eye_height_m)),
            ("ScaleFactor", Val::Float(1.0)),
            ("ScaleFactorInverse", Val::Float(1.0)),
            ("EyeHeightAsPercent", Val::Float(0.5)),
        ];
        for (k, v) in builtins {
            if let Some(existing) = params.get_mut(k) {
                existing.assign_f32(v.as_f32());
            } else {
                params.insert(k.to_string(), v);
            }
        }

        let mut osc_to_anim = BTreeMap::new();
        let mut anim_to_osc = BTreeMap::new();
        for ep in &expr_params {
            let ext = anim_to_osc_override.get(ep).cloned().unwrap_or_else(|| ep.clone());
            osc_to_anim.insert(ext.clone(), ep.clone());
            anim_to_osc.insert(ep.clone(), ext);
        }

        let mut sim = Self {
            params,
            expr_params,
            expr_param_types,
            osc_to_anim,
            anim_to_osc,
            layers: Vec::new(),
            locomotion_disabled: false,
            pending_echoes: Vec::new(),
        };

        // Enter root state machine of each layer.
        for layer in layers_spec {
            let mut rt = LayerRuntime { layer, state: 0, state_time: 0.0, visited: Vec::new() };
            let target = sim.resolve_sm_entry(&rt.layer, rt.layer.root_sm, 0);
            let ancestors = sm_chain(&rt.layer, rt.layer.states[target].sm);
            for sm_idx in ancestors {
                sim.fire_sm_behaviours(&rt.layer.sms[sm_idx]);
            }
            rt.state = target;
            rt.visited.push(rt.layer.states[target].name.clone());
            sim.fire_state_behaviours(&rt.layer.states[target]);
            sim.layers.push(rt);
        }
        sim
    }

    fn osc_schema(&self) -> AvatarSchema {
        let mut schema = AvatarSchema::new();
        for (ext, anim) in &self.osc_to_anim {
            let param_type = self
                .expr_param_types
                .get(anim)
                .copied()
                .or_else(|| {
                    self.params.get(anim).map(|v| match v {
                        Val::Bool(_) => ParamType::Bool,
                        Val::Int(_) => ParamType::Int,
                        Val::Float(_) => ParamType::Float,
                    })
                });
            if let Some(param_type) = param_type {
                schema.insert(AvatarParamSchema {
                    name: ext.clone(),
                    param_type,
                    writable: true,
                    readable: true,
                });
            }
        }
        schema
    }

    fn expr_val_to_osc(&self, anim: &str, v: &Val) -> OscValue {
        match self.expr_param_types.get(anim) {
            Some(ParamType::Bool) => OscValue::Bool(v.as_bool()),
            Some(ParamType::Int) => OscValue::Int(v.as_f32().round() as i32),
            Some(ParamType::Float) => OscValue::Float(v.as_f32()),
            None => v.to_osc(),
        }
    }

    fn osc_values(&self) -> BTreeMap<String, OscValue> {
        let mut out = BTreeMap::new();
        for (ext, anim) in &self.osc_to_anim {
            if let Some(v) = self.params.get(anim) {
                out.insert(ext.clone(), self.expr_val_to_osc(anim, v));
            }
        }
        for builtin in ["VRMode", "Upright", "Grounded", "Seated", "AFK", "TrackingType", "EyeHeightAsMeters"] {
            if let Some(v) = self.params.get(builtin) {
                out.insert(builtin.to_string(), v.to_osc());
            }
        }
        out
    }

    /// Receives an OSC input from Orbiters (only writes expression parameters exposed by the avatar!).
    fn receive_osc(&mut self, ext_param: &str, value: &OscValue) -> bool {
        let Some(anim_name) = self.osc_to_anim.get(ext_param).cloned() else {
            return false;
        };
        let Some(slot) = self.params.get_mut(&anim_name) else {
            return false;
        };
        let changed = slot.assign_osc(value);
        // VRChat sends a parameter's value over OSC "as it changes" (docs.vrchat.com, OSC Avatar Parameters): a write
        // that leaves the value as it was is not sent back.
        if changed {
            let cloned = slot.clone();
            let echoed = self.expr_val_to_osc(&anim_name, &cloned);
            self.pending_echoes.push((ext_param.to_string(), echoed));
        }
        changed
    }

    /// Lists an animator parameter among the avatar's OSC parameters (as VRCFury or an older GoGo Loco install lists
    /// `Go/Pose`: 173 of 184 GoGo Loco OSC config files on this computer do), so its changes are sent.
    fn expose(&mut self, anim: &str, param_type: ParamType) {
        self.expr_params.insert(anim.to_string());
        self.expr_param_types.insert(anim.to_string(), param_type);
        self.osc_to_anim.insert(anim.to_string(), anim.to_string());
        self.anim_to_osc.insert(anim.to_string(), anim.to_string());
    }

    fn set_builtin(&mut self, name: &str, val: Val) {
        if let Some(slot) = self.params.get_mut(name) {
            slot.assign_f32(val.as_f32());
        } else {
            self.params.insert(name.to_string(), val);
        }
    }

    fn param_f32(&self, name: &str) -> f32 {
        self.params.get(name).map_or(0.0, Val::as_f32)
    }

    fn param_bool(&self, name: &str) -> bool {
        self.params.get(name).is_some_and(Val::as_bool)
    }

    fn param_i32(&self, name: &str) -> i32 {
        match self.params.get(name) {
            Some(Val::Int(i)) => *i,
            Some(Val::Float(f)) => f.round() as i32,
            Some(Val::Bool(b)) => i32::from(*b),
            None => 0,
        }
    }

    fn layer_state_name(&self, layer_name: &str) -> &str {
        let rt = self
            .layers
            .iter()
            .find(|l| l.layer.name == layer_name)
            .unwrap_or_else(|| panic!("no layer {layer_name}"));
        &rt.layer.states[rt.state].name
    }

    fn layer_visited(&self, layer_name: &str, state_name: &str) -> bool {
        self.layers
            .iter()
            .find(|l| l.layer.name == layer_name)
            .is_some_and(|l| l.visited.iter().any(|s| s == state_name))
    }

    fn drain_echoes(&mut self) -> Vec<(String, OscValue)> {
        std::mem::take(&mut self.pending_echoes)
    }

    fn cond_ok(&self, c: &FixtureCond) -> bool {
        let val = self.params.get(&c.param);
        match c.mode.as_str() {
            "if" => val.is_some_and(Val::as_bool),
            "if_not" => !val.is_some_and(Val::as_bool),
            "greater" => val.map_or(0.0, Val::as_f32) > c.threshold,
            "less" => val.map_or(0.0, Val::as_f32) < c.threshold,
            "equals" => (val.map_or(0.0, Val::as_f32) - c.threshold).abs() < 1e-4,
            "not_equal" => (val.map_or(0.0, Val::as_f32) - c.threshold).abs() >= 1e-4,
            _ => false,
        }
    }

    fn conds_ok(&self, conds: &[FixtureCond]) -> bool {
        conds.iter().all(|c| self.cond_ok(c))
    }

    fn apply_drivers(&mut self, drivers: &[FixtureDriver]) {
        for d in drivers {
            let new_val = match d.op.as_str() {
                "set" => d.value,
                "add" => self.param_f32(&d.param) + d.value,
                "copy" => self.param_f32(&d.source),
                "random" => (d.min + d.max) * 0.5,
                _ => continue,
            };
            let changed = if let Some(slot) = self.params.get_mut(&d.param) {
                slot.assign_f32(new_val)
            } else {
                self.params.insert(d.param.clone(), Val::Float(new_val));
                true
            };
            if changed && self.expr_params.contains(&d.param) {
                if let (Some(ext), Some(val)) = (self.anim_to_osc.get(&d.param).cloned(), self.params.get(&d.param).cloned()) {
                    let osc = self.expr_val_to_osc(&d.param, &val);
                    self.pending_echoes.push((ext, osc));
                }
            }
        }
    }

    fn fire_sm_behaviours(&mut self, sm: &FixtureSm) {
        if let Some(dis) = sm.disable_loco {
            self.locomotion_disabled = dis;
        }
        if !sm.drivers.is_empty() {
            let drv = sm.drivers.clone();
            self.apply_drivers(&drv);
        }
    }

    fn fire_state_behaviours(&mut self, st: &FixtureState) {
        if let Some(dis) = st.disable_loco {
            self.locomotion_disabled = dis;
        }
        if !st.drivers.is_empty() {
            let drv = st.drivers.clone();
            self.apply_drivers(&drv);
        }
    }

    fn resolve_sm_entry(&self, layer: &FixtureLayer, sm_idx: usize, depth: usize) -> usize {
        if depth > 16 {
            return layer.sms[sm_idx].default_state.unwrap_or(0);
        }
        let sm = &layer.sms[sm_idx];
        for tr in &sm.entry {
            if self.conds_ok(&tr.conds) {
                if let Some(s) = tr.dst_state {
                    return s;
                }
                if let Some(sub) = tr.dst_sm {
                    return self.resolve_sm_entry(layer, sub, depth + 1);
                }
            }
        }
        sm.default_state.unwrap_or(0)
    }

    fn resolve_exit(&self, layer: &FixtureLayer, from_sm: usize, depth: usize) -> usize {
        if depth > 16 {
            return self.resolve_sm_entry(layer, layer.root_sm, depth + 1);
        }
        let Some(parent_idx) = layer.sms[from_sm].parent else {
            return self.resolve_sm_entry(layer, layer.root_sm, depth + 1);
        };
        let parent = &layer.sms[parent_idx];
        if let Some(trs) = parent.sm_exit.get(&from_sm.to_string()) {
            for tr in trs {
                if self.conds_ok(&tr.conds) {
                    if let Some(s) = tr.dst_state {
                        return s;
                    }
                    if let Some(sub) = tr.dst_sm {
                        return self.resolve_sm_entry(layer, sub, depth + 1);
                    }
                    if tr.is_exit {
                        return self.resolve_exit(layer, parent_idx, depth + 1);
                    }
                }
            }
        }
        self.resolve_sm_entry(layer, parent_idx, depth + 1)
    }

    fn step(&mut self, dt_s: f32) {
        for layer_idx in 0..self.layers.len() {
            self.layers[layer_idx].state_time += dt_s;
            for _ in 0..8 {
                let cur_state_idx = self.layers[layer_idx].state;
                let state_time = self.layers[layer_idx].state_time;
                let (cur_sm, speed, clip_s, any_trs, state_trs) = {
                    let rt = &self.layers[layer_idx];
                    let st = &rt.layer.states[cur_state_idx];
                    (
                        st.sm,
                        st.speed,
                        st.clip_s.max(1e-4),
                        rt.layer.sms[rt.layer.root_sm].any.clone(),
                        st.trans.clone(),
                    )
                };
                let norm_time = (state_time * speed) / clip_s;

                let mut chosen: Option<usize> = None;

                for tr in &any_trs {
                    if !self.conds_ok(&tr.conds) {
                        continue;
                    }
                    let dst = if let Some(s) = tr.dst_state {
                        s
                    } else if let Some(sub) = tr.dst_sm {
                        self.resolve_sm_entry(&self.layers[layer_idx].layer, sub, 0)
                    } else {
                        continue;
                    };
                    if tr.can_self == Some(false) && dst == cur_state_idx {
                        continue;
                    }
                    chosen = Some(dst);
                    break;
                }

                if chosen.is_none() {
                    for tr in &state_trs {
                        if tr.has_exit_time {
                            // Unity Mecanim: `m_HasExitTime: 1` with `m_ExitTime: 0` waits for one full clip
                            // cycle (`norm_time >= 1.0`, paced by `m_Speed`).
                            let req = if tr.exit_time <= 0.0 { 1.0 } else { tr.exit_time };
                            if norm_time + 1e-4 < req {
                                continue;
                            }
                        }
                        if !self.conds_ok(&tr.conds) {
                            continue;
                        }
                        let dst = if let Some(s) = tr.dst_state {
                            s
                        } else if let Some(sub) = tr.dst_sm {
                            self.resolve_sm_entry(&self.layers[layer_idx].layer, sub, 0)
                        } else if tr.is_exit {
                            self.resolve_exit(&self.layers[layer_idx].layer, cur_sm, 0)
                        } else {
                            continue;
                        };
                        if tr.can_self == Some(false) && dst == cur_state_idx {
                            continue;
                        }
                        chosen = Some(dst);
                        break;
                    }
                }

                let Some(next_state) = chosen else {
                    break;
                };

                let old_ancestors = sm_chain(&self.layers[layer_idx].layer, cur_sm);
                let new_sm = self.layers[layer_idx].layer.states[next_state].sm;
                let new_ancestors = sm_chain(&self.layers[layer_idx].layer, new_sm);
                let newly_entered_sms: Vec<FixtureSm> = new_ancestors
                    .into_iter()
                    .filter(|sm_id| !old_ancestors.contains(sm_id))
                    .map(|sm_id| self.layers[layer_idx].layer.sms[sm_id].clone())
                    .collect();
                let next_st_clone = self.layers[layer_idx].layer.states[next_state].clone();

                self.layers[layer_idx].state = next_state;
                self.layers[layer_idx].state_time = 0.0;
                self.layers[layer_idx].visited.push(next_st_clone.name.clone());

                for sm in &newly_entered_sms {
                    self.fire_sm_behaviours(sm);
                }
                self.fire_state_behaviours(&next_st_clone);
            }
        }
    }

    fn advance_ms(&mut self, ms: u64) {
        let mut left = ms;
        while left > 0 {
            let step = left.min(16);
            self.step(step as f32 / 1000.0);
            left -= step;
        }
    }
}

fn sm_chain(layer: &FixtureLayer, sm_idx: usize) -> Vec<usize> {
    let mut chain = Vec::new();
    let mut cur = Some(sm_idx);
    while let Some(id) = cur {
        chain.push(id);
        cur = layer.sms[id].parent;
    }
    chain.reverse();
    chain
}

fn run_driver_on_sim(sim: &mut AnimatorSim, plan: &PosePlan, max_ms: u64) -> Option<DriverOutcome> {
    let mut pb = PosePlayback::default();
    let mut now = Instant::now();
    let init = sim.osc_values();
    pb.start_with_values(plan, &init, now);
    let mut outcome = None;
    let mut elapsed = 0u64;
    while elapsed < max_ms {
        let tick = pb.step_with_events(now);
        for msg in tick.messages {
            sim.receive_osc(&msg.param, &msg.value);
        }
        if let Some(o) = tick.outcome {
            outcome = Some(o);
            break;
        }
        sim.step(0.016);
        now += Duration::from_millis(16);
        elapsed += 16;
        for (p, v) in sim.drain_echoes() {
            pb.observe_at(&p, &v, now);
        }
        if !pb.is_active() {
            break;
        }
    }
    sim.advance_ms(450);
    outcome
}

fn fixture() -> FixtureRoot {
    serde_json::from_str(FIXTURE_JSON).expect("valid locomotion-controllers.json")
}

fn fixture_id_for(catalog_sys_id: &str) -> &'static str {
    match catalog_sys_id {
        "gogoloco_1_8_6" => "gogoloco_1_8_6",
        "gogoloco_1_8_6_beyond" => "gogoloco_1_8_6_beyond",
        "gogoloco_1_8_3" | "gogoloco_broke" => "gogoloco_1_8_3",
        "locofix_v7" => "locofix_v7",
        "locofix_v6" => "locofix_v6",
        "nirvash_laydown_v10" => "nirvash_laydown_v10",
        other => panic!("unexpected system id {other}"),
    }
}

fn active_gogo_pose_state(sim: &AnimatorSim) -> bool {
    let name = sim.layer_state_name("Poses");
    sim.param_bool("Go/Pose")
        && name != "Wait"
        && name != "Avatar 3D Thumbnail"
        && !name.contains("Init")
        && name != "Reset Pose"
}

fn gogo_sim_for(
    root: &FixtureRoot,
    sys_id: &str,
    vr_mode: bool,
    remap: BTreeMap<String, String>,
) -> AnimatorSim {
    let mut sim = AnimatorSim::load_with_remap(root, fixture_id_for(sys_id), vr_mode, 1.5, remap);
    sim.advance_ms(400);
    sim.drain_echoes();
    sim
}

fn emote_info(pose: &PoseDef) -> Option<(i32, Option<f32>, Option<f32>)> {
    match &pose.selector {
        PoseSelector::Emote { value, default_float, default_radial, .. } => {
            Some((*value, *default_float, *default_radial))
        }
        _ => None,
    }
}

fn emote_code(pose: &PoseDef) -> Option<i32> {
    emote_info(pose).map(|(v, _, _)| v)
}

fn int_toggle_code(pose: &PoseDef) -> Option<i32> {
    match &pose.selector {
        PoseSelector::IntToggle { value, .. } => Some(*value),
        _ => None,
    }
}

/// These controller tests drive every individual control on the same known fixture, including
/// extension slots. On a switch between two user avatars those slots have no common definition.
fn fixture_with_known_slots() -> Catalog {
    let mut catalog = Catalog::shipped().clone();
    for system in &mut catalog.systems {
        for pose in &mut system.poses {
            pose.custom_slot = false;
        }
    }
    catalog
}

#[test]
fn simulator_every_gogoloco_1_8_6_pose_succeeds_across_vrcemote_aliases() {
    let root = fixture();
    let catalog = fixture_with_known_slots();
    let sys = Catalog::shipped().system("gogoloco_1_8_6").unwrap();

    let variants: [(&str, BTreeMap<String, String>); 3] = [
        ("VRCEmote", BTreeMap::new()),
        (
            "Go/VRCEmote",
            BTreeMap::from([("VRCEmote".to_string(), "Go/VRCEmote".to_string())]),
        ),
        (
            "VF1_VRCEmote",
            BTreeMap::from([("VRCEmote".to_string(), "VF1_VRCEmote".to_string())]),
        ),
    ];

    let pose_defs: Vec<_> = sys.poses.iter().filter(|p| emote_code(p).is_some()).collect();
    assert!(pose_defs.len() >= 35, "expected full GoGo 1.8.6 pose table, got {}", pose_defs.len());

    for (variant_label, remap) in &variants {
        let slice: Vec<_> = if *variant_label == "VRCEmote" {
            pose_defs.clone()
        } else {
            pose_defs.iter().step_by(4).copied().collect()
        };
        for pose in slice {
            let (emote, default_float, default_radial) = emote_info(pose).unwrap();
            let mut sim = gogo_sim_for(&root, "gogoloco_1_8_6", false, remap.clone());
            let schema = sim.osc_schema();
            let detected = catalog.detect_all(&schema);
            assert_eq!(detected.first().map(|d| d.id.as_str()), Some("gogoloco_1_8_6"), "variant={variant_label}");
            let det = &detected[0];
            assert_eq!(det.resolve("VRCEmote"), *variant_label);

            let custom_radial = default_radial.map(|d| if (d - 0.85).abs() > 0.1 { 0.85 } else { 0.25 });
            let neutral = NeutralPose {
                kind: pose.kind,
                variant: pose.variant.clone(),
                facing: pose.facing,
                mirrored: false,
                height_offset_m: 1.6,
                height_custom: true,
                stationary: true,
                no_locomotion: false,
                pose_space: false,
                flying: false,
                fly_trigger_mode: false,
                pose_radial: custom_radial,
                source_eye_height_m: Some(1.5),
                exact: Some(ExactOrigin {
                    system_id: "gogoloco_1_8_6".into(),
                    family: "gogoloco".into(),
                    pose_id: Some(pose.id.clone()),
                    active_emote: Some(emote),
                    fly_emote: None,
                    raw_params: BTreeMap::from([("Go/Stationary".into(), OscValue::Bool(true))]),
                    raw_float: Some(0.60),
                    raw_height: None,
                    pose_default_float: default_float,
                    pose_radial: custom_radial,
                }),
            };
            let shipped = Catalog::shipped().plan_pose_for_detected(det, &schema, &neutral, false, Some(1.5));
            assert_eq!(shipped.is_none(), pose.custom_slot, "switch safety for {emote}");
            let plan = catalog
                .plan_pose_for_detected(det, &schema, &neutral, false, Some(1.5))
                .unwrap_or_else(|| panic!("no plan for {variant_label} pose {}", pose.id));

            let outcome = run_driver_on_sim(&mut sim, &plan, 5000);
            assert!(
                matches!(outcome, Some(DriverOutcome::Verified { .. })),
                "{variant_label} pose {} ({emote}) failed: outcome={outcome:?}, Poses={}, ParamReg={}, TimerReg={}, Go/Pose={}, Go/Float={:.3}",
                pose.id,
                sim.layer_state_name("Poses"),
                sim.layer_state_name("Parameters Regulator"),
                sim.layer_state_name("Timer Regulator"),
                sim.param_bool("Go/Pose"),
                sim.param_f32("Go/Float"),
            );
            assert!(
                active_gogo_pose_state(&sim),
                "{variant_label} pose {} ({emote}) not in active pose state: Poses={}, Go/Pose={}",
                pose.id,
                sim.layer_state_name("Poses"),
                sim.param_bool("Go/Pose")
            );
            assert_eq!(sim.param_i32("VRCEmote"), 0, "button must be released after pose {emote}");
            assert!(sim.param_bool("Go/Stationary"), "stationary should be on for pose {emote}");
            assert!(
                (sim.param_f32("Go/Float") - 0.60).abs() < 0.03,
                "custom height lost for pose {emote}: got {:.3}",
                sim.param_f32("Go/Float")
            );
            assert!(
                sim.layer_visited("Timer Regulator", "Timer 125"),
                "Timer 125 never reached for pose {emote} (Go/PosePlaySpace={})",
                sim.param_bool("Go/PosePlaySpace")
            );
            assert!(sim.param_bool("Go/PosePlaySpace"), "Go/PosePlaySpace must be true for height on {emote}");
            if let Some(want_r) = custom_radial {
                assert!(
                    (sim.param_f32("Go/PoseRadial") - want_r).abs() < 0.03,
                    "custom Go/PoseRadial overwritten for pose {emote}: want {want_r:.2}, got {:.2}",
                    sim.param_f32("Go/PoseRadial")
                );
            }
        }
    }
}

#[test]
fn simulator_gogoloco_1_8_6_beyond_poses_and_fly_toggle() {
    let root = fixture();
    let catalog = Catalog::shipped();

    // 1. Desktop Fly toggle (123) and VR Fly toggle (124) stay toggled ON (not released to 0).
    for (vr_mode, fly_val) in [(false, 123), (true, 124)] {
        let mut sim = gogo_sim_for(&root, "gogoloco_1_8_6_beyond", vr_mode, BTreeMap::new());
        let schema = sim.osc_schema();
        let det = &catalog.detect_all(&schema)[0];
        assert_eq!(det.id, "gogoloco_1_8_6_beyond");

        let neutral = NeutralPose {
            kind: PoseKind::Stand,
            variant: "default".into(),
            facing: Facing::Forward,
            mirrored: false,
            height_offset_m: 0.0,
            height_custom: false,
            stationary: false,
            no_locomotion: false,
            pose_space: false,
            flying: true,
            fly_trigger_mode: vr_mode,
            pose_radial: None,
            source_eye_height_m: Some(1.5),
            exact: Some(ExactOrigin {
                system_id: "gogoloco_1_8_6_beyond".into(),
                family: "gogoloco".into(),
                pose_id: Some("stand_0".into()),
                active_emote: None,
                fly_emote: Some(fly_val),
                raw_params: BTreeMap::new(),
                raw_float: None,
                raw_height: None,
                pose_default_float: None,
                pose_radial: None,
            }),
        };
        let plan = catalog
            .plan_pose_for_detected(det, &schema, &neutral, vr_mode, Some(1.5))
            .expect("fly plan");
        let outcome = run_driver_on_sim(&mut sim, &plan, 3000);
        assert!(matches!(outcome, Some(DriverOutcome::Verified { .. })), "fly outcome={outcome:?}");
        assert_eq!(sim.param_i32("VRCEmote"), fly_val, "fly toggle must stay active (vr={vr_mode})");
    }

    // 2. Standard Beyond pose (253 + height + radial).
    let mut sim = gogo_sim_for(&root, "gogoloco_1_8_6_beyond", false, BTreeMap::new());
    let schema = sim.osc_schema();
    let det = &catalog.detect_all(&schema)[0];
    let neutral = NeutralPose {
        kind: PoseKind::Sit,
        variant: "sit_crossed".into(),
        facing: Facing::Forward,
        mirrored: false,
        height_offset_m: 1.2,
        height_custom: true,
        stationary: true,
        no_locomotion: false,
        pose_space: false,
        flying: false,
        fly_trigger_mode: false,
        pose_radial: Some(0.80),
        source_eye_height_m: Some(1.5),
        exact: Some(ExactOrigin {
            system_id: "gogoloco_1_8_6_beyond".into(),
            family: "gogoloco".into(),
            pose_id: Some("emote_253".into()),
            active_emote: Some(253),
            fly_emote: None,
            raw_params: BTreeMap::from([("Go/Stationary".into(), OscValue::Bool(true))]),
            raw_float: Some(0.55),
            raw_height: None,
            pose_default_float: Some(0.19),
            pose_radial: Some(0.80),
        }),
    };
    let plan = catalog.plan_pose_for_detected(det, &schema, &neutral, false, Some(1.5)).unwrap();
    let outcome = run_driver_on_sim(&mut sim, &plan, 5000);
    assert!(matches!(outcome, Some(DriverOutcome::Verified { .. })), "beyond pose outcome={outcome:?}");
    assert!(active_gogo_pose_state(&sim));
    assert!((sim.param_f32("Go/Float") - 0.55).abs() < 0.03);
    assert!((sim.param_f32("Go/PoseRadial") - 0.80).abs() < 0.03);
}

#[test]
fn simulator_every_gogoloco_1_8_3_pose_succeeds() {
    let root = fixture();
    let catalog = fixture_with_known_slots();
    let sys = Catalog::shipped().system("gogoloco_1_8_3").unwrap();
    let pose_defs: Vec<_> = sys.poses.iter().filter(|p| emote_code(p).is_some()).collect();
    assert!(pose_defs.len() >= 35, "expected GoGo 1.8.3 poses, got {}", pose_defs.len());

    for pose in pose_defs {
        let (emote, default_float, default_radial) = emote_info(pose).unwrap();
        let mut sim = gogo_sim_for(&root, "gogoloco_1_8_3", false, BTreeMap::new());
        let schema = sim.osc_schema();
        let det = &catalog.detect_all(&schema)[0];
        assert_eq!(det.id, "gogoloco_1_8_3");

        let neutral = NeutralPose {
            kind: pose.kind,
            variant: pose.variant.clone(),
            facing: pose.facing,
            mirrored: false,
            height_offset_m: 1.5,
            height_custom: true,
            stationary: true,
            no_locomotion: false,
            pose_space: false,
            flying: false,
            fly_trigger_mode: false,
            pose_radial: default_radial.map(|_| 0.85),
            source_eye_height_m: Some(1.5),
            exact: Some(ExactOrigin {
                system_id: "gogoloco_1_8_3".into(),
                family: "gogoloco".into(),
                pose_id: Some(pose.id.clone()),
                active_emote: Some(emote),
                fly_emote: None,
                raw_params: BTreeMap::from([("Go/Stationary".into(), OscValue::Bool(true))]),
                raw_float: Some(0.58),
                raw_height: None,
                pose_default_float: default_float,
                pose_radial: default_radial.map(|_| 0.85),
            }),
        };
        let shipped = Catalog::shipped().plan_pose_for_detected(det, &schema, &neutral, false, Some(1.5));
        assert_eq!(shipped.is_none(), pose.custom_slot, "switch safety for {emote}");
        let plan = catalog.plan_pose_for_detected(det, &schema, &neutral, false, Some(1.5)).unwrap();
        let outcome = run_driver_on_sim(&mut sim, &plan, 5000);
        assert!(
            matches!(outcome, Some(DriverOutcome::Verified { .. })),
            "1.8.3 pose {} ({emote}) failed: {outcome:?} Poses={} Go/Pose={}",
            pose.id,
            sim.layer_state_name("Poses"),
            sim.param_bool("Go/Pose")
        );
        assert!(active_gogo_pose_state(&sim), "1.8.3 pose {emote} not active: {}", sim.layer_state_name("Poses"));
        assert!((sim.param_f32("Go/Float") - 0.58).abs() < 0.03);
        assert!(sim.param_bool("Go/PosePlaySpace"));
    }
}

#[test]
fn simulator_every_nirvash_v10_pose_desktop_and_vr_with_locomotion_chain() {
    let root = fixture();
    let catalog = Catalog::shipped();
    let sys = catalog.system("nirvash_laydown_v10").unwrap();

    for vr_mode in [false, true] {
        for pose in &sys.poses {
            let Some(sel) = int_toggle_code(pose) else { continue };
            if sel == 0 {
                continue;
            }
            if !vr_mode && pose.vr_only {
                continue;
            }
            let stationary_cases: &[bool] = if (51..=54).contains(&sel) || vr_mode {
                &[true, false]
            } else {
                &[true]
            };
            for &stationary in stationary_cases {
                let mut sim = AnimatorSim::load(&root, "nirvash_laydown_v10", vr_mode, 1.5);
                sim.advance_ms(300);
                sim.drain_echoes();

                let schema = sim.osc_schema();
                let det = &catalog.detect_all(&schema)[0];
                assert_eq!(det.id, "nirvash_laydown_v10");

                let neutral = NeutralPose {
                    kind: pose.kind,
                    variant: pose.variant.clone(),
                    facing: pose.facing,
                    mirrored: false,
                    height_offset_m: 1.5,
                    height_custom: true,
                    stationary,
                    no_locomotion: stationary,
                    pose_space: false,
                    flying: false,
                    fly_trigger_mode: false,
                    pose_radial: None,
                    source_eye_height_m: Some(1.5),
                    exact: Some(ExactOrigin {
                        system_id: "nirvash_laydown_v10".into(),
                        family: "nirvash".into(),
                        pose_id: Some(pose.id.clone()),
                        active_emote: Some(sel),
                        fly_emote: None,
                        raw_params: BTreeMap::from([
                            ("SittingAnim".into(), OscValue::Int(sel)),
                            ("Locomotion".into(), OscValue::Bool(!stationary)),
                        ]),
                        raw_float: Some(0.5),
                        raw_height: None,
                        pose_default_float: Some(0.0),
                        pose_radial: None,
                    }),
                };
                let plan = catalog.plan_pose_for_detected(det, &schema, &neutral, vr_mode, Some(1.5)).unwrap();
                let outcome = run_driver_on_sim(&mut sim, &plan, 4000);
                assert!(
                    matches!(outcome, Some(DriverOutcome::Verified { .. })),
                    "nirvash vr={vr_mode} sel={sel} stationary={stationary} failed: {outcome:?} Laydown={} Loco={} Locomotion={}",
                    sim.layer_state_name("Laydown"),
                    sim.layer_state_name("Locomotion"),
                    sim.param_bool("Locomotion")
                );
                assert_eq!(sim.param_i32("SittingAnim"), sel, "SittingAnim mismatch (vr={vr_mode}, sel={sel})");
                assert_ne!(sim.layer_state_name("Laydown"), "Idle", "Laydown stayed Idle for sel={sel}");
                assert_ne!(sim.layer_state_name("Laydown"), "Init-Wait4notFBT&Animation");
                let want_loco = !stationary;
                assert_eq!(
                    sim.param_bool("Locomotion"),
                    want_loco,
                    "Locomotion mismatch (vr={vr_mode}, sel={sel}, stationary={stationary}): LocoLayer={}",
                    sim.layer_state_name("Locomotion")
                );
                assert!(
                    (sim.param_f32("PlaySpace") - 0.5).abs() < 0.03,
                    "PlaySpace mismatch: got {:.3}",
                    sim.param_f32("PlaySpace")
                );
            }
        }
    }
}

#[test]
fn simulator_every_wetcat_locofix_v7_and_v6_pose_and_float_reapply() {
    let root = fixture();
    let catalog = Catalog::shipped();

    for sys_id in ["locofix_v7", "locofix_v6"] {
        let sys = catalog.system(sys_id).unwrap();
        for vr_mode in [false, true] {
            for pose in &sys.poses {
                if pose.kind == PoseKind::Stand && pose.variant == "default" {
                    continue;
                }
                let mut sim = AnimatorSim::load(&root, sys_id, vr_mode, 1.5);
                sim.advance_ms(600);
                sim.drain_echoes();

                let schema = sim.osc_schema();
                let det = &catalog.detect_all(&schema)[0];
                assert_eq!(det.id, sys_id);

                let (posture, raw_params) = match &pose.selector {
                    PoseSelector::LocofixV7Slot { posture, desktop_param, vr_param, value, .. } => {
                        let p = if vr_mode { vr_param } else { desktop_param };
                        let mut m = BTreeMap::new();
                        m.insert(p.clone(), OscValue::Int(*value));
                        m.insert("LocoFix/Stationary".into(), OscValue::Bool(true));
                        if vr_mode {
                            let mode = match posture {
                                PostureSlot::Stand => 1,
                                PostureSlot::Crouch => 2,
                                PostureSlot::Prone => 3,
                            };
                            m.insert("LocoFix/VRPoseMode".into(), OscValue::Int(mode));
                        }
                        (*posture, m)
                    }
                    PoseSelector::LocofixV6Slot { posture, param, value, .. } => {
                        let mut m = BTreeMap::new();
                        m.insert(param.clone(), OscValue::Float(*value));
                        m.insert("Stationary".into(), OscValue::Bool(true));
                        (*posture, m)
                    }
                    _ => continue,
                };
                if !vr_mode {
                    let upright = match posture {
                        PostureSlot::Stand => 1.0,
                        PostureSlot::Crouch => 0.55,
                        PostureSlot::Prone => 0.25,
                    };
                    sim.set_builtin("Upright", Val::Float(upright));
                }

                let neutral = NeutralPose {
                    kind: pose.kind,
                    variant: pose.variant.clone(),
                    facing: pose.facing,
                    mirrored: false,
                    height_offset_m: 2.0,
                    height_custom: true,
                    stationary: true,
                    no_locomotion: false,
                    pose_space: false,
                    flying: false,
                    fly_trigger_mode: false,
                    pose_radial: None,
                    source_eye_height_m: Some(1.5),
                    exact: Some(ExactOrigin {
                        system_id: sys_id.into(),
                        family: "wetcat".into(),
                        pose_id: Some(pose.id.clone()),
                        active_emote: None,
                        fly_emote: None,
                        raw_params,
                        raw_float: Some(0.50),
                        raw_height: None,
                        pose_default_float: Some(0.25),
                        pose_radial: None,
                    }),
                };
                let plan = catalog.plan_pose_for_detected(det, &schema, &neutral, vr_mode, Some(1.5)).unwrap();
                let outcome = run_driver_on_sim(&mut sim, &plan, 4000);
                assert!(
                    matches!(outcome, Some(DriverOutcome::Verified { .. })),
                    "{sys_id} vr={vr_mode} pose {} failed: {outcome:?}",
                    pose.id
                );
                let float_param = if sys_id == "locofix_v7" { "LocoFix/LocoFloat" } else { "LocoFloat" };
                assert!(
                    (sim.param_f32(float_param) - 0.50).abs() < 0.03,
                    "{sys_id} float mismatch for {}: got {:.3}",
                    pose.id,
                    sim.param_f32(float_param)
                );
                if sys_id == "locofix_v7" && vr_mode {
                    let want_mode = match posture {
                        PostureSlot::Stand => 1,
                        PostureSlot::Crouch => 2,
                        PostureSlot::Prone => 3,
                    };
                    assert_eq!(sim.param_i32("LocoFix/VRPoseMode"), want_mode);
                    assert!(sim.param_bool("LocoFix/Stationary"));
                }
            }
        }

        // Verify float update pulses LocoFloatReapply cleanly when changing float.
        let mut sim = AnimatorSim::load(&root, sys_id, true, 1.5);
        sim.advance_ms(600);
        sim.drain_echoes();
        let float_param = if sys_id == "locofix_v7" { "LocoFix/LocoFloat" } else { "LocoFloat" };
        let reapply_param = if sys_id == "locofix_v7" { "LocoFix/LocoFloatReapply" } else { "LocoFloatReapply" };
        sim.receive_osc(float_param, &OscValue::Float(0.45));
        sim.advance_ms(200);
        sim.drain_echoes();
        let schema = sim.osc_schema();
        let det = &catalog.detect_all(&schema)[0];
        let neutral = NeutralPose {
            kind: PoseKind::Stand,
            variant: "default".into(),
            facing: Facing::Forward,
            mirrored: false,
            height_offset_m: 5.5,
            height_custom: true,
            stationary: false,
            no_locomotion: false,
            pose_space: false,
            flying: false,
            fly_trigger_mode: false,
            pose_radial: None,
            source_eye_height_m: Some(1.5),
            exact: Some(ExactOrigin {
                system_id: sys_id.into(),
                family: "wetcat".into(),
                pose_id: Some(sys.poses[0].id.clone()),
                active_emote: None,
                fly_emote: None,
                raw_params: BTreeMap::new(),
                raw_float: Some(0.75),
                raw_height: None,
                pose_default_float: Some(0.25),
                pose_radial: None,
            }),
        };
        let plan = catalog.plan_pose_for_detected(det, &schema, &neutral, true, Some(1.5)).unwrap();
        assert!(
            plan.steps.iter().any(|s| s.sends.iter().any(|(p, v)| p == reapply_param && *v == OscValue::Bool(true))),
            "{sys_id} must pulse {reapply_param} when applying custom float"
        );
        let outcome = run_driver_on_sim(&mut sim, &plan, 4000);
        assert!(matches!(outcome, Some(DriverOutcome::Verified { .. })));
        assert!((sim.param_f32(float_param) - 0.75).abs() < 0.03);
        assert!(!sim.param_bool(reapply_param), "{reapply_param} must be released back to false");
    }
}

#[test]
fn simulator_proves_where_naive_single_parameter_write_fails() {
    let root = fixture();

    // 1. GoGo Loco 1.8.6: setting VRCEmote = 253 WITHOUT releasing to 0 jams Poses in `Left Init`
    //    AND jams Parameters Regulator in `253`.
    {
        let mut sim = gogo_sim_for(&root, "gogoloco_1_8_6", false, BTreeMap::new());
        sim.receive_osc("VRCEmote", &OscValue::Int(253));
        sim.advance_ms(600);
        assert!(
            sim.layer_state_name("Poses").contains("Init"),
            "naive VRCEmote=253 without release should stay stuck in Init, got {}",
            sim.layer_state_name("Poses")
        );
        assert_ne!(
            sim.layer_state_name("Parameters Regulator"),
            "Wait",
            "naive VRCEmote=253 jams Parameters Regulator in Float Driver state"
        );
    }

    // 2. GoGo Loco 1.8.6: writing Go/Float = 0.65 simultaneously with VRCEmote = 253 gets OVERWRITTEN
    //    to the pose's floor baseline (~0.19) by Float Driver!
    {
        let mut sim = gogo_sim_for(&root, "gogoloco_1_8_6", false, BTreeMap::new());
        sim.receive_osc("Go/Float", &OscValue::Float(0.65));
        sim.receive_osc("VRCEmote", &OscValue::Int(253));
        sim.advance_ms(120);
        sim.receive_osc("VRCEmote", &OscValue::Int(0));
        sim.advance_ms(300);
        assert!(
            (sim.param_f32("Go/Float") - 0.19).abs() < 0.02,
            "naive simultaneous Go/Float=0.65 was expected to be overwritten to ~0.19 by Float Driver, got {:.3}",
            sim.param_f32("Go/Float")
        );
    }

    // 3. GoGo Loco 1.8.6: pulsing VRCEmote = 125 for only 150 ms (< 238 ms Pose Space Init) SKIPS Timer 125!
    {
        let mut sim = gogo_sim_for(&root, "gogoloco_1_8_6", false, BTreeMap::new());
        sim.receive_osc("VRCEmote", &OscValue::Int(253));
        sim.advance_ms(100);
        sim.receive_osc("VRCEmote", &OscValue::Int(0));
        sim.advance_ms(120);
        sim.receive_osc("VRCEmote", &OscValue::Int(125));
        sim.receive_osc("Go/Float", &OscValue::Float(0.65));
        sim.advance_ms(150);
        sim.receive_osc("VRCEmote", &OscValue::Int(0));
        sim.advance_ms(500);
        assert!(
            !sim.layer_visited("Timer Regulator", "Timer 125"),
            "150ms pulse is shorter than 238ms Pose Space Init and must NOT reach Timer 125"
        );
        assert!(!sim.param_bool("Go/PosePlaySpace"), "150ms pulse must leave Go/PosePlaySpace=false");
    }

    // 4. GoGo Loco 1.8.6: writing Go/PoseRadial = 0.85 BEFORE entering pose 253 gets OVERWRITTEN to 0.5 by Left Init!
    {
        let mut sim = gogo_sim_for(&root, "gogoloco_1_8_6", false, BTreeMap::new());
        sim.receive_osc("Go/PoseRadial", &OscValue::Float(0.85));
        sim.receive_osc("VRCEmote", &OscValue::Int(253));
        sim.advance_ms(120);
        sim.receive_osc("VRCEmote", &OscValue::Int(0));
        sim.advance_ms(200);
        assert!(
            (sim.param_f32("Go/PoseRadial") - 0.5).abs() < 0.02,
            "naive pre-pose Go/PoseRadial=0.85 was expected to be overwritten to 0.5 by Left Init, got {:.3}",
            sim.param_f32("Go/PoseRadial")
        );
    }

    // 5. Nirvash v10: writing SittingAnim = 52 and Locomotion = false SIMULTANEOUSLY on Desktop gets OVERWRITTEN
    //    to Locomotion = true by Setup-Desktop - Sit / Entered Pose-Loco On!
    {
        let mut sim = AnimatorSim::load(&root, "nirvash_laydown_v10", false, 1.5);
        sim.advance_ms(300);
        sim.receive_osc("SittingAnim", &OscValue::Int(52));
        sim.receive_osc("Locomotion", &OscValue::Bool(false));
        sim.advance_ms(300);
        assert!(
            sim.param_bool("Locomotion"),
            "naive simultaneous Locomotion=false on Nirvash desktop sit gets overwritten to true"
        );
    }

    // 6. Nirvash v10: VR-only SittingAnim = 5 in Desktop (VRMode=0):
    //    - From Idle, Laydown refuses to enter any pose;
    //    - When switching from an active pose (52 -> 5), `Swapping anim or leaving?` routes to
    //      `NotValid4Desktop` which resets `SittingAnim = 0`!
    {
        let mut sim = AnimatorSim::load(&root, "nirvash_laydown_v10", false, 1.5);
        sim.advance_ms(300);
        sim.receive_osc("SittingAnim", &OscValue::Int(52));
        sim.advance_ms(250);
        assert_ne!(sim.layer_state_name("Laydown"), "Idle");
        sim.receive_osc("SittingAnim", &OscValue::Int(5));
        sim.advance_ms(400);
        assert_eq!(
            sim.param_i32("SittingAnim"),
            0,
            "VR-only SittingAnim=5 in Desktop must be rejected by NotValid4Desktop"
        );
    }

    // 7. WetCat LocoFix v7: writing LocoFloat = 0.65 immediately at t=0 before reinitialize finishes gets reset to 0.25!
    {
        let mut sim = AnimatorSim::load(&root, "locofix_v7", true, 1.5);
        sim.receive_osc("LocoFix/LocoFloat", &OscValue::Float(0.65));
        sim.advance_ms(600);
        assert!(
            (sim.param_f32("LocoFix/LocoFloat") - 0.25).abs() < 0.02,
            "naive t=0 LocoFloat=0.65 should be overwritten back to 0.25 by startup reinitialize, got {:.3}",
            sim.param_f32("LocoFix/LocoFloat")
        );
    }
}

#[test]
fn simulator_all_source_to_target_system_pairs_carry_through_neutral_model() {
    let root = fixture();
    let catalog = Catalog::shipped();

    let all_systems = [
        "gogoloco_1_8_6",
        "gogoloco_1_8_6_beyond",
        "gogoloco_1_8_3",
        "gogoloco_broke",
        "locofix_v7",
        "locofix_v6",
        "nirvash_laydown_v10",
    ];

    let sample_for = |sys_id: &str, sit: bool| -> NeutralPose {
        let sys: &SystemDef = catalog.system(sys_id).unwrap();
        let pose = if sit {
            sys.poses
                .iter()
                .find(|p| !p.custom_slot && p.kind == PoseKind::Sit)
                .or_else(|| sys.poses.iter().find(|p| p.kind == PoseKind::Crouch))
                .unwrap()
        } else {
            sys.poses
                .iter()
                .find(|p| !p.custom_slot && p.kind == PoseKind::Lie)
                .or_else(|| sys.poses.iter().find(|p| p.kind == PoseKind::Prone))
                .unwrap()
        };
        let default_float = emote_info(pose).and_then(|(_, f, _)| f);
        let raw_float = sys.height.as_ref().and_then(|h| {
            let base = default_float.unwrap_or(h.neutral_raw);
            h.meters_to_raw(1.2, base, pose, 1.5, false).map(|(f, _, _)| f)
        });
        let mut raw_params = BTreeMap::new();
        match &pose.selector {
            PoseSelector::IntToggle { param, value } => {
                raw_params.insert(param.clone(), OscValue::Int(*value));
                raw_params.insert("Locomotion".into(), OscValue::Bool(false));
            }
            PoseSelector::LocofixV7Slot { posture, vr_param, value, .. } => {
                raw_params.insert(vr_param.clone(), OscValue::Int(*value));
                raw_params.insert("LocoFix/Stationary".into(), OscValue::Bool(true));
                let mode = match posture {
                    PostureSlot::Stand => 1,
                    PostureSlot::Crouch => 2,
                    PostureSlot::Prone => 3,
                };
                raw_params.insert("LocoFix/VRPoseMode".into(), OscValue::Int(mode));
            }
            PoseSelector::LocofixV6Slot { param, value, .. } => {
                raw_params.insert(param.clone(), OscValue::Float(*value));
                raw_params.insert("Stationary".into(), OscValue::Bool(true));
            }
            PoseSelector::Emote { .. } => {
                raw_params.insert("Go/Stationary".into(), OscValue::Bool(true));
            }
            _ => {}
        }
        NeutralPose {
            kind: pose.kind,
            variant: pose.variant.clone(),
            facing: pose.facing,
            mirrored: false,
            height_offset_m: 1.2,
            height_custom: true,
            stationary: true,
            no_locomotion: true,
            pose_space: false,
            flying: false,
            fly_trigger_mode: false,
            pose_radial: None,
            source_eye_height_m: Some(1.5),
            exact: Some(ExactOrigin {
                system_id: sys_id.into(),
                family: sys.family.clone(),
                pose_id: Some(pose.id.clone()),
                active_emote: emote_code(pose).or_else(|| int_toggle_code(pose)),
                fly_emote: None,
                raw_params,
                raw_float,
                raw_height: None,
                pose_default_float: default_float,
                pose_radial: None,
            }),
        }
    };

    let mut pairs_tested = 0usize;
    for src in all_systems {
        for dst in all_systems {
            for sit in [true, false] {
                let src_pose = sample_for(src, sit);

                let mut sim = AnimatorSim::load(&root, fixture_id_for(dst), true, 1.5);
                sim.advance_ms(650);
                sim.drain_echoes();

                let mut schema = sim.osc_schema();
                if dst == "gogoloco_broke" {
                    let mut filtered = AvatarSchema::new();
                    for (name, entry) in schema.iter() {
                        if !matches!(
                            name.as_str(),
                            "Go/CrouchIdle" | "Go/ProneIdle" | "Go/ScaleFloat" | "Go/StandIdle" | "Go/StandType"
                        ) {
                            filtered.insert(entry.clone());
                        }
                    }
                    schema = filtered;
                }
                let det = catalog
                    .detect_all(&schema)
                    .into_iter()
                    .find(|d| d.id == dst)
                    .unwrap_or_else(|| panic!("failed to detect target {dst}"));

                let plan = catalog
                    .plan_pose_for_detected(&det, &schema, &src_pose, true, Some(1.5))
                    .unwrap_or_else(|| panic!("no plan for {src} -> {dst} (sit={sit})"));

                if src == dst {
                    assert!(plan.exact, "same-system pair {src} -> {dst} must be exact");
                }

                let outcome = run_driver_on_sim(&mut sim, &plan, 5000);
                assert!(
                    matches!(outcome, Some(DriverOutcome::Verified { .. })),
                    "pair {src} -> {dst} (sit={sit}) failed: {outcome:?}"
                );

                match dst {
                    "gogoloco_1_8_6" | "gogoloco_1_8_6_beyond" | "gogoloco_1_8_3" | "gogoloco_broke" => {
                        assert!(
                            active_gogo_pose_state(&sim),
                            "{src} -> {dst} (sit={sit}): Poses={}, Go/Pose={}",
                            sim.layer_state_name("Poses"),
                            sim.param_bool("Go/Pose")
                        );
                        assert!(sim.param_bool("Go/PosePlaySpace"), "{src} -> {dst} height not enabled");
                    }
                    "nirvash_laydown_v10" => {
                        assert_ne!(sim.param_i32("SittingAnim"), 0, "{src} -> {dst} SittingAnim stayed 0");
                        assert_ne!(sim.layer_state_name("Laydown"), "Idle");
                        assert!(!sim.param_bool("Locomotion"), "{src} -> {dst} stationary expected Locomotion=false");
                        // 1.2m on Nirvash height_scale ~3.71..3.87m -> PlaySpace ~0.31..0.33.
                        assert!(
                            (sim.param_f32("PlaySpace") - 0.32).abs() < 0.08,
                            "{src} -> {dst} PlaySpace expected ~0.32, got {:.3}",
                            sim.param_f32("PlaySpace")
                        );
                    }
                    "locofix_v7" | "locofix_v6" => {
                        let fp = if dst == "locofix_v7" { "LocoFix/LocoFloat" } else { "LocoFloat" };
                        assert!(
                            (sim.param_f32(fp) - 0.40).abs() < 0.08,
                            "{src} -> {dst} {fp} expected ~0.40, got {:.3}",
                            sim.param_f32(fp)
                        );
                    }
                    _ => unreachable!(),
                }
                pairs_tested += 1;
            }
        }
    }
    assert_eq!(pairs_tested, 7 * 7 * 2);
}

#[test]
fn simulator_owner_exact_scenario_gogoloco_beyond_go_vrcemote_to_gogoloco_1_8_3_vrcemote() {
    let root = fixture();

    // Avatar A: GoGo Loco 1.8.6 Beyond using VRCFury's `Go/VRCEmote` (NO `VRCEmote`, NO `N4N0/*`).
    let mut sim_a = gogo_sim_for(
        &root,
        "gogoloco_1_8_6_beyond",
        false,
        BTreeMap::from([("VRCEmote".to_string(), "Go/VRCEmote".to_string())]),
    );
    // Avatar B: GoGo Loco 1.8.3 using stock `VRCEmote` (NO `N4N0/*`).
    let mut sim_b = gogo_sim_for(&root, "gogoloco_1_8_3", false, BTreeMap::new());
    sim_b.expose("Go/Pose", ParamType::Bool);

    let mut machine = PoseCarryMachine::default();
    let mut now = Instant::now();

    let schema_a = sim_a.osc_schema();
    let names_a = schema_a.writable_names();
    assert!(!names_a.iter().any(|n| n.starts_with("N4N0")));
    assert!(names_a.contains("Go/VRCEmote") && !names_a.contains("VRCEmote"));
    let _ = machine.on_avatar_parameters(Some("avtr_a"), &names_a, &sim_a.osc_values(), now);
    assert_eq!(machine.current_system().map(|s| s.id.as_str()), Some("gogoloco_1_8_6_beyond"));

    // User picks GoGo Loco pose 246 (sitting crossed legs) and floats up to Go/Float = 0.55 on Avatar A.
    sim_a.receive_osc("Go/VRCEmote", &OscValue::Int(246));
    sim_a.advance_ms(120);
    sim_a.receive_osc("Go/VRCEmote", &OscValue::Int(0));
    sim_a.advance_ms(120);
    sim_a.receive_osc("Go/VRCEmote", &OscValue::Int(125));
    sim_a.receive_osc("Go/Float", &OscValue::Float(0.55));
    sim_a.advance_ms(320);
    sim_a.receive_osc("Go/VRCEmote", &OscValue::Int(0));
    sim_a.advance_ms(400);
    assert!(active_gogo_pose_state(&sim_a));
    for (p, v) in sim_a.drain_echoes() {
        let _ = machine.on_incoming_parameter(&p, &v, now);
    }

    // Switch to Avatar B with keep_pose = true.
    now += Duration::from_secs(1);
    machine.on_avatar_switch("avtr_b", true, now);
    let schema_b = sim_b.osc_schema();
    let names_b = schema_b.writable_names();
    assert!(!names_b.iter().any(|n| n.starts_with("N4N0")));
    assert!(names_b.contains("VRCEmote") && !names_b.contains("Go/VRCEmote"));

    let act1 = machine.on_avatar_parameters(Some("avtr_b"), &names_b, &sim_b.osc_values(), now);
    let plan = match act1 {
        CarryAction::Apply(p) => p,
        _ => {
            now += Duration::from_millis(450);
            match machine.tick(now) {
                CarryAction::Apply(p) => p,
                other => panic!("expected Apply after settle, got {other:?}"),
            }
        }
    };
    assert!(plan.exact, "GoGo 1.8.6 Beyond -> GoGo 1.8.3 pose 246 must be exact");
    assert_eq!(plan.target_pose_id, "emote_246");

    let outcome = run_driver_on_sim(&mut sim_b, &plan, 5000);
    assert!(matches!(outcome, Some(DriverOutcome::Verified { .. })), "outcome={outcome:?}");
    assert!(active_gogo_pose_state(&sim_b), "Avatar B not in pose 246: {}", sim_b.layer_state_name("Poses"));
    assert!(
        (sim_b.param_f32("Go/Float") - 0.55).abs() < 0.03,
        "Avatar B height mismatch: got {:.3}",
        sim_b.param_f32("Go/Float")
    );
    assert!(sim_b.param_bool("Go/PosePlaySpace"));
    assert_eq!(sim_b.param_i32("VRCEmote"), 0);
}

/// The nominal case as it runs in the app, not as the other tests seed it: the target's schema comes from VRChat's
/// config file alone, the driver knows only what VRChat sent since `/avatar/change` (no dump of every value), VRChat
/// sends a value only when it changes, the new avatar's animator starts at the switch (its init runs while the carry
/// waits), and the game runs at `frame_ms` (a busy instance: 30 fps). The pose and the height must be there, first try,
/// and within the time a person waits for it.
fn nominal_carry_beyond_vrcfury_to_stock_gogo(frame_ms: u64, in_vr: bool, query_ms: u64) -> (u64, AnimatorSim) {
    let root = fixture();
    let mut sim_a = gogo_sim_for(
        &root,
        "gogoloco_1_8_6_beyond",
        in_vr,
        BTreeMap::from([("VRCEmote".to_string(), "Go/VRCEmote".to_string())]),
    );
    let mut machine = PoseCarryMachine::default();
    let mut now = Instant::now();
    let _ = machine.on_local_osc_config("avtr_a", &sim_a.osc_schema(), now);
    // 1.5 s after the source avatar loaded the app read its values through OSCQuery (`refresh_avatar_for`): every
    // parameter's value is known, `Go/Stationary = false` included.
    let schema_a = sim_a.osc_schema();
    let _ = machine.on_avatar_parameters(Some("avtr_a"), &schema_a.writable_names(), &sim_a.osc_values(), now);
    assert_eq!(machine.current_system().map(|s| s.id.as_str()), Some("gogoloco_1_8_6_beyond"));

    // Sit (crossed legs) and float up, through the menu, at human pace; N4N0 hears what VRChat sends.
    let mut feed = |sim: &mut AnimatorSim, machine: &mut PoseCarryMachine, now: Instant| {
        for (p, v) in sim.drain_echoes() {
            let _ = machine.on_incoming_parameter(&p, &v, now);
        }
    };
    for (param, value, after_ms) in [
        ("Go/VRCEmote", OscValue::Int(246), 300u64),
        ("Go/VRCEmote", OscValue::Int(0), 1500),
        ("Go/VRCEmote", OscValue::Int(125), 0),
        ("Go/Float", OscValue::Float(0.55), 600),
        ("Go/VRCEmote", OscValue::Int(0), 2000),
    ] {
        sim_a.receive_osc(param, &value);
        let mut left = after_ms;
        while left > 0 {
            sim_a.step(frame_ms as f32 / 1000.0);
            now += Duration::from_millis(frame_ms);
            left = left.saturating_sub(frame_ms);
            feed(&mut sim_a, &mut machine, now);
        }
        feed(&mut sim_a, &mut machine, now);
    }
    assert!(active_gogo_pose_state(&sim_a), "the source avatar sits");

    // Switch: the new avatar (stock VRCEmote) loads and its animator starts now.
    now += Duration::from_millis(frame_ms);
    let switched_at = now;
    machine.on_avatar_switch("avtr_b", true, now);
    let mut sim_b = AnimatorSim::load(&root, fixture_id_for("gogoloco_1_8_3"), in_vr, 1.5);
    sim_b.expose("Go/Pose", ParamType::Bool);
    let mut playback = PosePlayback::default();
    let mut plan_started = false;
    if let CarryAction::Apply(plan) = machine.on_local_osc_config("avtr_b", &sim_b.osc_schema(), now) {
        playback.start_with_values(&plan, machine.live_values(), now);
        plan_started = true;
    }
    let mut outcome = None;
    let mut done_at = None;
    // Both a prompt read and the normal prop refresh after an initially stale tree are exercised.
    let mut first_press = None;
    let mut first_pose = None;
    let mut oscquery_done = false;
    while now < switched_at + Duration::from_secs(6) {
        sim_b.step(frame_ms as f32 / 1000.0);
        now += Duration::from_millis(frame_ms);
        let elapsed = now.duration_since(switched_at).as_millis() as u64;
        if sim_b.param_bool("Go/Pose") {
            first_pose.get_or_insert(elapsed);
        }
        let mut echoes = sim_b.drain_echoes();
        // In a headset the head moves all the time: VRChat sends `Upright` (a built-in) every frame from the switch on,
        // which alone start nothing (the avatar's own GoGo values or the app's OSCQuery read do).
        if in_vr {
            let wobble = 0.97 + 0.01 * ((now.saturating_duration_since(switched_at).as_millis() / frame_ms as u128) % 3) as f32;
            echoes.push(("Upright".to_string(), OscValue::Float(wobble)));
        }
        for (p, v) in echoes {
            playback.observe_at(&p, &v, now);
            if let CarryAction::Apply(plan) = machine.on_incoming_parameter(&p, &v, now) {
                playback.start_with_values(&plan, machine.live_values(), now);
                plan_started = true;
            }
        }
        if !plan_started && !oscquery_done && now >= switched_at + Duration::from_millis(query_ms) {
            oscquery_done = true;
            let schema = sim_b.osc_schema();
            if let CarryAction::Apply(plan) =
                machine.on_avatar_parameters(Some("avtr_b"), &schema.writable_names(), &sim_b.osc_values(), now)
            {
                playback.start_with_values(&plan, machine.live_values(), now);
                plan_started = true;
            }
        }
        if !plan_started {
            if let CarryAction::Apply(plan) = machine.tick(now) {
                playback.start_with_values(&plan, machine.live_values(), now);
                plan_started = true;
            }
        }
        let tick = playback.step_with_events(now);
        for m in tick.messages {
            if m.param == "VRCEmote" && m.value == OscValue::Int(246) {
                first_press.get_or_insert(elapsed);
            }
            sim_b.receive_osc(&m.param, &m.value);
        }
        if let Some(o) = tick.outcome {
            outcome = Some(o);
            done_at = Some(now);
            break;
        }
    }
    println!("frame {frame_ms} ms, VR {in_vr}, query at {query_ms} ms, first press {first_press:?}, first active pose {first_pose:?}");
    assert!(first_press.is_some_and(|ms| ms <= query_ms + frame_ms), "press on the first live frame");
    assert!(first_pose.is_some_and(|ms| ms <= query_ms + 800), "the avatar itself should sit promptly");
    assert!(matches!(outcome, Some(DriverOutcome::Verified { .. })), "outcome {outcome:?} at {frame_ms} ms frames");
    sim_b.advance_ms(600);
    assert!(active_gogo_pose_state(&sim_b), "the new avatar sits: {}", sim_b.layer_state_name("Poses"));
    assert!((sim_b.param_f32("Go/Float") - 0.55).abs() < 0.03, "height {:.3}", sim_b.param_f32("Go/Float"));
    assert_eq!(sim_b.param_i32("VRCEmote"), 0, "no button left held");
    (done_at.unwrap().saturating_duration_since(switched_at).as_millis() as u64, sim_b)
}

#[test]
fn nominal_gogo_to_gogo_carry_works_first_time_at_60_and_30_fps_with_only_what_vrchat_sends() {
    let (ms60, _) = nominal_carry_beyond_vrcfury_to_stock_gogo(16, false, 1500);
    let (ms30, _) = nominal_carry_beyond_vrcfury_to_stock_gogo(33, false, 1500);
    println!("desktop: carry finished {ms60} ms (60 fps) / {ms30} ms (30 fps) after /avatar/change");
    assert!(ms60 <= 4000 && ms30 <= 4000, "too slow: {ms60} / {ms30} ms");
}

/// The same in a headset, where VRChat's built-ins flow from the first frame. They are no sign of the add-on (batch 1216
/// H3: VRChat's config file may be an older upload's), so the carry starts once the avatar shows it: its own GoGo values
/// or the OSCQuery read. Values it carries that the new avatar already has (`Go/Stationary = false`) are never echoed,
/// and must not make the carry fail.
#[test]
fn nominal_gogo_to_gogo_carry_works_first_time_in_vr_before_oscquery() {
    let (ms90, _) = nominal_carry_beyond_vrcfury_to_stock_gogo(11, true, 1500);
    let (ms30, _) = nominal_carry_beyond_vrcfury_to_stock_gogo(33, true, 1500);
    println!("VR: carry finished {ms90} ms (90 fps) / {ms30} ms (30 fps) after /avatar/change");
    assert!(ms90 <= 3000 && ms30 <= 3000, "too slow: {ms90} / {ms30} ms");
}


#[test]
fn keep_pose_enters_the_controller_from_a_first_frame_tree_at_desktop_and_vr_frame_rates() {
    for (frame_ms, in_vr) in [(16, false), (33, false), (11, true), (33, true)] {
        nominal_carry_beyond_vrcfury_to_stock_gogo(frame_ms, in_vr, 8);
    }
}

/// Batch 1216 review, High 1 and 2, end to end on GoGo Loco 1.8.6's own controllers in a headset: the wearer sits (246)
/// through the menu's button at human pace and keeps moving (`VelocityMagnitude` 0.4..1.3, `Go/Stationary` off) from
/// before the switch to well after it, every frame. The next GoGo Loco avatar gets a real press and release, holds the pose
/// in its animator, says `Go/Pose` on (which the carry waits for), and the wearer is told once: kept.
#[test]
fn a_moving_headset_wearer_keeps_the_pose_through_a_real_press_and_release() {
    let root = fixture();
    let frame_ms = 11u64;
    let speed = |i: u64| OscValue::Float(0.4 + (i % 7) as f32 * 0.15);
    let mut sim_a = gogo_sim_for(&root, "gogoloco_1_8_6", true, BTreeMap::new());
    sim_a.expose("Go/Pose", ParamType::Bool);
    let mut machine = PoseCarryMachine::default();
    let mut now = Instant::now();
    let schema_a = sim_a.osc_schema();
    let _ = machine.on_avatar_parameters(Some("avtr_a"), &schema_a.writable_names(), &sim_a.osc_values(), now);
    let _ = machine.confirm_avatar("avtr_a", now);
    assert_eq!(machine.current_system().map(|s| s.id.as_str()), Some("gogoloco_1_8_6"));
    let mut frame = 0u64;
    for (value, hold_ms) in [(246, 300u64), (0, 1500)] {
        sim_a.receive_osc("VRCEmote", &OscValue::Int(value));
        let mut left = hold_ms;
        while left > 0 {
            sim_a.step(frame_ms as f32 / 1000.0);
            now += Duration::from_millis(frame_ms);
            left = left.saturating_sub(frame_ms);
            frame += 1;
            for (p, v) in sim_a.drain_echoes() {
                let _ = machine.on_incoming_parameter(&p, &v, now);
            }
            let _ = machine.on_incoming_parameter("VelocityMagnitude", &speed(frame), now);
        }
    }
    assert!(active_gogo_pose_state(&sim_a), "the source avatar sits");
    assert_eq!(machine.last_pose_emote(), Some(246), "moving never ended it");

    now += Duration::from_millis(frame_ms);
    let switched_at = now;
    machine.on_avatar_switch("avtr_b", true, now);
    let mut sim_b = AnimatorSim::load(&root, fixture_id_for("gogoloco_1_8_6"), true, 1.5);
    sim_b.expose("Go/Pose", ParamType::Bool);
    let mut playback = PosePlayback::default();
    let mut traces: Vec<TraceEvent> = machine.drain_traces();
    let mut plan_flag = None;
    let mut started = false;
    let mut outcome = None;
    let mut read = false;
    let mut start = |plan: PosePlan, playback: &mut PosePlayback, machine: &PoseCarryMachine, now: Instant| {
        plan_flag = Some(plan.pose_flag.clone());
        playback.start_with_values(&plan, machine.live_values(), now);
    };
    while now < switched_at + Duration::from_secs(8) {
        sim_b.step(frame_ms as f32 / 1000.0);
        now += Duration::from_millis(frame_ms);
        frame += 1;
        let mut heard = sim_b.drain_echoes();
        heard.push(("VelocityMagnitude".to_string(), speed(frame)));
        heard.push(("Upright".to_string(), OscValue::Float(0.98)));
        for (p, v) in heard {
            playback.observe_at(&p, &v, now);
            if let CarryAction::Apply(plan) = machine.on_incoming_parameter(&p, &v, now) {
                start(plan, &mut playback, &machine, now);
                started = true;
            }
        }
        if !read && now >= switched_at + Duration::from_millis(1500) {
            read = true;
            let schema = sim_b.osc_schema();
            let a = machine.on_avatar_parameters(Some("avtr_b"), &schema.writable_names(), &sim_b.osc_values(), now);
            let b = machine.confirm_avatar("avtr_b", now);
            for action in [a, b] {
                if let CarryAction::Apply(plan) = action {
                    start(plan, &mut playback, &machine, now);
                    started = true;
                }
            }
        }
        if let CarryAction::Apply(plan) = machine.tick(now) {
            start(plan, &mut playback, &machine, now);
            started = true;
        }
        let tick = playback.step_with_events(now);
        traces.extend(tick.traces);
        traces.extend(machine.drain_traces());
        for m in tick.messages {
            sim_b.receive_osc(&m.param, &m.value);
        }
        if started && !playback.is_active() {
            machine.playback_ended();
        }
        if let Some(o) = tick.outcome {
            outcome = Some(o);
            break;
        }
    }
    assert!(matches!(outcome, Some(DriverOutcome::Verified { .. })), "outcome {outcome:?}: {traces:?}");
    assert_eq!(plan_flag, Some(Some("Go/Pose".to_string())), "the carry waited for the avatar's own word");
    assert!(traces.iter().any(|t| t.step.as_deref() == Some("emote_press_246")), "a real press");
    assert!(traces.iter().any(|t| t.step.as_deref() == Some("emote_release_246")), "and its release");
    sim_b.advance_ms(600);
    assert!(active_gogo_pose_state(&sim_b), "the new avatar holds the pose: {}", sim_b.layer_state_name("Poses"));
    assert_eq!(sim_b.param_i32("VRCEmote"), 0, "no button left held");
    let reports: Vec<CarryReport> = traces.iter().filter_map(CarryReport::from_trace).collect();
    assert_eq!(reports, vec![CarryReport::Kept { system_id: "gogoloco_1_8_6".into() }], "told once: {traces:?}");
}
