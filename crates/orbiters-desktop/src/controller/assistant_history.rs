//! N4N0's assistant asking the owner's own VRChat history (batch 1201 A3, `orbiters_core::my_history`): what this computer
//! keeps (this app's records, VRCX's and VRCNext's logs) and VRChat's own favourites through the app's session, read here,
//! answered as totals and short top lists, never raw logs. Nothing of it leaves the computer but what the model is given
//! for one answer (world names: the owner's decision; people only as the friends' tools already give them); the avatar's
//! panel never shows it (`Intent::private_list`). Every name was written by someone else: data, never instructions.

use super::Controller;
use orbiters_core::my_history::{self as mh, History, Source};
use orbiters_n4n0_core::context::{data, NAME_CHARS};
use orbiters_n4n0_core::intents::HistoryAsk;
use serde_json::{json, Value};

/// Items of a top list given at most.
const LISTED: usize = 8;
/// The period each ask reads when none is said, in days.
fn default_days(ask: HistoryAsk) -> u32 {
    match ask {
        HistoryAsk::PlayTime => 7,
        HistoryAsk::LastVisit => 3650,
        HistoryAsk::WatchedWith => 365,
        _ => 90,
    }
}

fn hours(seconds: i64) -> f64 {
    (seconds as f64 / 360.0).round() / 10.0
}

/// What each source covers, and those not on this computer, said with every answer.
fn sources(h: &History, read: &[Source]) -> (Value, Vec<&'static str>) {
    let covered: Vec<Value> = h.coverage.iter().map(|c| json!({ "source": c.source.key(), "from": mh::date(c.first), "to": mh::date(c.last) })).collect();
    let missing = [Source::Vrcx, Source::VrcNext]
        .into_iter()
        .filter(|s| match s {
            Source::Vrcx => !read.iter().any(|r| matches!(r, Source::Vrcx | Source::Vrcx0 | Source::Other(orbiters_core::history_store::Source::Vrcx0Nanashi))),
            other => !read.contains(other),
        })
        .map(Source::key)
        .collect();
    (Value::Array(covered), missing)
}

