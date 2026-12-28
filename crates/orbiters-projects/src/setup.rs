use crate::avatars::Avatar;
use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use orbiters_i18n::tr;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub kind: String,
    pub asset_id: u64,
    pub version: Option<String>,
    pub name: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub schema: u32,
    pub id: String,
    pub created_utc: String,
    pub from: String,
    /// The Orbiters API the items' asset ids belong to (`Server::api`); Unity refuses a request for another server.
    pub server: String,
    pub avatar: Avatar,
    pub items: Vec<Item>,
    pub then: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Done,
    Declined,
    Failed,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultFile {
    pub schema: u32,
    pub id: String,
    pub status: Status,
    pub message: String,
    pub finished_utc: String,
    #[serde(default)]
    pub installed: Vec<Installed>,
    /// Why it failed, for a failure this app can put right (Toolkit 0.5.32 and later): [`OTHER_SERVER`], or one not known here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// With [`OTHER_SERVER`], the API Unity's tools are set to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unity_server: Option<String>,
    /// Each avatar it was asked for (a newer Toolkit; the project may have the avatar several times): which have it, and
    /// why the others do not. Empty when Unity named none, or in a way this app cannot read whole.
    #[serde(default, deserialize_with = "copies", skip_serializing_if = "Vec::is_empty")]
    pub avatars: Vec<AvatarResult>,
}
/// One avatar of the project a request was carried out on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvatarResult {
    pub name: String,
    #[serde(default)]
    pub scene: String,
    #[serde(rename = "status", with = "copy_status")]
    pub done: bool,
    #[serde(default)]
    pub message: String,
}
mod copy_status {
    use serde::{de::Error, Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(done: &bool, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(if *done { "done" } else { "failed" })
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
        match String::deserialize(d)?.as_str() {
            "done" => Ok(true),
            "failed" => Ok(false),
            other => Err(D::Error::unknown_variant(other, &["done", "failed"])),
        }
    }
}
/// The list whole, or none of it: a part that cannot be read would make the counts wrong, and must never lose the answer itself.
fn copies<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<AvatarResult>, D::Error> {
    let list = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
    Ok(serde_json::from_value::<Vec<AvatarResult>>(list).ok().filter(|l| l.iter().all(|c| !c.name.trim().is_empty())).unwrap_or_default())
}
/// The [`ResultFile::reason`] of a request made for another server than the one Unity's tools are on.
pub const OTHER_SERVER: &str = "other-server";
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub asset_id: u64,
    pub version: String,
}

pub fn request(avatar: Avatar, asset_id: u64, server: &str, app_version: &str) -> anyhow::Result<Request> {
    uuid::Uuid::parse_str(avatar.id.strip_prefix("avtr_").with_context(|| tr("Only uploaded avatars can receive N4N0"))?)?;
    if asset_id == 0 {
        bail!("{}", tr("N4N0 is not published in this environment yet."));
    }
    request_item(avatar, Item { kind: "gallery".into(), asset_id, version: None, name: "N4N0".into() }, server, app_version)
}
/// A request for one gallery item on `avatar`, ending in the SDK's build panel: an item the avatar carries already is updated in
/// place by My Avatar 0.10.2 and later ([`crate::gallery_updates`]).
pub fn request_item(avatar: Avatar, item: Item, server: &str, app_version: &str) -> anyhow::Result<Request> {
    uuid::Uuid::parse_str(avatar.id.strip_prefix("avtr_").with_context(|| tr("Only uploaded avatars can receive N4N0"))?)?;
    Ok(Request {
        schema: 1,
        id: uuid::Uuid::new_v4().to_string(),
        created_utc: time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339)?,
        from: format!("Orbiters - N4N0 {app_version}"),
        server: server.to_string(),
        avatar,
        items: vec![item],
        then: vec!["save-scene".into(), "open-build-panel".into()],
    })
}
pub fn write(project: &Path, request: &Request, handoff: &crate::unity6::authority::Handoff) -> anyhow::Result<()> {
    // It ends in the SDK's build panel, ready to upload: leave for that is asked of the one place that knows.
    // Asked again now: package work, another program or a swapped folder may have changed what it was given for.
    handoff.still(project).map_err(|why| anyhow::anyhow!("{why}"))?;
    if request.schema != 1 || uuid::Uuid::parse_str(&request.id)?.to_string() != request.id {
        bail!("{}", tr("Invalid setup request id or schema"));
    }
    crate::write_json(&project.join("UserSettings/Orbiters/SetupRequests").join(format!("{}.json", request.id)), request)
}
/// Consume only a valid result for this request. A partially published or wrong result stays untouched.
pub fn read_result(project: &Path, id: &str) -> anyhow::Result<Option<ResultFile>> {
    if uuid::Uuid::parse_str(id)?.to_string() != id {
        bail!("{}", tr("Invalid setup request id"));
    }
    let p = project.join("UserSettings/Orbiters/SetupRequests").join(format!("{id}.result.json"));
    let bytes = match std::fs::read(&p) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let result: ResultFile = serde_json::from_slice(&bytes)?;
    if result.schema != 1 || result.id != id {
        bail!("{}", tr("Toolkit returned a result for a different request or schema"));
    }
    Ok(Some(result))
}

