//! Unity's text serialization (scenes, prefabs, materials, `.meta` files): a YAML subset Unity writes the same way
//! every time. A file is a list of documents, each `--- !u!<class ID> &<file ID>` (and ` stripped` for an object that
//! only stands for one in a prefab instance) over one object; inside, two-space block mappings, sequences whose dashes
//! sit at their key's own indentation, flow mappings for references and vectors (`{fileID: 0, guid: …, type: 3}`,
//! `{x: 0, y: 1, z: 0}`) that may wrap onto the next lines, and plain scalars that Unity also wraps when long.
//!
//! A general YAML library would choke on the `!u!` tags and is far slower than needed on multi-megabyte avatar
//! prefabs: this reads only that subset, and only the documents asked for ([`documents`] splits a file without
//! parsing it). Anything it does not understand becomes a string or is skipped; it never panics on odd input.

use std::borrow::Cow;
use std::io::{self, BufRead, Read as _};
use std::ops::Range;

/// One object of a Unity file, not parsed yet.
#[derive(Clone, Copy, Debug)]
pub struct Doc<'a> {
    pub class: u32,
    pub id: i64,
    /// Stands for an object of a prefab instance (only its links to it are written).
    pub stripped: bool,
    /// Everything after the document's header line: the object's type name, then its fields.
    pub body: &'a str,
}

impl<'a> Doc<'a> {
    /// The object's fields (under its type name).
    pub fn parse(&self) -> Value {
        fields(self.body)
    }

    /// Whether the body holds `needle` (a quick test before parsing).
    pub fn mentions(&self, needle: &str) -> bool {
        self.body.contains(needle)
    }
}

fn fields(body: &str) -> Value {
    match parse(body) {
        Value::Map(mut m) if m.len() == 1 => m.pop().map(|(_, v)| v).unwrap_or(Value::Null),
        v => v,
    }
}

/// What a document's header line starts with.
const HEADER: &str = "--- !u!";

/// Whether `text` is a Unity text file (an asset saved in binary starts otherwise).
pub fn is_text(text: impl AsRef<[u8]>) -> bool {
    text.as_ref().starts_with(b"%YAML") || text.as_ref().starts_with(HEADER.as_bytes())
}

/// The documents of a Unity file, in order. Lines before the first document (`%YAML`, `%TAG`) are skipped.
pub fn documents(text: &str) -> Vec<Doc<'_>> {
    let mut out = Vec::new();
    let mut start: Option<(u32, i64, bool, usize)> = None;
    let mut pos = 0;
    let bytes = text.as_bytes();
    while pos < bytes.len() {
        let end = memchr_newline(bytes, pos);
        let line = &text[pos..end];
        if line.starts_with(HEADER) {
            if let Some((class, id, stripped, body)) = start.take() {
                out.push(Doc { class, id, stripped, body: &text[body..pos] });
            }
            start = header(line).map(|(c, i, s)| (c, i, s, (end + 1).min(text.len())));
        }
        pos = end + 1;
    }
    if let Some((class, id, stripped, body)) = start {
        out.push(Doc { class, id, stripped, body: &text[body.min(text.len())..] });
    }
    out
}

/// [`documents`] of a file too large to be held whole: `take` is given each (its class, its ID, whether it is stripped), its body to
/// keep if it wants it, and says whether to go on. Only that one is in memory, and no more of it than `room` says for its header (0:
/// it is passed over). Of the rest of a larger one, which `take` is told of with a `false`, only those of `words` that are in it are
/// left, at the end of the body.
pub fn each<E: From<io::Error>>(
    from: &mut impl BufRead,
    room: impl Fn((u32, i64, bool)) -> usize,
    words: &[&str],
    mut take: impl FnMut((u32, i64, bool), &mut String, bool) -> Result<bool, E>,
) -> Result<(), E> {
    /// Memory kept from one body for the next.
    const ROOM: usize = 16 << 20;
    let mut head = None;
    let (mut body, mut rest) = (Vec::new(), None::<Rest>);
    // Each turn begins at the start of a line.
    loop {
        let first = from.fill_buf()?.first().copied();
        let into = rest.as_mut().map_or(&mut body, |rest| &mut rest.text);
        let line = into.len();
        if first == Some(b'-') {
            from.by_ref().take(HEADER.len() as u64).read_until(b'\n', into)?;
        }
        if first.is_none() || &into[line..] == HEADER.as_bytes() {
            into.truncate(line);
            if let Some((head, _)) = head.take() {
                let whole = rest.is_none();
                if let Some(mut rest) = rest.take() {
                    rest.look(words);
                    words.iter().zip(rest.found).filter(|(_, found)| *found).for_each(|(word, _)| body.extend(word.bytes()));
                }
                let mut text = String::from_utf8(body).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
                if !take(head, &mut text, whole)? {
                    return Ok(());
                }
                body = text.into_bytes();
                body.clear();
                body.shrink_to(ROOM);
            }
            if first.is_none() {
                return Ok(());
            }
            let mut line = HEADER.as_bytes().to_vec();
            from.read_until(b'\n', &mut line)?;
            head = header(&String::from_utf8_lossy(&line)).map(|head| (head, room(head))).filter(|&(_, room)| room > 0);
            continue;
        }
        let ended = into.len() > line && into.last() == Some(&b'\n');
        let Some((_, room)) = head else {
            if !ended {
                from.skip_until(b'\n')?;
            }
            body.clear();
            continue;
        };
        if let Some(rest) = &mut rest {
            rest.pass(from, ended, words)?;
            continue;
        }
        if !ended {
            from.by_ref().take((room.saturating_sub(body.len()) as u64).saturating_add(1)).read_until(b'\n', &mut body)?;
        }
        if body.len() > room {
            let mut end = room;
            while end > 0 && body[end] & 0xc0 == 0x80 {
                end -= 1;
            }
            let mut passed = Rest { text: body[end.saturating_sub(Rest::LONGEST)..].to_vec(), found: vec![false; words.len()] };
            passed.pass(from, body.last() == Some(&b'\n'), words)?;
            rest = Some(passed);
            body.truncate(end);
        }
    }
}

