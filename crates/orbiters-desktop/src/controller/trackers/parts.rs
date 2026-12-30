//! What SlimeVR's server needs, got when somebody adds Slime trackers and never before: its jar and a small Java, beside N4N0's other
//! data. Both are known by size and SHA-256 before they are unpacked or run (`orbiters_slimevr::parts`).

use crate::body_trackers::Getting;
use orbiters_slimevr::parts::{List, PROGRAM};
use orbiters_slimevr::MADE_FOR;
use orbiters_update::{Artifact, SignedRelease};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Where a later list would be, signed with the release key: none is there until a part has to change without a new N4N0.
const LIST: &str = "https://github.com/Orbiters-cc/Orbiters-N4N0/releases/download/trackers/slimevr-parts.json"; // i18n: not shown (an address)

#[derive(Clone, Debug, PartialEq)]
pub struct Parts {
    pub java: PathBuf,
    pub jar: PathBuf,
}

/// Which files are used here, by what they are: written once both are whole and checked.
#[derive(serde::Serialize, serde::Deserialize)]
struct Here {
    made_for: String,
    number: u32,
    java: String,
    jar_sha256: String,
}

fn jar_name(sha256: &str) -> String {
    format!("slimevr-{}.jar", &sha256[..12.min(sha256.len())])
}

/// Those that are there. `check`: the jar is read through once more, before it is run.
pub fn ready(folder: &Path, check: bool) -> Option<Parts> {
    let here: Here = serde_json::from_slice(&std::fs::read(folder.join("here.json")).ok()?).ok()?;
    // (Another version of N4N0 speaks to another server; an older N4N0's Java may do, and is looked at again with the jar.)
    if here.made_for != MADE_FOR || here.number < List::ours().number {
        return None;
    }
    let parts = Parts { java: folder.join(&here.java).join(PROGRAM), jar: folder.join(jar_name(&here.jar_sha256)) };
    let whole = parts.java.is_file() && parts.jar.is_file() && (!check || orbiters_update::sha256_file(&parts.jar).is_ok_and(|sum| sum == here.jar_sha256));
    whole.then_some(parts)
}

/// Gets them. What stopped goes on where it was at the next try.
pub fn get(folder: &Path, progress: &dyn Fn(Getting), stop: &AtomicBool) -> anyhow::Result<Parts> {
    let ours = List::ours();
    let list = later(&ours).unwrap_or(ours);
    let java = list.java().ok_or_else(|| anyhow::anyhow!("no Java for this kind of computer"))?; // i18n: not shown (the log)
    std::fs::create_dir_all(folder)?;
    let megabytes = (list.bytes() / 1_000_000) as u16;
    let said = std::cell::Cell::new(None);
    let say = |have: u64| {
        let percent = (have.saturating_mul(100) / list.bytes().max(1)).min(100) as u8;
        if said.replace(Some(percent)) != Some(percent) {
            progress(Getting::Downloading { percent, megabytes });
        }
    };
    say(0);
    let packed = folder.join("java.tar.gz");
    let artifact = |f: &orbiters_slimevr::parts::File| Artifact { url: f.url.clone(), sha256: f.sha256.clone(), size: f.size };
    orbiters_update::net::download(&artifact(&java.file), &packed, |have, _| say(have), stop)?;
    let jar = folder.join(jar_name(&list.server.sha256));
    if !orbiters_update::sha256_file(&jar).is_ok_and(|sum| sum == list.server.sha256) {
        orbiters_update::net::download(&artifact(&list.server), &jar, |have, _| say(java.file.size + have), stop)?;
    }
    progress(Getting::Checking);
    unpack(&packed, folder, &java.folder)?;
    let here = Here { made_for: MADE_FOR.into(), number: list.number, java: java.folder.clone(), jar_sha256: list.server.sha256.clone() };
    orbiters_core::write_atomic(&folder.join("here.json"), &serde_json::to_vec_pretty(&here)?)?;
    let _ = std::fs::remove_file(&packed);
    tidy(folder, &here);
    ready(folder, true).ok_or_else(|| anyhow::anyhow!("the parts are not whole")) // i18n: not shown (the log)
}

/// A later list of ours, if there is one to be had soon. Nothing of the person is in the request.
fn later(ours: &List) -> Option<List> {
    let agent = orbiters_core::http_agent(Some(Duration::from_secs(5)), Some(Duration::from_secs(10)));
    let bytes = agent.get(LIST).call().ok()?.body_mut().with_config().limit(64 << 10).read_to_vec().ok()?;
    ours.newer(&SignedRelease::text(&bytes, &orbiters_update::public_key()?)?)
}

/// The packed folder, whole or not at all.
fn unpack(packed: &Path, folder: &Path, name: &str) -> anyhow::Result<()> {
    let work = folder.join(".unpacking");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work)?;
    let tar = if cfg!(windows) { Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join("System32/tar.exe") } else { "/usr/bin/tar".into() };
    let mut command = Command::new(tar);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
    let done = command.arg("-xzf").arg(packed).arg("-C").arg(&work).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    anyhow::ensure!(done.success() && work.join(name).join(PROGRAM).is_file(), "the package could not be unpacked"); // i18n: not shown (the log)
    let to = folder.join(name);
    let _ = std::fs::remove_dir_all(&to);
    std::fs::rename(work.join(name), &to)?;
    let _ = std::fs::remove_dir_all(&work);
    Ok(())
}

/// All of it goes: no trackers are used here any more.
pub fn remove(folder: &Path) {
    let _ = std::fs::remove_file(folder.join("here.json"));
    let _ = std::fs::remove_file(folder.join("java.tar.gz"));
    tidy(folder, &Here { made_for: String::new(), number: 0, java: String::new(), jar_sha256: String::new() });
}

/// What an earlier version used goes: only what is named as ours are.
fn tidy(folder: &Path, here: &Here) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("java-") && name != here.java {
            let _ = std::fs::remove_dir_all(entry.path());
        } else if name.starts_with("slimevr-") && name.ends_with(".jar") && name != jar_name(&here.jar_sha256) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