pub fn take_result(project: &Path, id: &str) -> anyhow::Result<Option<ResultFile>> {
    let result = read_result(project, id)?;
    if result.is_some() {
        crate::disk::remove_file(project.join("UserSettings/Orbiters/SetupRequests").join(format!("{id}.result.json")))?;
    }
    Ok(result)
}

/// Where a request is waited for, besides its result (batch 1202: an Update & upload stayed on "Confirm in Unity" for good).
fn requests(project: &Path) -> std::path::PathBuf {
    project.join("UserSettings/Orbiters/SetupRequests")
}

/// How a request stands, read from the project alone (each look reads it again): its result, the state file Toolkit writes once
/// the person said Add, and My Avatar's own record of its installations (`Library/OrbitersMyAvatar/gallery-jobs.json`), where an
/// update made by any route shows (the person's own Update press in Unity included).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Not answered in Unity yet (its question not seen, or not shown yet).
    Waiting,
    /// Answered, or My Avatar is installing the item on that avatar: its step, and what it asks the person, if anything.
    Working { step: Option<String>, asks: Option<String> },
    /// The item is on the avatar at the version asked (or newer), however it got there; `version`, the one My Avatar put.
    Reached { version: String },
    /// Unity's answer for the request.
    Answered(ResultFile),
    /// The request is gone with no answer (taken back, or removed by someone).
    Gone,
}

/// One installation of My Avatar's, as its record has it.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Job {
    asset_id: u64,
    avatar_name: String,
    scene_path: String,
    version: String,
    stage: String,
    status: String,
    waiting: Option<String>,
    question_summary: Option<String>,
    context: Option<String>,
    /// .NET ticks (100 ns since 0001-01-01, UTC).
    updated_at: i64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Jobs {
    jobs: Vec<Job>,
}

/// .NET ticks of an RFC 3339 time.
fn ticks(utc: &str) -> Option<i64> {
    let t = time::OffsetDateTime::parse(utc, &time::format_description::well_known::Rfc3339).ok()?;
    Some((t.unix_timestamp_nanos() / 100) as i64 + 621_355_968_000_000_000)
}

/// My Avatar's latest installation of `request`'s item on its avatar (by the avatar's name and scene, on the request's server)
/// begun or changed since the request was made.
fn job_for(project: &Path, request: &Request) -> Option<Job> {
    let item = request.items.first()?;
    let since = ticks(&request.created_utc)?;
    let bytes = std::fs::read(project.join("Library/OrbitersMyAvatar/gallery-jobs.json")).ok()?;
    let jobs: Jobs = serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).ok()?;
    let server = request.server.trim_end_matches('/').to_lowercase();
    jobs.jobs
        .into_iter()
        .filter(|j| j.asset_id == item.asset_id && j.avatar_name == request.avatar.name && j.updated_at >= since)
        .filter(|j| request.avatar.scene.is_empty() || j.scene_path.is_empty() || j.scene_path == request.avatar.scene)
        // A record of another server's gallery is another asset under the same number (an older My Avatar writes none).
        .filter(|j| j.context.as_deref().is_none_or(|c| c.split('|').next().unwrap_or("").trim_end_matches('/').to_lowercase() == server))
        .max_by_key(|j| j.updated_at)
}

