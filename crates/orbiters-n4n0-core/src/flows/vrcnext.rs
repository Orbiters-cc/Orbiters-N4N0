//! VRCNext's own flows ("Action Flow", batch 1237): its file read, one flow taken out of it or put into it, and what fits on both
//! sides ([`here`]: one of theirs as ours; [`there`]: one of ours as theirs). Moving one is [`super::moves`]'s.
//!
//! **It is another program's file.** Only the characters of the flow itself, and of a named switch it needs, are ever taken out or
//! put in; everything else stays character for character, what is not known here included. A file whose shape is not the one known
//! here is read as far as it goes, shown, and never written ([`Book::known`]).

pub mod here;
pub mod there;

use serde_json::{Map, Value};
use std::ops::Range;

/// What VRCNext itself keeps to: this many flows, this many actions in one (more, and it does not run), this many triggers over all
/// its flows (more, and none runs).
pub const FLOWS_MOST: usize = 4;
pub const ACTIONS_MOST: usize = 20;
pub const TRIGGERS_MOST: usize = 16;

/// The file's fields.
const FLOWS: &str = "Flows"; // i18n: not shown (another program's field)
const SWITCHES: &str = "Conditions"; // i18n: not shown (another program's field)
const TOP: [&str; 3] = [FLOWS, SWITCHES, "ConditionDefaults"]; // i18n: not shown (another program's fields)
const FLOW: [&str; 6] = ["Id", "Name", "Enabled", "Workspace", "CreatedAt", "UpdatedAt"]; // i18n: not shown (another program's fields)
/// The file of a VRCNext that has no flow yet.
const NEW: &str = "{\r\n  \"Flows\": [],\r\n  \"Conditions\": {},\r\n  \"ConditionDefaults\": {}\r\n}"; // i18n: not shown (a file)
const BOM: &[u8] = b"\xef\xbb\xbf";

/// One of VRCNext's flows.
#[derive(Clone, Debug, PartialEq)]
pub struct Theirs {
    pub id: String,
    pub name: String,
    pub on: bool,
    /// It, exactly as the file has it.
    pub raw: String,
    /// Its blocks that hang on nothing; none: its workspace is not one known here.
    roots: Option<Vec<Value>>,
    at: Range<usize>,
}

/// VRCNext's file.
#[derive(Clone, Debug)]
pub struct Book {
    text: String,
    bom: bool,
    pub flows: Vec<Theirs>,
    /// Its named switches, and which are on.
    pub switches: Vec<(String, bool)>,
    /// Whether its shape is the one known here: another is never written.
    pub known: bool,
}

impl Book {
    /// `bytes`: the file, or none when VRCNext has none yet.
    pub fn read(bytes: Option<&[u8]>) -> Book {
        let bytes = bytes.unwrap_or(NEW.as_bytes());
        let bom = bytes.starts_with(BOM);
        let text = std::str::from_utf8(if bom { &bytes[BOM.len()..] } else { bytes }).map(str::to_string);
        let mut book = Book { text: String::new(), bom, flows: Vec::new(), switches: Vec::new(), known: false };
        let Ok(text) = text else { return book };
        // What is looked for by place below is whole and closed: the reader says so first.
        if !matches!(serde_json::from_str::<Value>(&text), Ok(Value::Object(_))) {
            return book;
        }
        book.text = text;
        book.known = book.fill().is_some();
        book
    }

    /// Everything of it that is known; none: something is not as it should be.
    fn fill(&mut self) -> Option<()> {
        let text = std::mem::take(&mut self.text);
        let done = self.fill_from(&text);
        self.text = text;
        done
    }

    fn fill_from(&mut self, text: &str) -> Option<()> {
        let scan = Scan(text);
        let top = scan.members(scan.whole());
        let mut sound = only(&top, &TOP);
        let flows = top.iter().find(|(k, _)| k == FLOWS).map(|(_, at)| at.clone())?;
        if !text[flows.clone()].starts_with('[') {
            return None;
        }
        for at in scan.items(flows) {
            match flow(text, at) {
                Some((flow, whole)) => {
                    sound &= whole && !flow.id.is_empty() && !self.flows.iter().any(|f| f.id == flow.id);
                    self.flows.push(flow);
                }
                None => sound = false,
            }
        }
        for key in &TOP[1..] {
            let Some((_, at)) = top.iter().find(|(k, _)| k == key) else { continue };
            if !text[at.clone()].starts_with('{') {
                return None;
            }
            let all = scan.members(at.clone());
            sound &= !twice(&all);
            for (name, value) in all {
                let on = match &text[value] {
                    "true" => true,
                    "false" => false,
                    _ => {
                        sound = false;
                        continue;
                    }
                };
                if *key == SWITCHES {
                    self.switches.push((name, on));
                }
            }
        }
        sound.then_some(())
    }