/// What of a body there is no room for.
struct Rest {
    /// The last of it, not looked through yet.
    text: Vec<u8>,
    found: Vec<bool>,
}

impl Rest {
    /// No word is longer: so much is looked at again with what comes after it.
    const LONGEST: usize = 64;

    /// To the end of the line.
    fn pass(&mut self, from: &mut impl BufRead, mut ended: bool, words: &[&str]) -> io::Result<()> {
        const PIECE: usize = 1 << 20;
        while !ended {
            ended = from.by_ref().take(PIECE as u64).read_until(b'\n', &mut self.text)? == 0 || self.text.last() == Some(&b'\n');
            if self.text.len() > PIECE {
                self.look(words);
            }
        }
        // (Short lines are whole before they come here.)
        if self.text.len() > PIECE {
            self.look(words);
        }
        Ok(())
    }

    fn look(&mut self, words: &[&str]) {
        let text = String::from_utf8_lossy(&self.text);
        for (found, word) in self.found.iter_mut().zip(words) {
            *found = *found || text.contains(word);
        }
        self.text.drain(..self.text.len().saturating_sub(Self::LONGEST));
    }
}

/// Where in a file each object of `class` begins, by its ID, in order.
pub fn places(from: &mut impl BufRead, class: u32) -> io::Result<Vec<(i64, u64)>> {
    let (mut found, mut at, mut line) = (vec![], 0, vec![]);
    while let Some(&first) = from.fill_buf()?.first() {
        let start = at;
        line.clear();
        if first == b'-' {
            // (Longer than any header.)
            at += from.by_ref().take(256).read_until(b'\n', &mut line)? as u64;
            found.extend(header(&String::from_utf8_lossy(&line)).filter(|head| head.0 == class).map(|head| (head.1, start)));
        }
        if line.last() != Some(&b'\n') {
            at += from.skip_until(b'\n')? as u64;
        }
    }
    Ok(found)
}

/// A prefab instance. What it changes of the prefab can be hundreds of megabytes, and is six times that once parsed: it stays text,
/// and each change is parsed when it is looked at.
#[derive(Debug)]
pub struct Instance {
    /// All of it but the changes.
    pub fields: Value,
    text: String,
    changes: Option<Range<usize>>,
}

impl Instance {
    pub fn new(mut body: String) -> Self {
        let Some(changes) = changes(&body) else {
            return Self { fields: fields(&body), text: String::new(), changes: None };
        };
        let fields = fields(&[&body[..changes.start], &body[changes.end..]].concat());
        body.shrink_to_fit();
        Self { fields, text: body, changes: Some(changes) }
    }

    /// Calls `each` with every change, in order, as long as it goes well.
    pub fn changes<E>(&self, mut each: impl FnMut(&Value) -> Result<(), E>) -> Result<(), E> {
        let Some(range) = self.changes.clone() else {
            return self.fields.at(&["m_Modification", "m_Modifications"]).items().iter().try_for_each(each);
        };
        let mut rest = &self.text[range];
        while !rest.is_empty() {
            let (one, after) = rest.split_at(rest.find("\n    - ").map_or(rest.len(), |at| at + 1));
            parse(one).items().iter().try_for_each(&mut each)?;
            rest = after;
        }
        Ok(())
    }
}

