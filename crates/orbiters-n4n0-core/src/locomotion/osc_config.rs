//! Reads VRChat's local per-avatar OSC config JSON (`<vrchat_dir>/OSC/<usr_id>/Avatars/<avtr_id>.json`)
//! and maintains a merged parameter schema across local config, OSCQuery, and live incoming OSC packets.
//!
//! All filesystem lookups go through [`orbiters_core::paths::vrchat_log_dir`] or an explicit directory
//! passed by callers, so tests never touch the user's real VRChat folder.

use super::ParamType;
use orbiters_core::osc::OscValue;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::SystemTime;

/// Schema information for one parameter on the worn avatar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvatarParamSchema {
    pub name: String,
    pub param_type: ParamType,
    pub writable: bool,
    pub readable: bool,
}

/// Merged view of an avatar's known parameters from local OSC config JSON, OSCQuery, and live OSC packets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AvatarSchema {
    params: BTreeMap<String, AvatarParamSchema>,
}

impl AvatarSchema {
    pub fn new() -> Self {
        Self::default()
    }

    /// Builds a schema from a bare set of parameter names using expected catalog types (convenience helper / tests).
    pub fn from_names(names: &BTreeSet<String>, catalog: &super::Catalog) -> Self {
        let mut schema = Self::new();
        for name in names {
            let ptype = catalog.expected_param_type(name).unwrap_or(ParamType::Int);
            schema.insert(AvatarParamSchema {
                name: name.clone(),
                param_type: ptype,
                writable: true,
                readable: true,
            });
        }
        schema
    }

    pub fn is_empty(&self) -> bool {
        self.params.is_empty()
    }

    pub fn len(&self) -> usize {
        self.params.len()
    }

    pub fn get(&self, name: &str) -> Option<&AvatarParamSchema> {
        self.params.get(name)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.params.contains_key(name)
    }

    pub fn is_writable(&self, name: &str) -> bool {
        self.params.get(name).is_some_and(|p| p.writable)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &AvatarParamSchema)> {
        self.params.iter()
    }

    pub fn names(&self) -> BTreeSet<String> {
        self.params.keys().cloned().collect()
    }

    pub fn writable_names(&self) -> BTreeSet<String> {
        self.params.iter().filter(|(_, p)| p.writable).map(|(k, _)| k.clone()).collect()
    }

    pub fn insert(&mut self, entry: AvatarParamSchema) {
        self.params.insert(entry.name.clone(), entry);
    }

    /// Merges another schema into `self`. When `authoritative` is true (e.g. OSCQuery), its type and
    /// writable flags override earlier entries; otherwise existing entries keep their writable/readable bits.
    pub fn merge(&mut self, other: &AvatarSchema, authoritative: bool) {
        for (name, incoming) in &other.params {
            match self.params.get_mut(name) {
                Some(existing) if authoritative => {
                    existing.param_type = incoming.param_type;
                    existing.writable = incoming.writable;
                    existing.readable |= incoming.readable;
                }
                Some(existing) => {
                    existing.writable |= incoming.writable;
                    existing.readable |= incoming.readable;
                }
                None => {
                    self.params.insert(name.clone(), incoming.clone());
                }
            }
        }
    }

    /// Learns a parameter's name and type from a live incoming OSC packet (used when local config JSON is
    /// stale or absent on an avatar's first load). Assumes OSC-reported locomotion parameters are writable
    /// unless an authoritative OSCQuery read later says otherwise.
    pub fn learn_from_osc(&mut self, name: &str, value: &OscValue) -> bool {
        let Some(param_type) = ParamType::from_osc(value) else {
            return false;
        };
        match self.params.get_mut(name) {
            Some(existing) => {
                let changed = existing.param_type != param_type || !existing.readable;
                existing.param_type = param_type;
                existing.readable = true;
                changed
            }
            None => {
                self.params.insert(
                    name.to_string(),
                    AvatarParamSchema {
                        name: name.to_string(),
                        param_type,
                        writable: true,
                        readable: true,
                    },
                );
                true
            }
        }
    }