    pub fn flow(&self, id: &str) -> Option<&Theirs> {
        self.flows.iter().find(|f| f.id == id)
    }

    pub fn switch(&self, name: &str) -> Option<bool> {
        self.switches.iter().find(|(n, _)| n == name).map(|(_, on)| *on)
    }

    /// How many triggers all its flows have.
    pub fn triggers(&self) -> usize {
        self.flows.iter().map(|f| f.triggers().len()).sum()
    }

    /// The file without the flow `id`, nothing else of it changed; none: it is not in it, or the file is not one to write.
    pub fn without(&self, id: &str) -> Option<Vec<u8>> {
        let at = self.flows.iter().position(|f| f.id == id).filter(|_| self.known)?;
        let span = |i: usize| self.flows[i].at.clone();
        let cut = if at + 1 < self.flows.len() {
            span(at).start..span(at + 1).start
        } else if at > 0 {
            span(at - 1).end..span(at).end
        } else {
            let list = self.list()?;
            list.start + 1..list.end - 1
        };
        let mut text = self.text.clone();
        text.replace_range(cut, "");
        self.checked(text, None, &[], Some(id))
    }

    /// The file with the flow `raw` last in it, and those of `switches` it does not have; nothing else of it changed. None: it is
    /// there already, or the file is not one to write.
    pub fn with(&self, raw: &str, switches: &[(String, bool)]) -> Option<Vec<u8>> {
        let (new, whole) = flow(raw, 0..raw.len())?;
        if !self.known || !whole || self.flow(&new.id).is_some() {
            return None;
        }
        let line = if self.text.contains("\r\n") { "\r\n" } else if self.text.contains('\n') { "\n" } else { "" };
        let ends = |depth: usize| if line.is_empty() { String::new() } else { format!("{line}{}", "  ".repeat(depth)) };
        let mut text = self.text.clone();
        // From the end of the file to its start, so that what is still to be put in keeps its place.
        let mut puts: Vec<(usize, String)> = Vec::new();
        let list = self.list()?;
        match self.flows.last() {
            Some(last) => {
                let first = self.flows[0].at.start;
                puts.push((last.at.end, format!(",{}{raw}", &self.text[list.start + 1..first])));
            }
            None => {
                // What stands between the empty brackets stays before it.
                puts.push((list.end - 1, format!("{}{raw}{}", ends(2), ends(1))));
            }
        }
        let missing: Vec<String> = switches.iter().filter(|(n, _)| self.switch(n).is_none()).map(|(n, on)| Some(format!("{}: {on}", serde_json::to_string(n).ok()?))).collect::<Option<_>>()?;
        if !missing.is_empty() {
            let scan = Scan(&self.text);
            let top = scan.members(scan.whole());
            let all = missing.join(&format!(",{}", ends(2)));
            match top.iter().find(|(k, _)| k == SWITCHES).map(|(_, at)| at.clone()) {
                Some(at) => match scan.members(at.clone()).last() {
                    Some((_, last)) => puts.push((last.end, format!(",{}{all}", ends(2)))),
                    None => puts.push((at.end - 1, format!("{}{all}{}", ends(2), ends(1)))),
                },
                None => puts.push((top.last()?.1.end, format!(",{}\"{SWITCHES}\": {{{}{all}{}}}", ends(1), ends(2), ends(1)))),
            }
        }
        puts.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        for (at, what) in puts {
            text.insert_str(at, &what);
        }
        self.checked(text, Some(raw), switches, None)
    }

    fn list(&self) -> Option<Range<usize>> {
        let scan = Scan(&self.text);
        scan.members(scan.whole()).into_iter().find(|(k, _)| k == FLOWS).map(|(_, at)| at)
    }

