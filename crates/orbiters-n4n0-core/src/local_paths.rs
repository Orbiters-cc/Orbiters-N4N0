//! What the assistant's requests to Orbiters never carry: a path of this computer (`C:\Users\…`, `\\server\share\…`,
//! `/Users/…`, `/home/…`). The app's tools give the model opaque references for the files they list (the runtime's
//! `cited::LOCAL`); this is the last look before a request leaves, over everything the app wrote into it (the tools'
//! results, errors included, and the summary of the moment), so a path an error or a note carries goes no further either.
//! The person's own words and the conversation Orbiters already holds are not rewritten.

use serde_json::Value;
use std::borrow::Cow;

/// What a path is replaced with.
pub const REPLACED: &str = "(a file on this computer)"; // i18n: not shown (the model's)

/// Ends a path whatever comes after (a quote, a line's end, what file names cannot hold).
fn ends(c: char) -> bool {
    matches!(c, '"' | '\'' | '`' | '<' | '>' | '|' | '*' | '?' | '\n' | '\r' | '\t') || c.is_control()
}

fn separator(c: char) -> bool {
    c == '\\' || c == '/'
}

/// Whether a path may start at `i`: at the start, or after something that is not part of a word or of a longer address.
fn free_before(chars: &[char], i: usize) -> bool {
    i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '.' || chars[i - 1] == '-')
}

/// The length of the path's start at `i` (its drive, its server, its home folder), when one starts there.
fn start_at(chars: &[char], i: usize) -> Option<usize> {
    if !free_before(chars, i) {
        return None;
    }
    let at = |k: usize| chars.get(i + k).copied();
    // A drive: `C:\` or `C:/` (also inside `file:///C:/…`).
    if at(0).is_some_and(|c| c.is_ascii_alphabetic()) && at(1) == Some(':') && at(2).is_some_and(separator) {
        return Some(3);
    }
    // A share: `\\server\…` (also as JSON writes it, `\\\\server\\…`): two backslashes or more, a name, a backslash.
    let slashes = chars[i..].iter().take_while(|c| **c == '\\').count();
    if slashes >= 2 {
        let name = chars[i + slashes..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '$')).count();
        if name > 0 && chars.get(i + slashes + name) == Some(&'\\') {
            return Some(slashes);
        }
    }
    // A home folder elsewhere: `/Users/<name>` (macOS), `/home/<name>`.
    for home in ["/Users/", "/home/"] {
        let h: Vec<char> = home.chars().collect();
        if chars[i..].starts_with(&h) && chars.get(i + h.len()).is_some_and(|c| c.is_alphanumeric()) {
            return Some(h.len());
        }
    }
    None
}

/// Where the path that starts at `i` (its start `start` long) ends: over its folders and its file's name, spaces included
/// while the next word still has a folder's separator in it.
fn end_of(chars: &[char], i: usize, start: usize) -> usize {
    let mut j = i + start;
    loop {
        while j < chars.len() && !ends(chars[j]) && chars[j] != ' ' {
            // JSON's `\"` ends it before its backslash (the text stays JSON).
            if chars[j] == '\\' && chars.get(j + 1) == Some(&'"') {
                return j;
            }
            // `…\a.png: denied`, `…\a.png, then`: the sentence goes on (no file name has a colon; a comma there ends it).
            if matches!(chars[j], ':' | ',') && chars.get(j + 1).is_none_or(|c| *c == ' ' || ends(*c)) {
                return j;
            }
            j += 1;
        }
        if j < chars.len() && chars[j] == ' ' {
            let word = chars[j + 1..].iter().copied().take_while(|c| *c != ' ' && !ends(*c)).collect::<Vec<char>>();
            if !word.is_empty() && word.iter().any(|c| separator(*c)) {
                j += 1;
                continue;
            }
        }
        return j;
    }
}