/// Where the items of `m_Modification.m_Modifications` are in a prefab instance's text. None: not written the way Unity writes them,
/// to be parsed with the rest.
fn changes(body: &str) -> Option<Range<usize>> {
    let (mut end, mut above, mut found, mut items) = (0, None, None, false);
    for whole in body.split_inclusive('\n') {
        let start = end;
        end += whole.len();
        let Some((indent, line)) = meaning(whole.trim_end_matches('\n')) else { continue };
        let Some((first, last)) = found else {
            let (key, value) = key_split(line)?;
            match (indent, above) {
                (0, None) if value.is_empty() => above = Some(""),
                (2, Some(_)) if value.is_empty() || key != "m_Modification" => above = Some(key),
                (4, Some("m_Modification")) => found = (key == "m_Modifications" && value.is_empty()).then_some((end, None)),
                _ => return None,
            }
            continue;
        };
        match indent {
            0 => return None,
            _ if last.is_some() => {}
            1 | 3 => return None,
            4 if is_item(line) => {
                key_split(line.strip_prefix("- ")?).filter(|_| !line.starts_with("-  "))?;
                items = true;
            }
            2 | 4 => found = Some((first, Some(start))),
            // (What is under no item, and what would end the list for the parser.)
            _ if !items || indent == 5 || indent == 6 && (is_item(line) || key_split(line).is_none()) => return None,
            _ => {}
        }
    }
    found.map(|(first, last)| first..last.unwrap_or(end))
}

fn memchr_newline(bytes: &[u8], from: usize) -> usize {
    bytes[from..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |p| from + p)
}

/// `--- !u!4 &123 stripped` → (4, 123, true).
fn header(line: &str) -> Option<(u32, i64, bool)> {
    let rest = line.strip_prefix("--- !u!")?;
    let mut parts = rest.split_whitespace();
    let class = parts.next()?.parse().ok()?;
    let id = parts.next()?.strip_prefix('&')?.parse().ok()?;
    let stripped = parts.any(|p| p == "stripped");
    Some((class, id, stripped))
}

/// A parsed value: Unity writes only strings, mappings (in order) and sequences.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Null,
    Str(String),
    Map(Vec<(String, Value)>),
    Seq(Vec<Value>),
    /// Raw bytes (a binary serialized file's byte arrays; see [`super::serialized`]).
    Bytes(Vec<u8>),
}

/// A reference to an object: in the same file (`guid` none) or in the asset whose GUID it names.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ref {
    pub file_id: i64,
    pub guid: Option<String>,
}

impl Ref {
    pub fn is_null(&self) -> bool {
        self.file_id == 0 && self.guid.is_none()
    }
}

static NULL: Value = Value::Null;

impl Value {
    /// A mapping's value at `key` (`Null` when it is not one or has none).
    pub fn get(&self, key: &str) -> &Value {
        match self {
            Value::Map(m) => m.iter().find(|(k, _)| k == key).map_or(&NULL, |(_, v)| v),
            _ => &NULL,
        }
    }

    /// Follows a path of keys.
    pub fn at(&self, path: &[&str]) -> &Value {
        path.iter().fold(self, |v, k| v.get(k))
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn str_or<'a>(&'a self, otherwise: &'a str) -> &'a str {
        self.as_str().unwrap_or(otherwise)
    }

    pub fn as_f32(&self) -> Option<f32> {
        self.as_str().and_then(|s| s.trim().parse::<f32>().ok()).filter(|v| v.is_finite())
    }

    pub fn f32_or(&self, otherwise: f32) -> f32 {
        self.as_f32().unwrap_or(otherwise)
    }

    pub fn as_i64(&self) -> Option<i64> {
        let s = self.as_str()?.trim();
        s.parse::<i64>().ok().or_else(|| s.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| v as i64))
    }

    pub fn as_bool(&self) -> Option<bool> {
        self.as_i64().map(|v| v != 0)
    }

    pub fn entries(&self) -> &[(String, Value)] {
        match self {
            Value::Map(m) => m,
            _ => &[],
        }
    }

    pub fn items(&self) -> &[Value] {
        match self {
            Value::Seq(s) => s,
            _ => &[],
        }
    }

    /// `{fileID: …, guid: …}` as a reference.
    pub fn as_ref(&self) -> Option<Ref> {
        let file_id = self.get("fileID").as_i64()?;
        let guid = self.get("guid").as_str().filter(|g| !g.is_empty() && g.bytes().any(|b| b != b'0')).map(str::to_ascii_lowercase);
        Some(Ref { file_id, guid })
    }

    /// `{x: …, y: …, z: …}`.
    pub fn vec3(&self) -> Option<[f32; 3]> {
        Some([self.get("x").as_f32()?, self.get("y").as_f32()?, self.get("z").as_f32()?])
    }

    /// `{x: …, y: …, z: …, w: …}`.
    pub fn quat(&self) -> Option<[f32; 4]> {
        Some([self.get("x").as_f32()?, self.get("y").as_f32()?, self.get("z").as_f32()?, self.get("w").as_f32()?])
    }

    /// `{r: …, g: …, b: …, a: …}`.
    pub fn color(&self) -> Option<[f32; 4]> {
        Some([self.get("r").as_f32()?, self.get("g").as_f32()?, self.get("b").as_f32()?, self.get("a").as_f32().unwrap_or(1.0)])
    }