    /// `text` as the file's bytes, once it reads as this one with `put` in it or `gone` out of it and nothing else other.
    fn checked(&self, text: String, put: Option<&str>, switches: &[(String, bool)], gone: Option<&str>) -> Option<Vec<u8>> {
        let mut bytes = if self.bom { BOM.to_vec() } else { Vec::new() };
        bytes.extend_from_slice(text.as_bytes());
        let after = Book::read(Some(&bytes));
        let raw = |b: &Book| b.flows.iter().map(|f| f.raw.clone()).collect::<Vec<_>>();
        let mut wanted: Vec<String> = self.flows.iter().filter(|f| Some(f.id.as_str()) != gone).map(|f| f.raw.clone()).collect();
        wanted.extend(put.map(str::to_string));
        let mut on = self.switches.clone();
        on.extend(switches.iter().filter(|(n, _)| self.switch(n).is_none()).cloned());
        (after.known && raw(&after) == wanted && after.switches == on).then_some(bytes)
    }
}

/// The flow written at `at`, and whether it has nothing but what is known here; none: it is no flow.
fn flow(text: &str, at: Range<usize>) -> Option<(Theirs, bool)> {
    let raw = &text[at.clone()];
    let Ok(Value::Object(all)) = serde_json::from_str::<Value>(raw) else { return None };
    let scan = Scan(raw);
    let sound = only(&scan.members(scan.whole()), &FLOW) && all.get("Name").is_some_and(Value::is_string) && all.get("Enabled").is_some_and(Value::is_boolean);
    let word = |key: &str| all.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let roots = match all.get("Workspace") {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(Value::Object(w)) if w.is_empty() => Some(Vec::new()),
        Some(Value::Object(w)) => blocks(w),
        _ => None,
    };
    let on = all.get("Enabled") == Some(&Value::Bool(true));
    Some((Theirs { id: word("Id"), name: word("Name"), on, raw: raw.to_string(), roots, at }, sound)) // i18n: not shown (another program’s fields)
}

/// The flow `raw`, on or off, nothing else of it changed.
pub fn turned(raw: &str, on: bool) -> String {
    let scan = Scan(raw);
    let mut out = raw.to_string();
    if let Some((_, at)) = scan.members(scan.whole()).into_iter().find(|(k, _)| k == "Enabled") {
        out.replace_range(at, if on { "true" } else { "false" });
    }
    out
}

/// How many triggers the flow `raw` has.
pub fn triggers(raw: &str) -> usize {
    flow(raw, 0..raw.len()).map_or(0, |(f, _)| f.triggers().len())
}

/// The blocks of a workspace that hang on nothing: `{"blocks": {"languageVersion": 0, "blocks": […]}}` and nothing beside it.
fn blocks(workspace: &Map<String, Value>) -> Option<Vec<Value>> {
    let inner = workspace.get("blocks").filter(|_| workspace.len() == 1)?.as_object()?;
    let version = inner.get("languageVersion").and_then(Value::as_i64) == Some(0);
    inner.get("blocks").filter(|_| version && inner.len() == 2)?.as_array().cloned()
}

/// Whether `all` has each name once and none but `known`. VRCNext reads names in any case; it writes them in this one.
fn only(all: &[(String, Range<usize>)], known: &[&str]) -> bool {
    !twice(all) && all.iter().all(|(k, _)| known.contains(&k.as_str()))
}

fn twice(all: &[(String, Range<usize>)]) -> bool {
    all.iter().enumerate().any(|(i, (k, _))| all[..i].iter().any(|(o, _)| o == k))
}

/// Where the parts of a text that is JSON ([`Book::read`] made sure) begin and end.
struct Scan<'a>(&'a str);

