//! JSON with one reading only: a repeated member, an unpaired surrogate, a number that is not a plain whole one (1.0, 1e3, -0, or past
//! what every reader holds exactly) or anything after the value is refused, where parsers of different languages would each pick
//! their own answer. For the add-on's signed documents, whose numbers are all whole and never negative.

use serde_json::Value;

/// The largest whole number every reader holds exactly.
const MOST: u64 = (1 << 53) - 1;
const DEEPEST: usize = 16;

pub fn parse(text: &str) -> Option<Value> {
    let mut scan = Scan { text, at: 0 };
    let value = scan.value(0)?;
    scan.space();
    (scan.at == text.len()).then_some(value)
}

struct Scan<'a> {
    text: &'a str,
    at: usize,
}

impl Scan<'_> {
    fn next(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.next(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn take(&mut self, byte: u8) -> Option<()> {
        (self.next()? == byte).then(|| self.at += 1)
    }

    fn string(&mut self) -> Option<String> {
        let from = self.at;
        self.take(b'"')?;
        loop {
            match self.next()? {
                b'"' => break,
                b'\\' => self.at += 2,
                _ => self.at += 1,
            }
        }
        self.at += 1;
        // (an unpaired surrogate, a control character or a wrong escape is none)
        serde_json::from_str(self.text.get(from..self.at)?).ok()
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > DEEPEST {
            return None;
        }
        self.space();
        match self.next()? {
            b'"' => self.string().map(Value::String),
            b'[' => {
                self.at += 1;
                let mut list = Vec::new();
                self.space();
                if self.take(b']').is_some() {
                    return Some(Value::Array(list));
                }
                loop {
                    list.push(self.value(depth + 1)?);
                    self.space();
                    if self.take(b',').is_some() {
                        continue;
                    }
                    self.take(b']')?;
                    return Some(Value::Array(list));
                }
            }
            b'{' => {
                self.at += 1;
                let mut members = serde_json::Map::new();
                self.space();
                if self.take(b'}').is_some() {
                    return Some(Value::Object(members));
                }
                loop {
                    self.space();
                    let name = self.string()?;
                    self.space();
                    self.take(b':')?;
                    let value = self.value(depth + 1)?;
                    if members.insert(name, value).is_some() {
                        return None;
                    }
                    self.space();
                    if self.take(b',').is_some() {
                        continue;
                    }
                    self.take(b'}')?;
                    return Some(Value::Object(members));
                }
            }
            _ => {
                let rest = &self.text[self.at..];
                let token = &rest[..rest.find(|c: char| c.is_ascii_whitespace() || matches!(c, ',' | ']' | '}')).unwrap_or(rest.len())];
                let value = match token {
                    "true" => Value::Bool(true),
                    "false" => Value::Bool(false),
                    "null" => Value::Null,
                    number => {
                        let plain = !number.is_empty() && number.len() <= 16 && number.bytes().all(|b| b.is_ascii_digit()) && (number == "0" || !number.starts_with('0'));
                        Value::from(number.parse::<u64>().ok().filter(|n| plain && *n <= MOST)?)
                    }
                };
                self.at += token.len();
                Some(value)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_reading_only() {
        assert_eq!(parse(r#" { "a": [1, "x", true, null, {}], "b": [] } "#), Some(serde_json::json!({ "a": [1, "x", true, null, {}], "b": [] })));
        for other in [r#"{"a":1,"a":1}"#, r#"{"a":1,"\u0061":1}"#, "1.0", "1e0", "-0", "-1", "01", "9007199254740992", "1 2", "", "{", "[1,]", r#"{"a":1,}"#, r#""\ud800""#, "\"\n\"", "truefalse", "[1 2]", r#"{"a" 1}"#, "\u{feff}1", r#""a"#, r#""\"#] {
            assert_eq!(parse(other), None, "{other}");
        }
        let nested = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
        assert!(parse(&nested(16)).is_some() && parse(&nested(18)).is_none() && parse(&"[".repeat(40)).is_none());
    }
}