    /// `{x: …, y: …}`.
    pub fn vec2(&self) -> Option<[f32; 2]> {
        Some([self.get("x").as_f32()?, self.get("y").as_f32()?])
    }
}

/// A line's indentation and what is written on it; none when that says nothing.
fn meaning(line: &str) -> Option<(usize, &str)> {
    let l = line.trim_end_matches('\r');
    let t = l.trim_start_matches(' ');
    let nothing = t.is_empty() || t.starts_with('#') || t.starts_with('%') || t.starts_with("--- ");
    (!nothing).then_some((l.len() - t.len(), t))
}

struct Line<'a> {
    indent: usize,
    text: Cow<'a, str>,
}

/// Parses a block of Unity YAML (a document's body, a `.meta` file).
pub fn parse(text: &str) -> Value {
    let mut lines: Vec<Line> = text.lines().filter_map(meaning).map(|(indent, t)| Line { indent, text: Cow::Borrowed(t) }).collect();
    let mut i = 0;
    let Some(first) = lines.first() else { return Value::Null };
    let indent = first.indent;
    block(&mut lines, &mut i, indent, 0)
}

const MAX_DEPTH: usize = 64;

fn is_item(t: &str) -> bool {
    t == "-" || t.starts_with("- ")
}

fn block(lines: &mut [Line], i: &mut usize, indent: usize, depth: usize) -> Value {
    if *i >= lines.len() || depth > MAX_DEPTH {
        return Value::Null;
    }
    if is_item(&lines[*i].text) {
        sequence(lines, i, indent, depth)
    } else {
        mapping(lines, i, indent, depth)
    }
}

fn sequence(lines: &mut [Line], i: &mut usize, indent: usize, depth: usize) -> Value {
    let mut out = Vec::new();
    while *i < lines.len() && lines[*i].indent == indent && is_item(&lines[*i].text) {
        let written = &lines[*i].text[1..];
        let gap = written.len() - written.trim_start_matches(' ').len();
        let rest = match std::mem::take(&mut lines[*i].text) {
            Cow::Borrowed(t) => Cow::Borrowed(&t[gap + 1..]),
            Cow::Owned(t) => Cow::Owned(t[gap + 1..].to_string()),
        };
        if rest.is_empty() {
            *i += 1;
            if *i < lines.len() && lines[*i].indent > indent {
                let inner = lines[*i].indent;
                out.push(block(lines, i, inner, depth + 1));
            } else {
                out.push(Value::Null);
            }
        } else if is_item(&rest) || key_split(&rest).is_some() {
            // `- key: value` (and further keys under it): a mapping whose first line is this one.
            let inner = indent + 1 + gap;
            lines[*i] = Line { indent: inner, text: rest };
            out.push(block(lines, i, inner, depth + 1));
        } else {
            *i += 1;
            out.push(scalar_with_continuation(lines, i, indent, &rest));
        }
    }
    Value::Seq(out)
}

fn mapping(lines: &mut [Line], i: &mut usize, indent: usize, depth: usize) -> Value {
    let mut out = Vec::new();
    while *i < lines.len() && lines[*i].indent == indent && !is_item(&lines[*i].text) {
        let line = std::mem::take(&mut lines[*i].text);
        *i += 1;
        // (Not a key, a stray line: skipped.)
        let Some((key, value)) = key_split(&line) else { continue };
        let v = if value.is_empty() {
            if *i < lines.len() && lines[*i].indent > indent {
                let inner = lines[*i].indent;
                block(lines, i, inner, depth + 1)
            } else if *i < lines.len() && lines[*i].indent == indent && is_item(&lines[*i].text) {
                // A sequence written at its key's indentation.
                sequence(lines, i, indent, depth + 1)
            } else {
                Value::Null
            }
        } else {
            scalar_with_continuation(lines, i, indent, value)
        };
        out.push((key.to_string(), v));
    }
    // Lines deeper than this mapping that no key took (odd input): skipped, so that the caller goes on.
    while *i < lines.len() && lines[*i].indent > indent {
        *i += 1;
    }
    Value::Map(out)
}

/// A value written after a key or a dash, with the lines that continue it: a flow collection until its brackets
/// close, a plain or quoted scalar Unity wrapped onto deeper lines.
fn scalar_with_continuation(lines: &[Line], i: &mut usize, indent: usize, first: &str) -> Value {
    let mut text = Cow::Borrowed(first);
    if text.starts_with('{') || text.starts_with('[') {
        while !balanced(&text) && *i < lines.len() && lines[*i].indent > indent {
            let text = text.to_mut();
            text.push(' ');
            text.push_str(&lines[*i].text);
            *i += 1;
        }
        return flow(&text);
    }
    let quoted = text.starts_with('"') || text.starts_with('\'');
    while *i < lines.len() && lines[*i].indent > indent && (quoted || !is_item(&lines[*i].text)) {
        if quoted && closed_quote(&text) {
            break;
        }
        let text = text.to_mut();
        text.push(' ');
        text.push_str(&lines[*i].text);
        *i += 1;
    }
    Value::Str(unquote(&text))
}

