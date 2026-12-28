//! N4N0 added to an avatar the Unity project has several times (batch 1260): Unity lists every copy, the person chooses, and its
//! answer names each one. Said here: how many have it, and which do not, with the reason. One avatar, or an answer without that
//! list (an older Toolkit), is said as it always was.
use orbiters_i18n::tr;
use orbiters_projects::setup::{AvatarResult, ResultFile, Status};

/// The copies without it that are named one by one; the rest are counted.
const NAMED: usize = 6;

pub(super) struct Told {
    /// "Added to 3 avatars", "Added to 2 of 3 avatars"; none when no avatar has it (what was said before holds).
    pub headline: Option<String>,
    /// Which have it, then a line for each that does not, with its reason.
    pub words: String,
}

/// What `result` says of `asset` on several avatars.
pub(super) fn told(result: &ResultFile, asset: &str) -> Option<Told> {
    let all = &result.avatars;
    let (with, without): (Vec<&AvatarResult>, Vec<&AvatarResult>) = all.iter().partition(|c| c.done);
    // (Failed with every avatar done: what failed is not an avatar, and Unity's own words say it.)
    if all.len() < 2 || result.status == Status::Declined || (result.status == Status::Failed && without.is_empty()) {
        return None;
    }
    let headline = match (with.len(), without.len()) {
        (0, _) => None,
        (n, 0) => Some(tr!("Added to {count} avatars", count = n)),
        (n, _) => Some(tr!("Added to {count} of {all} avatars", count = n, all = all.len())),
    };
    let mut lines = Vec::new();
    if !with.is_empty() {
        lines.push(tr!("{asset} is on: {avatars}.", asset = asset, avatars = with.iter().map(|c| named(c, all)).collect::<Vec<_>>().join(", ")));
    }
    for c in without.iter().take(NAMED) {
        lines.push(match c.message.trim() {
            "" => tr!("Not on {avatar}.", avatar = named(c, all)),
            why => tr!("Not on {avatar}: {reason}", avatar = named(c, all), reason = why),
        });
    }
    if without.len() > NAMED {
        lines.push(tr!("and {count} more", count = without.len() - NAMED));
    }
    Some(Told { headline, words: lines.join("\n") })
}

/// The avatar's name, with its scene where another has the same name (copies often do).
fn named(c: &AvatarResult, all: &[AvatarResult]) -> String {
    let scene = c.scene.rsplit(['/', '\\']).next().unwrap_or_default();
    let scene = scene.strip_suffix(".unity").unwrap_or(scene);
    match all.iter().filter(|o| o.name == c.name).count() > 1 && !scene.is_empty() {
        true => format!("{} ({scene})", c.name),
        false => c.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(status: &str, avatars: serde_json::Value) -> ResultFile {
        serde_json::from_value(serde_json::json!({ "schema": 1, "id": "", "status": status, "message": "Unity's words", "finishedUtc": "", "avatars": avatars })).unwrap()
    }

    fn copy(name: &str, scene: &str, status: &str, message: &str) -> serde_json::Value {
        serde_json::json!({ "name": name, "scene": scene, "status": status, "message": message })
    }

    #[test]
    fn each_avatar_is_said_with_why_not() {
        let three = result("done", serde_json::json!([copy("Canine", "Assets/Main.unity", "done", ""), copy("Canine", "Assets/Club.unity", "done", ""), copy("Winter coat", "Assets/Main.unity", "done", "")]));
        let said = told(&three, "N4N0").unwrap();
        assert_eq!(said.headline.as_deref(), Some("Added to 3 avatars"));
        assert_eq!(said.words, "N4N0 is on: Canine (Main), Canine (Club), Winter coat.");

        let some = result("failed", serde_json::json!([copy("Canine", "Assets/Main.unity", "done", ""), copy("Canine", "Assets/Club.unity", "failed", "The scene is read-only."), copy("Winter coat", "", "failed", "")]));
        let said = told(&some, "N4N0").unwrap();
        assert_eq!(said.headline.as_deref(), Some("Added to 1 of 3 avatars"));
        assert_eq!(said.words, "N4N0 is on: Canine (Main).\nNot on Canine (Club): The scene is read-only.\nNot on Winter coat.");

        let none = result("failed", serde_json::json!([copy("A", "", "failed", "x"), copy("B", "", "failed", "y")]));
        let said = told(&none, "N4N0").unwrap();
        assert_eq!((said.headline, said.words.as_str()), (None, "Not on A: x\nNot on B: y"), "the headline there was");
    }

    #[test]
    fn one_avatar_or_no_list_is_said_as_before() {
        assert!(told(&result("done", serde_json::Value::Null), "N4N0").is_none());
        assert!(told(&result("done", serde_json::json!([copy("A", "", "done", "")])), "N4N0").is_none());
        assert!(told(&result("failed", serde_json::json!([copy("A", "", "done", ""), copy("B", "", "done", "")])), "N4N0").is_none(), "something else failed");
        let many: Vec<_> = (0..9).map(|i| copy(&format!("A{i}"), "", "failed", "no")).collect();
        let words = told(&result("failed", many.into()), "N4N0").unwrap().words;
        assert_eq!((words.lines().count(), words.lines().last()), (7, Some("and 3 more")));
    }
}
