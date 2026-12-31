use crate::avatars::Avatar;
use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use orbiters_i18n::tr;
use std::path::Path;
use std::time::Duration;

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
    /// Answered, or My Avatar is installing the item on that avatar: its step, and what it asks the person, if anything. `held`:
    /// it does not go on by itself, or has said nothing for too long.
    Working { step: Option<String>, asks: Option<String>, held: bool },
    /// The item is on the avatar at the version asked (or newer), however it got there; `version`, the one My Avatar put (empty
    /// when only the person says so: [`said_done`]).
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
    id: String,
    asset_id: u64,
    /// The avatar's `GlobalObjectId` in Unity.
    avatar: String,
    avatar_name: String,
    scene_path: String,
    version: String,
    stage: String,
    status: String,
    waiting: Option<String>,
    question_summary: Option<String>,
    context: Option<String>,
    /// The set-up request's token it was started for ([`Answered::job`]; My Avatar 0.11.22 and later).
    request: Option<String>,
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

/// Whether two addresses are one Orbiters API.
pub(crate) fn same_server(a: &str, b: &str) -> bool {
    a.trim_end_matches('/').eq_ignore_ascii_case(b.trim_end_matches('/'))
}

/// What Toolkit keeps of a request it is carrying out (`<id>.state.json`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Answered {
    /// The avatars the person kept (a newer Toolkit; none from an older one, which knows a single avatar).
    avatars: Vec<Place>,
    /// Which of them it is at; those before have the item, but for the ones that failed.
    at: usize,
    failed: std::collections::BTreeMap<usize, String>,
    /// My Avatar's token for the item being installed.
    job: Option<String>,
    /// It is there and cannot be read now: how many avatars were kept is not known.
    #[serde(skip)]
    unreadable: bool,
}
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Place {
    scene: Option<String>,
    name: Option<String>,
    /// Which object of the scene it is.
    key: Option<String>,
}