fn closed_quote(t: &str) -> bool {
    let q = t.as_bytes()[0];
    if t.len() < 2 {
        return false;
    }
    if q == b'\'' {
        // '' inside is an escaped quote: an odd count of quotes overall closes it.
        return t.ends_with('\'') && t.bytes().filter(|&b| b == b'\'').count() % 2 == 0;
    }
    t.ends_with('"') && !t.ends_with("\\\"")
}

/// `key: value` → (key, value); `key:` → (key, ""). None for a line without a key.
fn key_split(t: &str) -> Option<(&str, &str)> {
    if t.starts_with('{') || t.starts_with('[') || t.starts_with('"') || t.starts_with('\'') {
        return None;
    }
    let bytes = t.as_bytes();
    let mut k = 0;
    while k < bytes.len() {
        if bytes[k] == b':' && (k + 1 == bytes.len() || bytes[k + 1] == b' ') {
            let key = t[..k].trim_end();
            if key.is_empty() {
                return None;
            }
            return Some((key, t[k + 1..].trim()));
        }
        k += 1;
    }
    None
}

fn balanced(t: &str) -> bool {
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    for b in t.bytes() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None => match b {
                b'{' | b'[' => depth += 1,
                b'}' | b']' => depth -= 1,
                b'"' | b'\'' => quote = Some(b),
                _ => {}
            },
        }
    }
    depth <= 0
}

/// A flow collection (`{a: 1, b: {c: 2}}`, `[1, 2]`) or a scalar.
pub fn flow(t: &str) -> Value {
    let bytes = t.as_bytes();
    let mut pos = 0;
    flow_value(t, bytes, &mut pos, 0)
}

fn skip_ws(bytes: &[u8], pos: &mut usize) {
    while *pos < bytes.len() && (bytes[*pos] == b' ' || bytes[*pos] == b'\t' || bytes[*pos] == b'\n' || bytes[*pos] == b'\r') {
        *pos += 1;
    }
}

/// Past the flow collection or scalar at `pos` without reading it (one nested deeper than [`MAX_DEPTH`]): to its
/// matching bracket, quotes honoured, or to the next `,` `}` `]` for a scalar. It always moves on when there is
/// something left, so that the loops reading the collection around it end.
fn skip_flow(bytes: &[u8], pos: &mut usize) {
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let start = *pos;
    while *pos < bytes.len() {
        let b = bytes[*pos];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None => match b {
                b'{' | b'[' => depth += 1,
                b'}' | b']' if depth == 0 => break,
                b'}' | b']' => {
                    depth -= 1;
                    if depth == 0 {
                        *pos += 1;
                        break;
                    }
                }
                b',' if depth == 0 => break,
                b'"' | b'\'' => quote = Some(b),
                _ => {}
            },
        }
        *pos += 1;
    }
    if *pos == start && *pos < bytes.len() && !matches!(bytes[*pos], b',' | b'}' | b']') {
        *pos += 1;
    }
}

fn flow_value(t: &str, bytes: &[u8], pos: &mut usize, depth: usize) -> Value {
    skip_ws(bytes, pos);
    if *pos >= bytes.len() {
        return Value::Null;
    }
    if depth > MAX_DEPTH {
        // Too deep to be Unity's: passed over whole. Returning without moving on made the sequence holding it read
        // the same `[` again forever (a value of 70 `[` filled the memory).
        skip_flow(bytes, pos);
        return Value::Null;
    }
    match bytes[*pos] {
        b'{' => {
            *pos += 1;
            let mut out = Vec::new();
            loop {
                skip_ws(bytes, pos);
                if *pos >= bytes.len() {
                    break;
                }
                if bytes[*pos] == b'}' {
                    *pos += 1;
                    break;
                }
                if bytes[*pos] == b',' {
                    *pos += 1;
                    continue;
                }
                let before = *pos;
                let key = flow_scalar(t, bytes, pos, true);
                skip_ws(bytes, pos);
                let value = if *pos < bytes.len() && bytes[*pos] == b':' {
                    *pos += 1;
                    flow_value(t, bytes, pos, depth + 1)
                } else {
                    Value::Null
                };
                if *pos == before {
                    // Nothing read (a stray `]`): past it.
                    *pos += 1;
                }
                out.push((key, value));
            }
            Value::Map(out)
        }
        b'[' => {
            *pos += 1;
            let mut out = Vec::new();
            loop {
                skip_ws(bytes, pos);
                if *pos >= bytes.len() {
                    break;
                }
                if bytes[*pos] == b']' {
                    *pos += 1;
                    break;
                }
                if bytes[*pos] == b',' {
                    *pos += 1;
                    continue;
                }
                let before = *pos;
                out.push(flow_value(t, bytes, pos, depth + 1));
                if *pos == before {
                    // Nothing read (a stray `}`): past it.
                    *pos += 1;
                }
            }
            Value::Seq(out)
        }
        _ => {
            let s = flow_scalar(t, bytes, pos, false);
            Value::Str(s)
        }
    }
}