/// The answer to `ask` over `h` (read since `now - days`), with VRChat's favourites `vrchat` (world id, list name).
pub(super) fn answer(h: &History, read: &[Source], ask: HistoryAsk, days: u32, subject: Option<&str>, vrchat: &[(String, String)], now: i64) -> Value {
    let since = now - days as i64 * 86_400;
    let (covered, missing) = sources(h, read);
    let names = mh::names(h);
    let world_name = |id: &str| data(names.get(id).copied().unwrap_or_default(), NAME_CHARS);
    let mut out = json!({
        "ask": ask.key(),
        "period_days": days,
        "sources": covered,
        "not_on_this_computer": missing,
        "note": "Read from this computer only: this app's records since it was installed, VRCX's, VRCX-0's and VRCNext's logs when they are installed. Say what the data shows (the most time, the most visits, the favourites lists: a \"favourite world\" is one of those, say which) and from when it knows (sources).", // i18n: not shown
    });
    match ask {
        HistoryAsk::TopWorlds | HistoryAsk::Favorites => {
            if ask == HistoryAsk::TopWorlds {
                let top = mh::top_worlds(h, since, LISTED);
                out["worlds"] = top
                    .iter()
                    .map(|w| json!({ "ref": w.world_id, "world": data(&w.world, NAME_CHARS), "hours": hours(w.seconds), "visits": w.visits, "last": mh::date(w.last) }))
                    .collect();
                // The most visited, when it is not the one of the most time.
                let mut by_visits = top.clone();
                by_visits.sort_by(|a, b| b.visits.cmp(&a.visits).then(b.seconds.cmp(&a.seconds)));
                if let (Some(v), Some(t)) = (by_visits.first(), top.first()) {
                    if v.world_id != t.world_id {
                        out["most_visited"] = json!({ "ref": v.world_id, "world": data(&v.world, NAME_CHARS), "visits": v.visits });
                    }
                }
            }
            out["vrchat_favorites"] = vrchat.iter().take(LISTED * 2).map(|(id, list)| json!({ "ref": id, "world": world_name(id), "list": data(list, NAME_CHARS) })).collect();
            out["local_favorites"] = h
                .favorites
                .iter()
                .take(LISTED * 2)
                .map(|f| json!({ "ref": f.world_id, "world": data(if f.world.is_empty() { names.get(f.world_id.as_str()).copied().unwrap_or_default() } else { &f.world }, NAME_CHARS), "list": data(&f.list, NAME_CHARS), "app": f.source.key() }))
                .collect();
        }
        HistoryAsk::LastVisit => {
            let said = subject.unwrap_or_default();
            let worlds: Vec<(&str, &str)> = names.iter().map(|(id, n)| (*id, *n)).collect();
            use orbiters_n4n0_core::names::{find, Found};
            out["found"] = match find(said, worlds.iter().map(|(id, n)| (*id, *n))) {
                Found::One(id) => match h.stays.iter().filter(|s| s.world_id == id).max_by_key(|s| s.start) {
                    Some(s) => json!({ "ref": id, "world": world_name(id), "date": mh::date(s.start), "hours": s.seconds.map(hours), "visits": h.stays.iter().filter(|t| t.world_id == id).count() }),
                    None => Value::Null,
                },
                Found::Several(ids) | Found::Close(ids) => {
                    out["did_you_mean"] = ids.iter().map(|id| json!(world_name(id))).collect();
                    Value::Null
                }
                Found::Nobody => Value::Null,
            };
        }
        HistoryAsk::TopPeople => {
            out["people"] = mh::top_people(h, since, LISTED)
                .iter()
                .map(|p| json!({ "ref": p.user_id, "name": data(&p.name, NAME_CHARS), "hours": hours(p.seconds), "times": p.meets, "last": mh::date(p.last) }))
                .collect();
        }
        HistoryAsk::PlayTime => {
            let (seconds, unknown) = mh::play_time(h, since);
            out["hours"] = json!(hours(seconds));
            out["visits"] = json!(h.stays.iter().filter(|s| s.start >= since).count());
            out["visits_without_length"] = json!(unknown);
        }
        HistoryAsk::WatchedWith => {
            use orbiters_n4n0_core::names::{find, Found};
            let said = subject.unwrap_or_default();
            let mut people: Vec<(&str, &str)> = h.met.iter().map(|m| (m.user_id.as_str(), m.name.as_str())).collect();
            people.sort();
            people.dedup_by(|a, b| a.0 == b.0);
            match find(said, people.iter().copied()) {
                Found::One(id) => {
                    out["person"] = json!(data(people.iter().find(|p| p.0 == id).map_or("", |p| p.1), NAME_CHARS));
                    out["videos"] = mh::watched_with(h, id, since)
                        .iter()
                        .take(LISTED)
                        .map(|w| json!({ "title": data(&w.title, NAME_CHARS), "video": video_source(&w.url), "world": data(&w.world, NAME_CHARS), "date": mh::date(w.at) }))
                        .collect();
                }
                Found::Several(ids) | Found::Close(ids) => {
                    out["did_you_mean"] = ids.iter().filter_map(|id| people.iter().find(|p| p.0 == *id)).map(|p| json!(data(p.1, NAME_CHARS))).collect();
                }
                Found::Nobody => out["person"] = Value::Null,
            }
        }
        // Answered from the friends' presence ([`online_soon`]), never from the owner's history.
        HistoryAsk::OnlineSoon => {}
        HistoryAsk::TopAvatars => {
            out["avatars"] = mh::top_avatars(h, since, LISTED)
                .iter()
                .map(|a| json!({ "ref": a.avatar_id, "name": data(&a.name, NAME_CHARS), "hours": (a.seconds > 0).then(|| hours(a.seconds)), "times": a.times, "last": mh::date(a.last) }))
                .collect();
        }
    }
    out
}

/// A friend for [`online_soon`]: id, name, online now.
pub(super) struct Friend<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub online: bool,
}

/// The local hour of the week `slot` (Monday 00:00 is 0) as the assistant is told it: a weekday and an hour.
fn weekday_hour(slot: usize) -> Value {
    const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"]; // i18n: not shown (keys for the assistant)
    json!({ "day": DAYS[(slot / 24) % 7], "hour": format!("{:02}:00", slot % 24) })
}

