//! The app's side of its add-on, the VRChat bridge, which an agent drives VRChat through: everything the app and it say to
//! each other, and nothing of how it works. This folder is the one place where either names the other.
//!
//! - [`host`]: what the app gives it ([`host::Host`]), with the rules the app keeps whoever asks.
//! - [`AddOn`] and [`shown`]: what the app asks of it, and what Settings shows of it.
//! - [`front_door`]: the address agents' clients are given, its token, what each client has of them, the protocol.
//! - [`absent`]: what stands there when this build has no add-on (the cargo feature `bridge` off): the app does everything
//!   a person does by hand, and a client added before is told it is not installed.

pub mod absent;
pub mod front_door;
pub mod host;
pub mod shown;

use host::{Host, Standing};
use shown::{Command, Status};
use std::sync::Arc;
use std::time::Duration;

/// Whether this build has the add-on.
pub const INCLUDED: bool = cfg!(feature = "bridge");
/// How often the server is asked again whether the account has it, while it says yes.
pub const ASK_EVERY: Duration = Duration::from_secs(5 * 60);
/// How long the last yes counts when the server cannot be reached: "not reachable with no recent proof" means no.
pub const PROOF_LASTS: Duration = Duration::from_secs(30 * 60);

/// The add-on as the app sees it.
pub trait AddOn: Send + Sync {
    /// What Settings asked, under the app's word on it all at the time ([`host::Authority::revision`]): one that comes after a
    /// later one changes nothing of that. When this returns from a Pause or a Stop, nothing the add-on sent is down, and it sends
    /// nothing more until it is told to go on.
    fn command(&self, command: Command, word: Standing);
    /// The app quits: everything it holds is let go, while OSC still works.
    fn shutdown(&self);
}

/// Where what Settings shows goes, each time it may have changed.
pub type Published = Box<dyn Fn(Status) + Send + Sync>;

/// Starts the add-on (the tray service: never the window's process, nor tests), or what stands in its place.
pub fn start(host: Arc<dyn Host>, published: Published) -> Option<Arc<dyn AddOn>> {
    #[cfg(feature = "bridge")]
    return crate::bridge::service::start(host, published);
    #[cfg(not(feature = "bridge"))]
    Some(absent::Absent::start(host, published))
}

/// The add-on's own ways to run this program (its helpers), when `argument` is one of them.
pub fn run_as(argument: Option<&str>, args: &[String]) -> Option<anyhow::Result<()>> {
    #[cfg(feature = "bridge")]
    return crate::bridge::service::run_as(argument, args);
    #[cfg(not(feature = "bridge"))]
    {
        let _ = args;
        // A helper asked for by name: there is none here, and nothing else is started in its place.
        argument.filter(|a| a.starts_with("--bridge-")).map(|a| Err(anyhow::anyhow!("{a}: the VRChat bridge is not included in this Orbiters - N4N0"))) // i18n: not shown (a command line's answer)
    }
}

/// The arguments [`run_as`] takes: those that only check something, and the rest.
pub const HARNESS_ARGUMENTS: &[&str] = if INCLUDED { &["--bridge-lab"] } else { &[] };
#[cfg(test)]
pub const ARGUMENTS: &[&str] = if INCLUDED { &["--bridge-shot", "--bridge-guard"] } else { &[] };

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// Every source of this program.
    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// The boundary, both ways. The app names the add-on's code in this one file (`--no-default-features` builds it without
    /// any of it, which says the same of everything that compiles); the add-on's code names nothing of the app's but this
    /// folder. Comments count: what is written of the other side belongs on the other side.
    #[test]
    fn the_app_and_its_addon_meet_in_this_folder_only() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut all = Vec::new();
        sources(&root, &mut all);
        assert!(all.len() > 100, "the sources are there");
        let mut wrong = Vec::new();
        for path in all {
            let text = std::fs::read_to_string(&path).unwrap();
            let here = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            let addon = here.starts_with("bridge/");
            for (n, line) in text.lines().enumerate() {
                let reaches = |from: &str| {
                    let mut rest = line;
                    while let Some(at) = rest.find(from) {
                        let name: String = rest[at + from.len()..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                        if addon && name != "addon" && name != "bridge" || !addon && name == "bridge" && here != "addon/mod.rs" {
                            return true;
                        }
                        rest = &rest[at + from.len()..];
                    }
                    false
                };
                // Written in two halves, or this very file would be found.
                if reaches(concat!("crate", "::")) || (!addon && line.contains(concat!("super::", "bridge"))) {
                    wrong.push(format!("{here}:{}: {}", n + 1, line.trim()));
                }
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }
}