impl Scan<'_> {
    fn whole(&self) -> Range<usize> {
        let start = self.blank(0);
        start..self.value(start)
    }

    fn at(&self, i: usize) -> u8 {
        self.0.as_bytes().get(i).copied().unwrap_or(b'}')
    }

    fn blank(&self, mut i: usize) -> usize {
        while self.0.as_bytes().get(i).is_some_and(|b| b.is_ascii_whitespace()) {
            i += 1;
        }
        i
    }

    /// The end of the text in quotes that starts at `i`.
    fn quoted(&self, mut i: usize) -> usize {
        let b = self.0.as_bytes();
        i += 1;
        while i < b.len() && b[i] != b'"' {
            i += if b[i] == b'\\' { 2 } else { 1 };
        }
        (i + 1).min(b.len())
    }

    /// The end of the value that starts at `i`.
    fn value(&self, mut i: usize) -> usize {
        let b = self.0.as_bytes();
        let mut depth = 0usize;
        while i < b.len() {
            match b[i] {
                b'"' => {
                    i = self.quoted(i);
                    if depth == 0 {
                        return i;
                    }
                    continue;
                }
                b'{' | b'[' => depth += 1,
                b'}' | b']' if depth <= 1 => return i + depth,
                b'}' | b']' => depth -= 1,
                b',' if depth == 0 => return i,
                c if depth == 0 && c.is_ascii_whitespace() => return i,
                _ => {}
            }
            i += 1;
        }
        i
    }

    /// The names and values of the object at `at`.
    fn members(&self, at: Range<usize>) -> Vec<(String, Range<usize>)> {
        let mut out = Vec::new();
        let mut i = self.blank(at.start + 1);
        while i < at.end && self.at(i) == b'"' {
            let end = self.quoted(i);
            let name = serde_json::from_str(&self.0[i..end]).unwrap_or_default();
            // Past the colon.
            let from = self.blank(self.blank(end) + 1);
            let to = self.value(from);
            out.push((name, from..to));
            i = self.blank(to);
            if self.at(i) == b',' {
                i = self.blank(i + 1);
            }
        }
        out
    }

    /// The things in the list at `at`.
    fn items(&self, at: Range<usize>) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut i = self.blank(at.start + 1);
        while i < at.end - 1 {
            let to = self.value(i);
            out.push(i..to);
            i = self.blank(to);
            if self.at(i) == b',' {
                i = self.blank(i + 1);
            }
        }
        out
    }
}

/// A block, as VRCNext keeps it.
#[derive(Clone, Copy)]
struct Block<'a>(&'a Map<String, Value>);

impl<'a> Block<'a> {
    fn of(value: &'a Value) -> Option<Self> {
        value.as_object().map(Block)
    }

    fn kind(self) -> &'a str {
        self.0.get("type").and_then(Value::as_str).unwrap_or_default()
    }

    fn field(self, name: &str) -> Option<&'a Value> {
        self.0.get("fields")?.get(name)
    }

    fn text(self, name: &str) -> &'a str {
        self.field(name).and_then(Value::as_str).unwrap_or_default()
    }

    /// A tick, however it was kept.
    fn ticked(self, name: &str) -> bool {
        matches!(self.field(name), Some(Value::Bool(true))) || self.text(name) == "TRUE"
    }

    fn number(self, name: &str) -> Option<f64> {
        match self.field(name)? {
            Value::String(s) => s.trim().parse().ok(),
            v => v.as_f64(),
        }
    }

    fn input(self, name: &str) -> Option<Block<'a>> {
        Block::of(self.0.get("inputs")?.get(name)?.get("block")?)
    }

    fn next(self) -> Option<Block<'a>> {
        Block::of(self.0.get("next")?.get("block")?)
    }

    /// It and those that follow it.
    fn chain(self) -> Vec<Block<'a>> {
        std::iter::successors(Some(self), |b| b.next()).collect()
    }
}

/// What a trigger's name starts with.
const TRIGGER: &str = "af_trigger_"; // i18n: not shown (another program's word)

impl Theirs {
    /// What starts it, each with what it does under it.
    fn triggers(&self) -> Vec<Block<'_>> {
        let roots = self.roots.iter().flatten().filter_map(Block::of);
        roots.flat_map(Block::chain).filter(|b| b.kind().starts_with(TRIGGER)).collect()
    }

    /// Whether blocks lie in it that hang on nothing: they do nothing there.
    pub fn loose(&self) -> bool {
        self.roots.iter().flatten().filter_map(Block::of).any(|b| !b.kind().starts_with(TRIGGER))
    }

    /// The named switches it looks at or turns.
    pub fn switches(&self) -> Vec<String> {
        fn walk(v: &Value, out: &mut Vec<String>) {
            match v {
                Value::Object(o) => {
                    let b = Block(o);
                    if matches!(b.kind(), "af_get_condition" | "af_set_condition") {
                        let name = b.text("NAME").to_string();
                        if !name.is_empty() && !out.contains(&name) {
                            out.push(name);
                        }
                    }
                    o.values().for_each(|v| walk(v, out));
                }
                Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
                _ => {}
            }
        }
        let mut out = Vec::new();
        self.roots.iter().flatten().for_each(|r| walk(r, &mut out));
        out
    }
}

#[cfg(test)]
#[path = "vrcnext/tests.rs"]
pub(crate) mod tests;