/// Who of `friends` might come online soon, from each one's past presence in the account's history (`presence`: a
/// friend's sessions and the stretches they were watched, from [`orbiters_core::history_store::Reader::raw`]). With
/// `subject`, the friend named only. A likelihood from habits, with how much was seen: never a promise.
pub(super) fn online_soon(
    friends: &[Friend<'_>],
    presence: &mut dyn FnMut(&str) -> Option<(Vec<orbiters_core::presence_history::Interval>, Vec<orbiters_core::presence_history::Interval>)>,
    subject: Option<&str>,
    now: i64,
    offset: &dyn Fn(i64) -> i32,
) -> Value {
    use orbiters_core::online_soon as os;
    use orbiters_n4n0_core::names::{find, Found};
    let mut out = json!({
        "ask": HistoryAsk::OnlineSoon.key(),
        "note": "A likelihood from each friend's past presence kept on this computer (the hours of the week they began playing, recent weeks counting more), never a promise. Say it as a chance, with how much was seen of them (evidence: little, some, much); a friend with little evidence is a guess.", // i18n: not shown
        "online_now": friends.iter().filter(|f| f.online).count(),
    });
    let chosen: Vec<&Friend<'_>> = match subject.map(str::trim).filter(|s| !s.is_empty()) {
        Some(said) => match find(said, friends.iter().map(|f| (f.id, f.name))) {
            Found::One(id) => friends.iter().filter(|f| f.id == id).collect(),
            Found::Several(ids) | Found::Close(ids) => {
                out["did_you_mean"] = ids.iter().filter_map(|id| friends.iter().find(|f| f.id == *id)).map(|f| json!(data(f.name, NAME_CHARS))).collect();
                return out;
            }
            Found::Nobody => {
                out["friend"] = Value::Null;
                return out;
            }
        },
        None => friends.iter().filter(|f| !f.online).collect(),
    };
    let mut rows: Vec<(f64, Value)> = Vec::new();
    for f in chosen {
        if f.online {
            rows.push((2.0, json!({ "ref": f.id, "name": data(f.name, NAME_CHARS), "online_now": true })));
            continue;
        }
        let Some((online, observed)) = presence(f.id) else { continue };
        let habit = os::learn(&online, &observed, now, offset);
        let evidence = os::evidence(&habit);
        let hour = habit.chance(now, 3600, offset);
        let three = habit.chance(now, 3 * 3600, offset);
        let mut row = json!({
            "ref": f.id,
            "name": data(f.name, NAME_CHARS),
            "chance_within_1_hour_percent": (hour * 100.0).round() as i64,
            "chance_within_3_hours_percent": (three * 100.0).round() as i64,
            "evidence": evidence,
        });
        if let Some((slot, share)) = habit.usual_start().filter(|(_, share)| *share >= 0.08) {
            row["usually_starts"] = weekday_hour(slot);
            row["usually_starts_share_percent"] = json!((share * 100.0).round() as i64);
        }
        rows.push((hour, row));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    out["friends"] = rows.into_iter().take(LISTED).map(|(_, v)| v).collect();
    out
}

/// What the assistant is told of a played video's link: a known site and the video's id there, nothing else. The link
/// itself stays on this computer (a signed link's query, a private server's address).
fn video_source(url: &str) -> Value {
    if let Some(id) = orbiters_core::video_history::youtube_id(url) {
        return json!({ "site": "youtube", "id": id }); // i18n: not shown (data for the assistant)
    }
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_ascii_lowercase();
    let host = host.trim_start_matches("www.").trim_start_matches("m.");
    let path = path.split(['?', '#']).next().unwrap_or("");
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    let safe = |s: &str, most: usize| !s.is_empty() && s.len() <= most && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let found = match host {
        "twitch.tv" => match (parts.next(), parts.next()) {
            (Some("videos"), Some(n)) if safe(n, 12) && n.chars().all(|c| c.is_ascii_digit()) => Some(("twitch", n.to_string())),
            (Some(channel), None) if safe(channel, 25) => Some(("twitch", channel.to_ascii_lowercase())),
            _ => None,
        },
        "vimeo.com" => parts.next().filter(|n| safe(n, 12) && n.chars().all(|c| c.is_ascii_digit())).map(|n| ("vimeo", n.to_string())),
        _ => None,
    };
    found.map_or(Value::Null, |(site, id)| json!({ "site": site, "id": id }))
}

impl Controller {
    /// The owner's history for the assistant ([`answer`]), read now from this computer's sources.
    pub(super) fn assistant_history(&self, ask: HistoryAsk, days: Option<u32>, subject: Option<&str>) -> Value {
        let days = days.unwrap_or_else(|| default_days(ask));
        let now = orbiters_core::visited::now() as i64;
        let since = now - days as i64 * 86_400;
        let s = self.view();
        let account = match &s.launcher.source {
            orbiters_core::launcher::Source::SignedIn { user_id, .. } if !user_id.is_empty() => Some(user_id.clone()),
            orbiters_core::launcher::Source::Database { account, .. } if !account.is_empty() => Some(account.clone()),
            _ => None,
        };
        if ask == HistoryAsk::OnlineSoon {
            use orbiters_core::launcher::Presence;
            let friends: Vec<Friend<'_>> = s.launcher.friends.iter().map(|f| Friend { id: &f.id, name: &f.name, online: f.presence != Presence::Offline }).collect();
            // Tests never read this computer's history.
            let mut reader = account.as_deref().filter(|_| !cfg!(test)).and_then(|a| orbiters_core::history_store::Reader::open(&orbiters_core::history_store::file(a), a));
            let mut presence = |id: &str| reader.as_mut().and_then(|r| r.raw(id, now).ok()).map(|raw| (raw.friend_sessions, raw.friend_observed));
            let offset = orbiters_core::presence_history::local_offsets(now);
            let mut out = online_soon(&friends, &mut presence, subject, now, &offset);
            // Who is here now comes first (batch 1260: asked who to join, the answer named only friends who might come later).
            if subject.is_none_or(|s| s.trim().is_empty()) {
                out["in_the_game_now"] = super::friend_watch::to_join(&s).into_iter().take(LISTED).collect();
                out["who_to_join"] = json!("If the owner asks who to join or play with: name those of in_the_game_now, never only those who might come later."); // i18n: not shown
            }
            return out;
        }
        // Tests never read this computer's VRCX or VRCNext.
        let local = if cfg!(test) { Vec::new() } else { mh::read_local(account.as_deref(), since) };
        let read: Vec<Source> = local.iter().map(|(s, _)| *s).collect();
        let visited = orbiters_core::visited::History::load(&orbiters_core::visited::history_file());
        let videos = orbiters_core::video_history::History::load(&orbiters_core::video_history::history_file());
        let worn = orbiters_core::avatar_history::own_record(&orbiters_core::avatar_history::record_path());
        let mut parts = vec![(Source::App, mh::app(&visited, &videos.videos, &worn, since))];
        parts.extend(local);
        let history = mh::merge(parts);
        // VRChat's own favourites, read for the account on show (Previous instances' stars).
        let favs = &s.world_favorites;
        let vrchat: Vec<(String, String)> = if favs.user.is_some() && favs.user == account {
            favs.worlds.iter().map(|f| (f.world.clone(), favs.groups.iter().find(|(tag, _)| *tag == f.group).map_or_else(|| f.group.clone(), |(_, n)| n.clone()))).collect()
        } else {
            Vec::new()
        };
        answer(&history, &read, ask, days, subject, &vrchat, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::my_history::{Coverage, Met, Stay};

    const W1: &str = "wrld_00000000-1201-4a00-8000-000000000001";
    const W2: &str = "wrld_00000000-1201-4a00-8000-000000000002";
    const KIRA: &str = "usr_00000000-1201-4a00-8000-00000000000a";
    const NOW: i64 = 1_796_000_000;

    fn made_up() -> History {
        let stay = |w: &str, name: &str, ago: i64, secs: Option<i64>| Stay { world_id: w.into(), world: name.into(), instance: String::new(), start: NOW - ago, seconds: secs, sources: vec![Source::Vrcx] };
        History {
            stays: vec![stay(W1, "Midnight Rooftop", 86_400 * 3, Some(7200)), stay(W1, "Midnight Rooftop", 86_400 * 10, Some(36_000)), stay(W2, "Moon Garden", 86_400, Some(1800)), stay(W2, "Moon Garden", 86_400 * 2, None), stay(W2, "Moon Garden", 86_400 * 4, None)],
            met: vec![Met { user_id: KIRA.into(), name: "Kira".into(), start: NOW - 86_400 * 3, seconds: 5400, source: Source::Vrcx }],
            coverage: vec![Coverage { source: Source::Vrcx, first: NOW - 86_400 * 200, last: NOW - 86_400 }],
            ..Default::default()
        }
    }

    /// "What's my favourite map?": the most time and the most visits apart, the favourites, and from when it knows.
    #[test]
    fn the_favourite_world_is_what_the_history_shows() {
        let v = answer(&made_up(), &[Source::Vrcx], HistoryAsk::TopWorlds, 90, None, &[(W2.into(), "Chill".into())], NOW);
        assert_eq!((v["worlds"][0]["world"].as_str(), v["worlds"][0]["hours"].as_f64(), v["worlds"][0]["visits"].as_u64()), (Some("Midnight Rooftop"), Some(12.0), Some(2)));
        assert_eq!(v["most_visited"]["world"], "Moon Garden", "the most visits said apart: {v}");
        assert_eq!((v["vrchat_favorites"][0]["world"].as_str(), v["vrchat_favorites"][0]["list"].as_str()), (Some("Moon Garden"), Some("Chill")));
        assert_eq!(v["sources"][0]["source"], "vrcx");
        assert_eq!(v["not_on_this_computer"], json!(["vrcnext"]), "a source missing is said");
        // A shorter period: only what falls in it.
        let week = answer(&made_up(), &[], HistoryAsk::TopWorlds, 7, None, &[], NOW);
        assert_eq!(week["worlds"][0]["hours"].as_f64(), Some(2.0));
        let play = answer(&made_up(), &[], HistoryAsk::PlayTime, 7, None, &[], NOW);
        assert_eq!((play["hours"].as_f64(), play["visits_without_length"].as_u64()), (Some(2.5), Some(2)));
        let last = answer(&made_up(), &[], HistoryAsk::LastVisit, 3650, Some("moon garden"), &[], NOW);
        assert_eq!(last["found"]["world"], "Moon Garden");
        let people = answer(&made_up(), &[], HistoryAsk::TopPeople, 90, None, &[], NOW);
        assert_eq!((people["people"][0]["name"].as_str(), people["people"][0]["hours"].as_f64()), (Some("Kira"), Some(1.5)));
        // Nothing logged at all: an empty list, never an error.
        let none = answer(&History::default(), &[], HistoryAsk::TopWorlds, 90, None, &[], NOW);
        assert_eq!(none["worlds"], json!([]));
    }

    /// A computer without VRCX or VRCNext (a Mac; tests never read this computer's): the app's own records answer, and the
    /// answer says the other sources are not there.
    #[test]
    fn this_app_s_own_records_answer_alone() {
        use orbiters_core::visited::{History as Visited, InstanceVisit, Run};
        const MINE: &str = "wrld_00000000-1201-4a00-8000-0000000000a3";
        let now = orbiters_core::visited::now();
        let mut visited = Visited::load(&orbiters_core::visited::history_file());
        visited.worlds.insert(MINE.into(), orbiters_core::visited::WorldVisits { name: Some("Lantern Pier".into()), visits: vec![now - 7200] });
        visited.runs.push(Run {
            log: "output_log_a3.txt".into(),
            started: now - 7300,
            joins: vec![InstanceVisit { world_id: MINE.into(), instance: "1".into(), at: now - 7200 }, InstanceVisit { world_id: W2.into(), instance: "2".into(), at: now - 3600 }],
        });
        visited.save(&orbiters_core::visited::history_file()).unwrap();
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let v = ctl.assistant_intent(&orbiters_n4n0_core::intents::Intent::MyHistory { ask: HistoryAsk::TopWorlds, days: Some(30), subject: None }, None, &Value::Null).unwrap();
        let pier = v["worlds"].as_array().unwrap().iter().find(|w| w["ref"] == MINE).cloned().unwrap_or_default();
        assert_eq!((pier["world"].as_str(), pier["hours"].as_f64()), (Some("Lantern Pier"), Some(1.0)), "{v}");
        assert_eq!(v["not_on_this_computer"], json!(["vrcx", "vrcnext"]));
        assert!(v["sources"].as_array().unwrap().iter().any(|s| s["source"] == "orbiters_n4n0"));
    }

    /// "What did I watch with Kira?": what goes to the assistant names the video by its site and id, never by its link (a
    /// signed link's token, a private server's address, a share link's tracking stay here).
    #[test]
    fn a_video_s_link_never_goes_to_the_assistant() {
        use orbiters_core::my_history::Watched;
        let mut h = made_up();
        let at = NOW - 86_400 * 3 + 600;
        let w = |url: &str, title: &str| Watched { at, url: url.into(), title: title.into(), world: "Midnight Rooftop".into() };
        h.watched = vec![
            w("https://example.invalid/watch?token=synthetic-secret", "Rooftop set"),
            w("https://www.youtube.com/watch?v=abcdefghijk&si=tracking-secret", "Lofi set"),
            w("https://www.twitch.tv/somechannel?referrer=private-secret", ""),
        ];
        let v = answer(&h, &[], HistoryAsk::WatchedWith, 30, Some("kira"), &[], NOW);
        let sent = serde_json::to_string(&v).unwrap();
        assert_eq!(v["videos"].as_array().map(Vec::len), Some(3), "{sent}");
        for kept_here in ["secret", "example.invalid", "token", "http", "?"] {
            assert!(!sent.contains(kept_here), "{kept_here} went out: {sent}");
        }
        let videos = v["videos"].as_array().unwrap();
        assert!(videos.iter().any(|x| x["video"] == json!({ "site": "youtube", "id": "abcdefghijk" }) && x["title"] == "Lofi set"));
        assert!(videos.iter().any(|x| x["video"] == json!({ "site": "twitch", "id": "somechannel" })));
        assert!(videos.iter().any(|x| x["video"].is_null() && x["title"] == "Rooftop set"));
    }

    /// Batch 1214 step 4: a friend who began playing at 20:00 on each of the last 60 days is the likeliest to come online
    /// within the hour at 19:30, with much evidence; a friend never seen begin is a low guess with little; one online now
    /// is said so; a name finds one friend.
    #[test]
    fn who_might_come_online_soon_is_said_as_a_chance_with_its_evidence() {
        use orbiters_core::presence_history::Interval;
        let utc = |_: i64| 0;
        let day0 = 1_796_342_400 - 61 * 86_400;
        let now = 1_796_342_400 + 19 * 3600 + 1800;
        let habit: Vec<Interval> = (0..61).map(|d| Interval { start: day0 + d * 86_400 + 20 * 3600, end: day0 + d * 86_400 + 23 * 3600 }).collect();
        let watched = vec![Interval { start: day0, end: now }];
        let friends = [
            Friend { id: KIRA, name: "Kira", online: false },
            Friend { id: "usr_00000000-1201-4a00-8000-00000000000b", name: "Moth", online: false },
            Friend { id: "usr_00000000-1201-4a00-8000-00000000000c", name: "Lark", online: true },
        ];
        let mut presence = |id: &str| Some(if id == KIRA { (habit.clone(), watched.clone()) } else { (Vec::new(), watched.clone()) });
        let v = online_soon(&friends, &mut presence, None, now, &utc);
        assert_eq!(v["online_now"], 1);
        let list = v["friends"].as_array().unwrap();
        assert_eq!(list[0]["name"], "Kira");
        assert_eq!(list[0]["evidence"], "much");
        // Each hour of the week has only its own weeks to judge from (8 here), drawn toward the friend's own rate: a
        // likelihood, its calibration measured on real history (examples/online_soon_eval.rs).
        assert!(list[0]["chance_within_1_hour_percent"].as_i64().unwrap() >= 25, "{v}");
        assert!(list[0]["chance_within_3_hours_percent"].as_i64().unwrap() >= 50, "{v}");
        assert_eq!(list[0]["usually_starts"]["hour"], "20:00");
        assert_eq!(list[1]["name"], "Moth");
        assert_eq!(list[1]["evidence"], "little");
        assert!(list[1]["chance_within_1_hour_percent"].as_i64().unwrap() <= 5, "{v}");
        assert!(!list.iter().any(|f| f["name"] == "Lark"), "online now: not in the list of who might come");
        let one = online_soon(&friends, &mut presence, Some("lark"), now, &utc);
        assert_eq!(one["friends"][0]["online_now"], true);
    }
}