/// `text` with every path of this computer in it replaced by [`REPLACED`].
pub fn without_local_paths(text: &str) -> Cow<'_, str> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Option<String> = None;
    let mut i = 0;
    let mut copied = 0;
    while i < chars.len() {
        if let Some(start) = start_at(&chars, i) {
            let end = end_of(&chars, i, start);
            let o = out.get_or_insert_with(String::new);
            o.extend(&chars[copied..i]);
            o.push_str(REPLACED);
            i = end;
            copied = end;
            continue;
        }
        i += 1;
    }
    match out {
        None => Cow::Borrowed(text),
        Some(mut o) => {
            o.extend(&chars[copied..]);
            Cow::Owned(o)
        }
    }
}

/// Every text in `value` (its keys too) without paths of this computer.
pub fn scrub(value: &mut Value) {
    match value {
        Value::String(s) => {
            if let Cow::Owned(clean) = without_local_paths(s) {
                *s = clean;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(scrub),
        Value::Object(map) => {
            let dirty = map.keys().any(|k| matches!(without_local_paths(k), Cow::Owned(_)));
            if dirty {
                let old = std::mem::take(map);
                for (k, v) in old {
                    map.insert(without_local_paths(&k).into_owned(), v);
                }
            }
            map.values_mut().for_each(scrub);
        }
        _ => {}
    }
}

/// A tool's result as it is sent (JSON text, or plain words): without paths of this computer, as JSON again when it was.
pub fn scrub_result(content: &str) -> String {
    // Nothing like a path in it (as JSON writes one, too): as it is, byte for byte.
    if let Cow::Borrowed(_) = without_local_paths(content) {
        return content.to_string();
    }
    match serde_json::from_str::<Value>(content) {
        Ok(mut v) if v.is_object() || v.is_array() => {
            scrub(&mut v);
            v.to_string()
        }
        _ => without_local_paths(content).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn paths_of_this_computer_are_replaced_and_nothing_else() {
        let r = REPLACED;
        assert_eq!(without_local_paths(r"C:\Users\Someone\Pictures\VRChat\2026-11\VRChat_x.png"), r);
        assert_eq!(without_local_paths("Could not read D:/Unity/My Avatar/Assets/a.prefab: denied"), format!("Could not read {r}: denied"));
        assert_eq!(without_local_paths(r"open C:\Users\Some One\My Pictures\x.png now"), format!("open {r} now"), "spaces inside, while the next word is a folder");
        assert_eq!(without_local_paths(r"\\nas\share\pictures\a.png"), r);
        assert_eq!(without_local_paths("/Users/someone/Pictures/a.png and /home/someone/x"), format!("{r} and {r}"));
        assert_eq!(without_local_paths("file:///C:/Users/x/v.mp4"), format!("file:///{r}"));
        // Not paths: web addresses, times, ratios, words with colons, a folder's name alone.
        for kept in ["https://www.youtube.com/watch?v=abc", "http://example.com/home/user/a", "at 12:30, 16:9", "VRChat_2026-11-28.png", "Pictures", "a:b", "wrld_1:123~region(eu)"] {
            assert!(matches!(without_local_paths(kept), Cow::Borrowed(_)), "{kept}");
        }
        assert!(matches!(without_local_paths("plain words"), Cow::Borrowed(_)));
    }

    #[test]
    fn a_tool_result_stays_json_without_its_paths() {
        let v = json!({ "items": [{ "ref": "local-1", "world": "Rooftop Bar", "error": "C:\\Users\\Someone\\a.png: gone" }], "C:\\key": 1 });
        let sent = scrub_result(&v.to_string());
        let back: Value = serde_json::from_str(&sent).unwrap();
        assert_eq!(back["items"][0]["world"], "Rooftop Bar");
        assert_eq!(back["items"][0]["error"], format!("{REPLACED}: gone"));
        assert!(!sent.contains("Someone") && !sent.contains("C:"), "{sent}");
        // JSON cut short (a long result's end) or plain words: the text itself.
        let cut = &v.to_string()[..60];
        assert!(!scrub_result(cut).contains("Someone"), "{}", scrub_result(cut));
        assert_eq!(scrub_result("No such item."), "No such item.");
    }
}