/// How `request` stands in `project` now.
pub fn progress(project: &Path, request: &Request) -> anyhow::Result<Progress> {
    if let Some(result) = read_result(project, &request.id)? {
        return Ok(Progress::Answered(result));
    }
    let wanted = request.items.first().and_then(|i| i.version.clone());
    let job = job_for(project, request);
    if let Some(job) = &job {
        let enough = wanted.as_deref().is_none_or(|w| job.version == w || crate::gallery_updates::newer(&job.version, w));
        if job.stage == "complete" && enough {
            return Ok(Progress::Reached { version: job.version.clone() });
        }
    }
    let dir = requests(project);
    let answered = dir.join(format!("{}.state.json", request.id)).is_file();
    if !dir.join(format!("{}.json", request.id)).is_file() {
        return Ok(Progress::Gone);
    }
    let running = job.as_ref().filter(|j| !matches!(j.stage.as_str(), "complete" | "failed" | "cancelled"));
    Ok(match (answered, running) {
        (_, Some(j)) => Progress::Working {
            step: Some(if j.status.is_empty() { j.stage.clone() } else { j.status.clone() }),
            asks: j.question_summary.clone().or_else(|| j.waiting.clone()).filter(|s| !s.trim().is_empty()),
        },
        (true, None) => Progress::Working { step: None, asks: None },
        (false, None) => Progress::Waiting,
    })
}

/// Takes `id` back while Unity has not answered it (its question never seen, or the item put in place another way): its file is
/// removed, so Unity never asks it. False when it was answered already (Toolkit is applying it: it is left to finish).
pub fn withdraw(project: &Path, id: &str) -> anyhow::Result<bool> {
    if uuid::Uuid::parse_str(id)?.to_string() != id {
        bail!("{}", tr("Invalid setup request id"));
    }
    let dir = requests(project);
    if dir.join(format!("{id}.state.json")).is_file() {
        return Ok(false);
    }
    match crate::disk::remove_file(dir.join(format!("{id}.json"))) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e.into()),
    }
}

/// Takes back the requests for the same item on the same avatar that Unity has not answered, before `new` is written: pressed
/// again, the question is asked once, not once per press.
pub fn withdraw_earlier(project: &Path, new: &Request) -> anyhow::Result<()> {
    let Ok(files) = std::fs::read_dir(requests(project)) else { return Ok(()) };
    for file in files.flatten() {
        let name = file.file_name();
        let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")).filter(|id| uuid::Uuid::parse_str(id).is_ok_and(|u| u.to_string() == *id)) else { continue };
        let Some(old) = std::fs::read(file.path()).ok().and_then(|b| serde_json::from_slice::<Request>(&b).ok()) else { continue };
        let items = |r: &Request| r.items.iter().map(|i| (i.kind.clone(), i.asset_id)).collect::<Vec<_>>();
        if old.id == id && old.id != new.id && old.avatar.id == new.avatar.id && items(&old) == items(new) {
            withdraw(project, id)?;
        }
    }
    Ok(())
}

/// The same request asked again under a new id (a question Unity lost, as it did on 2026-12-02 when its window opened just before
/// a script reload): the old one taken back first, unless Unity answered it meanwhile (then none: it is followed instead).
pub fn ask_again(project: &Path, old: &Request, handoff: &crate::unity6::authority::Handoff) -> anyhow::Result<Option<Request>> {
    if !withdraw(project, &old.id)? {
        return Ok(None);
    }
    let mut again = old.clone();
    again.id = uuid::Uuid::new_v4().to_string();
    again.created_utc = time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339)?;
    write(project, &again, handoff)?;
    Ok(Some(again))
}

#[cfg(test)]
mod progress_tests;