/// A scalar inside a flow collection: up to `,` `}` `]` (and `: ` for a key), quotes honoured.
fn flow_scalar(t: &str, bytes: &[u8], pos: &mut usize, key: bool) -> String {
    skip_ws(bytes, pos);
    let start = *pos;
    if *pos < bytes.len() && (bytes[*pos] == b'"' || bytes[*pos] == b'\'') {
        let q = bytes[*pos];
        *pos += 1;
        while *pos < bytes.len() {
            if bytes[*pos] == b'\\' && q == b'"' {
                *pos += 2;
                continue;
            }
            if bytes[*pos] == q {
                if q == b'\'' && *pos + 1 < bytes.len() && bytes[*pos + 1] == b'\'' {
                    *pos += 2;
                    continue;
                }
                *pos += 1;
                break;
            }
            *pos += 1;
        }
        return unquote(&t[start..(*pos).min(t.len())]);
    }
    while *pos < bytes.len() {
        let b = bytes[*pos];
        if b == b',' || b == b'}' || b == b']' {
            break;
        }
        if key && b == b':' {
            break;
        }
        if !key && b == b':' && (*pos + 1 >= bytes.len() || bytes[*pos + 1] == b' ') {
            break;
        }
        *pos += 1;
    }
    t[start..*pos].trim().to_string()
}

/// A scalar's text: quotes removed and their escapes undone.
fn unquote(t: &str) -> String {
    let t = t.trim();
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        return t[1..t.len() - 1].replace("''", "'");
    }
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        let inner = &t[1..t.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('0') => out.push('\0'),
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        out.push(c);
                    }
                }
                Some('x') => {
                    let hex: String = chars.by_ref().take(2).collect();
                    if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        out.push(c);
                    }
                }
                Some(' ') => {}
                Some(o) => out.push(o),
                None => {}
            }
        }
        return out;
    }
    t.to_string()
}

