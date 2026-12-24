//! Duplicate provides the portable package tree. Its generated documents and
//! their originals stay paired in this device's sealed project cache. Only the
//! travelling half can leave this device.
use super::*;
use serde_json::Value;

struct Reference {
    rel: String,
    section: String,
    package: String,
    local: Value,
    protected: bool,
    travelling: String,
}
#[derive(Default)]
pub struct Rules(Vec<Reference>);

fn parse(bytes: &[u8]) -> Result<Value> {
    serde_json::from_slice(templates::without_bom(bytes)).map_err(|_| Reason::Package)
}
fn version<'a>(v: &'a Value, section: &str, package: &str) -> Option<&'a str> {
    let d = &v[section][package];
    d.as_str().or_else(|| d["version"].as_str())
}
impl Rules {
    pub fn from(root: Option<&Path>, cache: &[scan::Source]) -> Result<Self> {
        let mut rules = Vec::new();
        for src in cache {
            let (Some(local), Some(made)) = (&src.local, &src.made) else { continue };
            let (raw, portable) = (parse(local)?, parse(made)?);
            for section in ["dependencies", "locked"] {
                for name in raw[section].as_object().into_iter().flat_map(|d| d.keys()) {
                    let (Some(local), Some(travelling)) = (version(&raw, section, name), version(&portable, section, name)) else { continue };
                    let outside = local.starts_with("file:") && local != travelling;
                    let installed = matches!(raw[section][name]["source"].as_str(), Some("git" | "registry"));
                    let direct = src.entry.file.rel == "Packages/manifest.json" && local != travelling;
                    if (outside || installed || direct) && travelling.starts_with("file:") {
                        rules.push(Reference {
                            rel: src.entry.file.rel.clone(),
                            section: section.into(),
                            package: name.clone(),
                            local: raw[section][name].clone(),
                            protected: outside
                                || root.is_some_and(|p| {
                                    cache
                                        .binary_search_by(|s| s.entry.file.rel.as_str().cmp(&format!("Packages/{name}/package.json")))
                                        .ok()
                                        .map(|i| &cache[i].path)
                                        // Unity's own folder may be kept on another disk.
                                        .is_some_and(|at| !at.as_os_str().is_empty() && !at.starts_with(p.join("Packages")))
                                }),
                            travelling: travelling.into(),
                        });
                    }
                }
            }
        }
        Ok(Self(rules))
    }
    pub fn conflict(&self, cache: &[scan::Source], entries: &[Entry], diff: &journal::Difference) -> Option<String> {
        for r in &self.0 {
            let target = r.travelling.strip_prefix("file:")?;
            let at = format!("Packages/{target}");
            let touches = |name: &str| name == at || name.strip_prefix(&at).is_some_and(|s| s.starts_with('/'));
            if (r.protected
                && (diff.removed.iter().any(|&i| touches(&cache[i].entry.file.rel)) || diff.incoming.iter().any(|&i| touches(&entries[i].file.rel))))
                || entries.binary_search_by(|e| e.file.rel.cmp(&r.rel)).is_err()
            {
                return Some(r.package.clone());
            }
        }
        None
    }

    pub fn package_changed(&self, package: &str, old: &[Entry], entries: &[Entry]) -> bool {
        self.0.iter().filter(|r| r.package == package).any(|r| {
            let at = format!("Packages/{}", &r.travelling[5..]);
            let inside = |e: &&Entry| e.file.rel == at || e.file.rel.strip_prefix(&at).is_some_and(|s| s.starts_with('/'));
            old.iter().filter(inside).ne(entries.iter().filter(inside))
        })
    }

    /// The peer is never allowed to supply a new outside path. Only a value
    /// already on this device can replace an unchanged portable reference.
    pub fn translate(&self, rel: &str, bytes: &[u8]) -> Result<std::result::Result<Option<Vec<u8>>, String>> {
        let mut document = None;
        for r in self.0.iter().filter(|r| r.rel == rel) {
            let doc = match &mut document {
                Some(v) => v,
                None => document.insert(parse(bytes)?),
            };
            if version(doc, &r.section, &r.package) != Some(&r.travelling) {
                return Ok(Err(r.package.clone()));
            }
            doc[&r.section][&r.package] = r.local.clone();
        }
        Ok(Ok(document.map(|v| serde_json::to_vec_pretty(&v).expect("json"))))
    }
    pub fn translates(&self, rel: &str) -> bool {
        self.0.iter().any(|r| r.rel == rel)
    }
}