    /// Applies an authoritative OSCQuery snapshot (`name -> (value, writable)`).
    pub fn merge_oscquery<'a>(&mut self, entries: impl IntoIterator<Item = (&'a str, &'a OscValue, bool)>) {
        for (name, value, writable) in entries {
            let Some(param_type) = ParamType::from_osc(value) else {
                continue;
            };
            self.params.insert(
                name.to_string(),
                AvatarParamSchema {
                    name: name.to_string(),
                    param_type,
                    writable,
                    readable: true,
                },
            );
        }
    }
}

#[derive(Deserialize)]
struct RawOscConfig {
    #[serde(default)]
    parameters: Vec<RawOscParam>,
}

#[derive(Deserialize)]
struct RawOscParam {
    name: String,
    #[serde(default)]
    input: Option<RawOscEndpoint>,
    #[serde(default)]
    output: Option<RawOscEndpoint>,
}

#[derive(Deserialize)]
struct RawOscEndpoint {
    #[serde(rename = "type", default)]
    param_type: String,
}

fn parse_vrc_osc_type(s: &str) -> Option<ParamType> {
    match s.trim().to_ascii_lowercase().as_str() {
        "bool" => Some(ParamType::Bool),
        "int" => Some(ParamType::Int),
        "float" => Some(ParamType::Float),
        _ => None,
    }
}

/// Parses one VRChat avatar OSC config JSON document (`<avtr_id>.json`).
pub fn parse_avatar_osc_config(json_text: &str) -> Option<AvatarSchema> {
    let clean = json_text.strip_prefix('\u{feff}').unwrap_or(json_text);
    let raw: RawOscConfig = serde_json::from_str(clean).ok()?;
    let mut schema = AvatarSchema::new();
    for p in raw.parameters {
        if p.name.is_empty() {
            continue;
        }
        let ptype = p
            .input
            .as_ref()
            .and_then(|e| parse_vrc_osc_type(&e.param_type))
            .or_else(|| p.output.as_ref().and_then(|e| parse_vrc_osc_type(&e.param_type)));
        let Some(param_type) = ptype else { continue };
        schema.insert(AvatarParamSchema {
            name: p.name,
            param_type,
            writable: p.input.is_some(),
            readable: p.output.is_some(),
        });
    }
    Some(schema)
}

/// Reads VRChat's local OSC config JSON for `avatar_id` under `osc_root` (`<osc_root>/<usr_id>/Avatars/<avtr_id>.json`).
/// Picks the most recently modified matching file if multiple user subdirectories contain it.
pub fn read_avatar_osc_config_in(osc_root: &Path, avatar_id: &str) -> Option<AvatarSchema> {
    // Guard against path traversal in untrusted OSC strings.
    if avatar_id.is_empty()
        || avatar_id.contains('/')
        || avatar_id.contains('\\')
        || avatar_id.contains("..")
    {
        return None;
    }
    let filename = format!("{avatar_id}.json");
    let entries = std::fs::read_dir(osc_root).ok()?;
    let mut best: Option<(SystemTime, std::path::PathBuf)> = None;
    for entry in entries.flatten() {
        let candidate = entry.path().join("Avatars").join(&filename);
        if let Ok(meta) = std::fs::metadata(&candidate) {
            if meta.is_file() {
                let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                if best.as_ref().is_none_or(|(prev, _)| mtime >= *prev) {
                    best = Some((mtime, candidate));
                }
            }
        }
    }
    let (_, path) = best?;
    let text = std::fs::read_to_string(path).ok()?;
    parse_avatar_osc_config(&text)
}

/// Reads VRChat's local OSC config JSON for `avatar_id` from the machine's VRChat OSC directory
/// (respecting [`orbiters_core::paths::vrchat_log_dir`] test roots).
pub fn read_avatar_osc_config(avatar_id: &str) -> Option<AvatarSchema> {
    let osc_root = orbiters_core::paths::vrchat_log_dir()?.join("OSC");
    read_avatar_osc_config_in(&osc_root, avatar_id)
}