/// None while Unity has not answered `id`. Toolkit writes its answer again at every step, and for a moment it may be held or not
/// there (its older one is beside it then): looked at again before either is believed.
fn answered(project: &Path, id: &str) -> Option<Answered> {
    let path = requests(project).join(format!("{id}.state.json"));
    let mut missing = false;
    for _ in 0..4 {
        match std::fs::read(&path) {
            Ok(bytes) => {
                if let Ok(answer) = serde_json::from_slice(&bytes) {
                    return Some(answer);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !path.with_extension("json.previous").exists() => {
                if std::mem::replace(&mut missing, true) {
                    return None;
                }
            }
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Some(Answered { unreadable: true, ..Default::default() })
}

impl Job {
    fn ended(&self) -> bool {
        matches!(self.stage.as_str(), "complete" | "failed" | "cancelled")
    }
}

/// My Avatar's installations of `request`'s item on its avatars (by the avatar's name and scene as the request or Unity's
/// answer has them, on the request's server) begun or changed since the request was made, the latest first.
fn jobs_for(project: &Path, request: &Request, answer: Option<&Answered>) -> Vec<Job> {
    let read = || {
        let item = request.items.first()?;
        let since = ticks(&request.created_utc)?;
        let bytes = std::fs::read(project.join("Library/OrbitersMyAvatar/gallery-jobs.json")).ok()?;
        let jobs: Jobs = serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).ok()?;
        let mut found: Vec<Job> = jobs
            .jobs
            .into_iter()
            .filter(|j| j.asset_id == item.asset_id && j.updated_at >= since)
            .filter(|j| {
                let token = answer.and_then(|a| a.job.as_deref());
                token.is_some_and(|t| j.request.as_deref() == Some(t)) || is_for(request, answer, &j.avatar_name, &j.scene_path)
            })
            // A record of another server's gallery is another asset under the same number (an older My Avatar writes none).
            .filter(|j| j.context.as_deref().is_none_or(|c| same_server(c.split('|').next().unwrap_or(""), &request.server)))
            .collect();
        found.sort_by_key(|j| std::cmp::Reverse(j.updated_at));
        Some(found)
    };
    read().unwrap_or_default()
}

/// The avatars `request` is for: those the person kept in Unity, or the one it names.
fn places(request: &Request, answer: Option<&Answered>) -> Vec<Place> {
    match answer {
        Some(a) if !a.avatars.is_empty() => a.avatars.clone(),
        _ => vec![Place { scene: Some(request.avatar.scene.clone()), name: Some(request.avatar.name.clone()), key: None }],
    }
}

/// Whether the avatar called `name` in `scene` looks like one `request` is for: enough to show what is asked on it, not to call it
/// done ([`on_the_avatars`]).
fn is_for(request: &Request, answer: Option<&Answered>, name: &str, scene: &str) -> bool {
    places(request, answer).iter().any(|p| p.name.as_deref() == Some(name) && p.scene.as_deref().is_none_or(|s| s.is_empty() || s == scene))
}

/// The version of `request`'s item its avatars have since it was made, whoever put it there: from My Avatar's record of its
/// installations, its ledger (which keeps what a newer installation took out of the record), and the avatar as last built.
/// Only once every avatar the person kept has it for certain: told by the ids of the saved scene, never by a name alone.
fn on_the_avatars(built: &Path, project: &Path, request: &Request, answer: Option<&Answered>, jobs: &[Job]) -> Option<String> {
    use crate::avatars::Holders;
    if answer.is_some_and(|a| a.unreadable) {
        return None;
    }
    let item = request.items.first()?;
    let since = ticks(&request.created_utc)?;
    let enough = |v: &str| item.version.as_deref().is_none_or(|w| v == w || crate::gallery_updates::newer(v, w));
    let ledger = crate::gallery_updates::installed_since(project, item, &request.server, since);
    let taken_off = |id: &str| ledger.iter().any(|i| i.id == id && !i.on);
    let done = jobs.iter().filter(|j| j.stage == "complete" && !taken_off(&j.id)).map(|j| (j.request.as_deref(), &j.avatar, &j.version));
    let done: Vec<_> = done.chain(ledger.iter().filter(|i| i.on).map(|i| (None, &i.avatar, &i.version))).filter(|(_, _, v)| enough(v)).collect();
    let places = places(request, answer);
    let mut version = None;
    for (at, place) in places.iter().enumerate() {
        // Toolkit went on to the next one: this one is done, and its scene saved.
        if answer.is_some_and(|a| at < a.at && !a.failed.contains_key(&at)) {
            continue;
        }
        let asked = answer.filter(|a| a.at == at).and_then(|a| a.job.as_deref());
        if let Some((_, _, v)) = done.iter().find(|(token, _, _)| asked.is_some() && *token == asked) {
            version.get_or_insert_with(|| v.to_string());
            continue;
        }
        let scene = place.scene.as_deref().filter(|s| !s.is_empty())?;
        // The scene is only read once something there may be it.
        let here: Vec<_> = scene_guid(project, scene).map(|guid| done.iter().filter(|(_, avatar, _)| avatar.split('-').nth(2) == Some(&guid)).collect()).unwrap_or_default();
        let built = || crate::gallery_updates::built_since(built, project, &request.avatar.id, scene, item, since).filter(|v| places.len() == 1 && enough(v));
        let built = if here.is_empty() { Some(built()?) } else { None };
        let holders = holders(&project.join(scene))?;
        let its = match place.key.as_deref() {
            Some(key) => holders.keyed(key),
            None => holders.upload(&request.avatar.id),
        }?;
        let found = match built {
            // A build says the upload, not which object: certain where the scene has it once.
            Some(v) => (holders.upload(&request.avatar.id) == Some(its)).then_some(v)?,
            None => here.iter().find(|(_, avatar, _)| holders.global(avatar) == Some(its)).map(|(_, _, v)| v.to_string())?,
        };
        version.get_or_insert(found);
    }
    return version;

    fn scene_guid(project: &Path, scene: &str) -> Option<String> {
        let meta = std::fs::read_to_string(project.join(format!("{scene}.meta"))).ok()?;
        Some(meta.lines().find_map(|l| l.strip_prefix("guid: "))?.trim().to_owned())
    }
    /// A scene's holders, read again only once it was saved (this is asked every second, and a scene may weigh a gigabyte).
    fn holders(scene: &Path) -> Option<std::sync::Arc<Holders>> {
        use orbiters_core::locks::Locked;
        type Read = (std::path::PathBuf, std::time::SystemTime, u64, Option<std::sync::Arc<Holders>>);
        static LAST: std::sync::Mutex<Vec<Read>> = std::sync::Mutex::new(Vec::new());
        let now = std::fs::metadata(scene).ok()?;
        let (modified, len) = (now.modified().ok()?, now.len());
        if let Some(read) = LAST.locked().iter().find(|r| r.0 == scene && r.1 == modified && r.2 == len) {
            return read.3.clone();
        }
        let read = Holders::read(scene).map(std::sync::Arc::new);
        let mut last = LAST.locked();
        last.retain(|r| r.0 != scene);
        last.truncate(3);
        last.insert(0, (scene.to_owned(), modified, len, read.clone()));
        read
    }
}

/// How `request` stands in `project` now.
pub fn progress(project: &Path, request: &Request) -> anyhow::Result<Progress> {
    progress_with(&orbiters_core::paths::avatars_dir(), project, request)
}

/// [`progress`], with the folder of what Toolkit writes of each avatar it builds.
fn progress_with(built: &Path, project: &Path, request: &Request) -> anyhow::Result<Progress> {
    if let Some(result) = read_result(project, &request.id)? {
        return Ok(Progress::Answered(result));
    }
    let answer = answered(project, &request.id);
    let jobs = jobs_for(project, request, answer.as_ref());
    // Before what is still under way: a second installation begun and left waiting never hides the one that is done.
    if let Some(version) = on_the_avatars(built, project, request, answer.as_ref(), &jobs) {
        return Ok(Progress::Reached { version });
    }
    if !requests(project).join(format!("{}.json", request.id)).is_file() {
        return Ok(Progress::Gone);
    }
    let held = held(project, request, answer.is_some(), &jobs);
    Ok(match (answer, jobs.iter().find(|j| !j.ended())) {
        (answer, Some(j)) => Progress::Working {
            step: Some(if j.status.is_empty() { j.stage.clone() } else { j.status.clone() }),
            asks: j.waiting.as_ref().map(|w| j.question_summary.as_ref().unwrap_or(w).clone()).or_else(|| j.question_summary.clone()).filter(|s| !s.trim().is_empty()).map(|asked| {
                // Of several avatars, which one: answered on the first, the same words again are the next one's question.
                match answer.filter(|a| a.avatars.len() > 1) {
                    Some(a) => format!("{} ({}/{}): {asked}", j.avatar_name, (a.at + 1).min(a.avatars.len()), a.avatars.len()),
                    None => asked,
                }
            }),
            held,
        },
        (Some(_), None) => Progress::Working { step: None, asks: None, held },
        (None, None) => Progress::Waiting,
    })
}

/// How long Unity may take over a request it accepted with nothing under way for it, and a question may stay unanswered, before the
/// person is offered another way on.
pub const QUIET: Duration = Duration::from_secs(120);
/// How long an installation may keep its last step (a large download, Unity's import) before it is taken for one that stopped.
const SILENT: Duration = Duration::from_secs(600);

/// Whether what Unity does for `request` goes nowhere by itself: My Avatar has waited for the person for [`QUIET`] (its question, a
/// sign-in, the avatar it looks for), or nothing moved for a long time. `jobs`: [`jobs_for`].
fn held(project: &Path, request: &Request, answered: bool, jobs: &[Job]) -> bool {
    let still = |j: &Job, long: Duration| ticks_now().is_some_and(|now| now.saturating_sub(j.updated_at) >= long.as_secs() as i64 * 10_000_000);
    match jobs.iter().find(|j| !j.ended()) {
        // (An avatar not found: up to My Avatar 0.11.21 for good, once its scene was saved under another name while the question waited.)
        Some(j) if j.waiting.as_ref().is_some_and(|w| !w.is_empty()) || j.status.starts_with("Waiting for ") => still(j, QUIET),
        Some(j) => still(j, SILENT),
        None => {
            let state = requests(project).join(format!("{}.state.json", request.id));
            answered && std::fs::metadata(state).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|e| e >= QUIET)
        }
    }
}

/// Whether Unity accepted `request` and gets nowhere with it ([`held`]). Toolkit handles one request at a time, so such a one keeps
/// every later one from being asked.
fn stuck(project: &Path, request: &Request) -> bool {
    let Some(answer) = answered(project, &request.id) else { return false };
    !requests(project).join(format!("{}.result.json", request.id)).is_file() && held(project, request, true, &jobs_for(project, request, Some(&answer)))
}

fn ticks_now() -> Option<i64> {
    ticks(&time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).ok()?)
}

/// Ends `id` for Unity, answered or not: Toolkit goes on only with requests whose file is there. What My Avatar began stays its
/// own, on the avatar's panel.
pub fn end(project: &Path, id: &str) -> anyhow::Result<()> {
    if uuid::Uuid::parse_str(id)?.to_string() != id {
        bail!("{}", tr("Invalid setup request id"));
    }
    // The request first: with its answer alone, Toolkit does nothing; without its answer, it would ask again.
    for file in [format!("{id}.json"), format!("{id}.state.json")] {
        match crate::disk::remove_file(requests(project).join(file)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}

/// The person says it is done in Unity: looked at once more, and taken at their word when the project does not show it (put on
/// by hand, a scene not saved). Nothing is left for Unity to ask then.
pub fn said_done(project: &Path, request: &Request) -> anyhow::Result<Progress> {
    let now = progress(project, request)?;
    if matches!(now, Progress::Answered(_)) {
        return Ok(now);
    }
    end(project, &request.id)?;
    Ok(if matches!(now, Progress::Reached { .. }) { now } else { Progress::Reached { version: String::new() } })
}

/// Takes `id` back while Unity has not answered it (its question never seen, or the item put in place another way): its file is
/// removed, so Unity never asks it. False when it was answered already (Toolkit is applying it: it is left to finish).
pub fn withdraw(project: &Path, id: &str) -> anyhow::Result<bool> {
    if uuid::Uuid::parse_str(id)?.to_string() != id {
        bail!("{}", tr("Invalid setup request id"));
    }
    let dir = requests(project);
    if answered(project, id).is_some() {
        return Ok(false);
    }
    match crate::disk::remove_file(dir.join(format!("{id}.json"))) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e.into()),
    }
}

/// Takes back the requests for the same item on the same avatar that Unity has not answered, before `new` is written: pressed
/// again, the question is asked once, not once per press. Those it answered and gets nowhere with are ended, whatever they are
/// for: Unity would never come to the new one.
pub fn withdraw_earlier(project: &Path, new: &Request) -> anyhow::Result<()> {
    let Ok(files) = std::fs::read_dir(requests(project)) else { return Ok(()) };
    for file in files.flatten() {
        let name = file.file_name();
        let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")).filter(|id| uuid::Uuid::parse_str(id).is_ok_and(|u| u.to_string() == *id)) else { continue };
        let Some(old) = std::fs::read(file.path()).ok().and_then(|b| serde_json::from_slice::<Request>(&b).ok()) else { continue };
        if old.id != id || old.id == new.id {
            continue;
        }
        if stuck(project, &old) {
            end(project, id)?;
            continue;
        }
        let items = |r: &Request| r.items.iter().map(|i| (i.kind.clone(), i.asset_id)).collect::<Vec<_>>();
        if old.avatar.id == new.avatar.id && items(&old) == items(new) {
            withdraw(project, id)?;
        }
    }
    Ok(())
}

/// The same request asked again under a new id (a question Unity lost, as it did on 2026-12-02 when its window opened just before
/// a script reload): the old one taken back first, unless Unity answered it meanwhile (then none: it is followed instead), and
/// does not get nowhere with it.
pub fn ask_again(project: &Path, old: &Request, handoff: &crate::unity6::authority::Handoff) -> anyhow::Result<Option<Request>> {
    if stuck(project, old) {
        end(project, &old.id)?;
    } else if !withdraw(project, &old.id)? {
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