/// The GUID a `.meta` file gives its asset (its second line, `guid: …`), read from the file's start only.
pub fn meta_guid(meta: &str) -> Option<String> {
    meta.lines()
        .take(8)
        .find_map(|l| l.strip_prefix("guid:"))
        .map(|g| g.trim().to_ascii_lowercase())
        .filter(|g| g.len() == 32 && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFAB: &str = "%YAML 1.1
%TAG !u! tag:unity3d.com,2011:
--- !u!1 &100
GameObject:
  m_ObjectHideFlags: 0
  serializedVersion: 6
  m_Component:
  - component: {fileID: 400}
  - component: {fileID: 2300}
  m_Layer: 0
  m_Name: 'Body: it''s here'
  m_TagString: Untagged
  m_IsActive: 1
--- !u!4 &400
Transform:
  m_GameObject: {fileID: 100}
  m_LocalRotation: {x: -0.0006741867, y: 0, z: -0.73743004, w: -0.67542326}
  m_LocalPosition: {x: 1, y: 2.5, z: -3}
  m_LocalScale: {x: 1, y: 1, z: 1}
  m_Children: []
  m_Father: {fileID: 0}
--- !u!1001 &900 stripped
PrefabInstance:
  m_Modification:
    m_Modifications:
    - target: {fileID: 253038329609796467, guid: 9D3ACAF980F650B4B8FF91E72DAD3A02,
        type: 3}
      propertyPath: m_Materials.Array.data[0]
      value:
      objectReference: {fileID: 2100000, guid: 0123456789abcdef0123456789abcdef, type: 2}
    - target: {fileID: 7, guid: 9d3acaf980f650b4b8ff91e72dad3a02, type: 3}
      propertyPath: m_Name
      value: A long name that Unity wrapped
        onto the next line
      objectReference: {fileID: 0}
    m_RemovedComponents: []
  m_SourcePrefab: {fileID: 100100000, guid: 9d3acaf980f650b4b8ff91e72dad3a02, type: 3}
";

    #[test]
    fn documents_split_with_their_class_id_and_stripped_mark() {
        let docs = documents(PREFAB);
        assert_eq!(docs.len(), 3);
        assert_eq!((docs[0].class, docs[0].id, docs[0].stripped), (1, 100, false));
        assert_eq!((docs[2].class, docs[2].id, docs[2].stripped), (1001, 900, true));
        assert!(docs[1].body.starts_with("Transform:"));
    }

    #[test]
    fn fields_references_vectors_and_wrapped_values_read_back() {
        let docs = documents(PREFAB);
        let go = docs[0].parse();
        assert_eq!(go.get("m_Name").as_str(), Some("Body: it's here"));
        let comps: Vec<i64> = go.get("m_Component").items().iter().filter_map(|c| c.get("component").as_ref()).map(|r| r.file_id).collect();
        assert_eq!(comps, [400, 2300]);
        assert_eq!(go.get("m_Layer").as_i64(), Some(0));
        let t = docs[1].parse();
        assert_eq!(t.get("m_LocalPosition").vec3(), Some([1.0, 2.5, -3.0]));
        assert_eq!(t.get("m_LocalRotation").quat().unwrap()[3], -0.67542326);
        assert_eq!(t.get("m_Children").items().len(), 0);
        assert!(t.get("m_Father").as_ref().unwrap().is_null());
        let pi = docs[2].parse();
        let mods = pi.at(&["m_Modification", "m_Modifications"]).items();
        assert_eq!(mods.len(), 2);
        let target = mods[0].get("target").as_ref().unwrap();
        assert_eq!(target, Ref { file_id: 253038329609796467, guid: Some("9d3acaf980f650b4b8ff91e72dad3a02".into()) });
        assert_eq!(mods[0].get("propertyPath").as_str(), Some("m_Materials.Array.data[0]"));
        assert_eq!(mods[0].get("value").as_str().unwrap_or(""), "");
        assert_eq!(mods[0].get("objectReference").as_ref().unwrap().guid.as_deref(), Some("0123456789abcdef0123456789abcdef"));
        assert_eq!(mods[1].get("value").as_str(), Some("A long name that Unity wrapped onto the next line"));
        assert_eq!(pi.get("m_SourcePrefab").as_ref().unwrap().file_id, 100100000);
    }

    #[test]
    fn material_properties_as_unity_writes_them() {
        let mat = "Material:
  m_Name: Body
  m_Shader: {fileID: 4800000, guid: df12117ecd77c31469c224178886498e, type: 3}
  m_ValidKeywords:
  - _EMISSION
  m_SavedProperties:
    serializedVersion: 3
    m_TexEnvs:
    - _MainTex:
        m_Texture: {fileID: 2800000, guid: aaaabbbbccccddddeeeeffff00001111, type: 3}
        m_Scale: {x: 2, y: 1}
        m_Offset: {x: 0, y: 0.5}
    m_Floats:
    - _Cutoff: 0.5
    - _Cull: 2
    m_Colors:
    - _Color: {r: 1, g: 0.5, b: 0.25, a: 1}
";
        let v = parse(mat);
        let m = v.get("Material");
        assert_eq!(m.get("m_ValidKeywords").items()[0].as_str(), Some("_EMISSION"));
        let tex = &m.at(&["m_SavedProperties", "m_TexEnvs"]).items()[0];
        assert_eq!(tex.at(&["_MainTex", "m_Scale"]).vec2(), Some([2.0, 1.0]));
        let floats = m.at(&["m_SavedProperties", "m_Floats"]).items();
        assert_eq!(floats[1].get("_Cull").as_f32(), Some(2.0));
        assert_eq!(m.at(&["m_SavedProperties", "m_Colors"]).items()[0].get("_Color").color(), Some([1.0, 0.5, 0.25, 1.0]));
    }

    #[test]
    fn odd_input_never_panics() {
        for text in ["", "---", "--- !u!", "--- !u!x &y\nfoo", "a:\n  - \n  -\n- b", "k: {unclosed: [1, 2", "k: 'open", "  - - - x", ":::", "k: \"\\u12\""] {
            let _ = parse(text);
            let _ = documents(text);
            for d in documents(text) {
                let _ = d.parse();
            }
        }
        assert_eq!(flow("{x: 1, y: {z: 2}}").at(&["y", "z"]).as_i64(), Some(2));
    }

    #[test]
    fn flow_nested_deeper_than_unity_ever_writes_is_passed_over() {
        // A field of 70 `[` (or `{`) once made the sequence at the depth limit read the same bracket forever, filling
        // the memory; it is skipped whole now, and what follows it still reads.
        for open in ["[", "{a: ", "[{a: "] {
            let deep = open.repeat(70);
            let doc = format!("--- !u!1 &1\nGameObject:\n  m_Name: {deep}x\n  m_IsActive: 1\n");
            let start = std::time::Instant::now();
            let v = documents(&doc)[0].parse();
            assert!(start.elapsed() < std::time::Duration::from_secs(20), "{open}");
            assert_eq!(v.get("m_IsActive").as_i64(), Some(1), "{open}");
            let closed = format!("{}{}", "[".repeat(90), "]".repeat(90));
            let _ = flow(&format!("{{k: {closed}, after: 2}}"));
            assert_eq!(flow(&format!("{{k: {closed}, after: 2}}")).get("after").as_i64(), Some(2));
        }
        // Stray closing brackets inside a collection are passed over too.
        assert_eq!(flow("[1, }, 2]").items().len(), 3);
        assert_eq!(flow("{a: 1, ], b: 2}").get("b").as_i64(), Some(2));
    }

    #[test]
    fn damaged_files_never_panic_or_hang() {
        let start = std::time::Instant::now();
        for b in crate::scene::damaged(PREFAB.as_bytes(), 3000) {
            let text = String::from_utf8_lossy(&b);
            for d in documents(&text) {
                let v = d.parse();
                let _ = v.get("m_Modification").get("m_Modifications").items().len();
            }
            let _ = parse(&text);
            let _ = meta_guid(&text);
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "{:?}", start.elapsed());
    }

    #[test]
    fn meta_files_give_their_guid() {
        assert_eq!(
            meta_guid("fileFormatVersion: 2\nguid: 91B100EB3BC320843A1BA20C380EA3A2\nModelImporter:\n").as_deref(),
            Some("91b100eb3bc320843a1ba20c380ea3a2")
        );
        assert_eq!(meta_guid("fileFormatVersion: 2\nguid: nope\n"), None);
    }

    /// A large file is read an object at a time, and a prefab's changes one at a time: the same as all of it at once, wherever the file
    /// ends and whatever is odd in it.
    #[test]
    fn a_file_read_a_piece_at_a_time_says_the_same() {
        let text = format!(
            "{PREFAB}--- !u!oops &nothing\nLost:\n  m_Name: x\n--- !u!1001 &901\nPrefabInstance:\n  m_Modification:\n    m_TransformParent: {{fileID: 400}}\n    m_Modifications:\n    - target: {{fileID: 7}}\n      propertyPath: m_Name\n      value: 'two\n\n        - \"lines\" # no\n        m_Modifications:\n        end'\n--- not a header\n    - target: {{fileID: 8,\n        type: 3}}\n      value: \u{e9}\r\n    m_RemovedComponents:\n    - {{fileID: 9}}\n  m_SourcePrefab: {{fileID: 1}}\n--- !u!1001 &902\nPrefabInstance:\n  m_Modification:\n    m_Modifications:\n      - target: {{fileID: 7}}\n        value: deeper\n    m_RemovedComponents: []\n-"
        );
        let mut changes = 0;
        for end in 0..=text.len() {
            let bytes = &text.as_bytes()[..end];
            let whole = String::from_utf8_lossy(bytes);
            let (mut now, mut from) = (vec![], std::io::BufReader::with_capacity(5, bytes));
            each::<std::io::Error>(&mut from, |(class, ..)| if class == 4 { 0 } else { usize::MAX }, &[], |head, body, whole| {
                assert!(whole);
                now.push((head, body.clone()));
                Ok(true)
            })
            .unwrap();
            let before: Vec<_> = documents(&whole).iter().filter(|d| d.class != 4).map(|d| ((d.class, d.id, d.stripped), d.body.to_string())).collect();
            assert_eq!(now, before, "{end} bytes");
            for (_, body) in now.into_iter().filter(|d| d.0 .0 == 1001) {
                let (all, instance) = (fields(&body), Instance::new(body));
                let mut each = vec![];
                let _ = instance.changes(|change| Ok::<_, ()>(each.push(change.clone())));
                assert_eq!(each, all.at(&["m_Modification", "m_Modifications"]).items(), "{end} bytes");
                for path in [&["m_Modification", "m_TransformParent"][..], &["m_Modification", "m_RemovedComponents"], &["m_SourcePrefab"]] {
                    assert_eq!(instance.fields.at(path), all.at(path), "{end} bytes");
                }
                changes = changes.max(each.len());
            }
        }
        assert_eq!(changes, 2);
        // One with room for so much of each: what is left out of a body leaves the words asked for, wherever the cut is.
        for room in 1..200 {
            let mut from = std::io::BufReader::with_capacity(5, text.as_bytes());
            let mut whole = documents(&text).into_iter();
            each::<std::io::Error>(&mut from, |_| room, &["value: deeper", "\u{e9}", "never"], |_, body, all| {
                let before = whole.next().unwrap().body;
                let cut = (0..=room).rev().find(|&end| before.is_char_boundary(end)).filter(|_| before.len() > room);
                let mut said = before[..cut.unwrap_or(before.len())].to_string();
                let near = cut.map_or("", |end| &before[(0..=end.saturating_sub(64)).rev().find(|&at| before.is_char_boundary(at)).unwrap()..]);
                ["value: deeper", "\u{e9}"].iter().filter(|word| near.contains(**word)).for_each(|word| said.push_str(word));
                assert_eq!((&*body, all), (&said, cut.is_none()), "room for {room}");
                Ok(true)
            })
            .unwrap();
            assert!(whole.next().is_none());
        }
        for (id, at) in places(&mut std::io::BufReader::with_capacity(5, text.as_bytes()), 1001).unwrap() {
            assert!(text[at as usize..].starts_with(&format!("--- !u!1001 &{id}")), "{id} at {at}");
        }
    }
}
