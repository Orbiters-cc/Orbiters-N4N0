//! Text to copy verbatim in world translation, identified by syntax without a site catalogue.
use crate::provider::{Batch, Failure, Item, Translator};
use std::ops::Range;

fn protected(token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    if let Some(handle) = token.strip_prefix('@') {
        return !handle.is_empty() && handle.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
    }
    let authority = token.split(['/', '?', '#']).next().unwrap_or("");
    if let Some((scheme, tail)) = token.split_once("://") {
        if scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
            && !tail.is_empty()
        {
            return true;
        }
    }
    let host = authority.rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("");
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    if let Some((_, suffix)) = host.rsplit_once('.') {
        if (suffix.chars().count() >= 2 && suffix.chars().all(char::is_alphabetic) || suffix.starts_with("xn--"))
            && host
                .split('.')
                .all(|label| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-') && label.chars().all(|c| c.is_alphanumeric() || c == '-'))
        {
            return true;
        }
    }
    // A code of Latin letters and digits ("ZX9-4Q"). Only ASCII (batch 1209): "3Dモデラー" (a heading, "3D modeller") was a
    // "code", copied as it is, and the line was never translated.
    token.chars().any(|c| c.is_ascii_alphabetic()) && token.chars().any(|c| c.is_ascii_digit()) && token.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '#'))
}

pub(crate) fn ranges(text: &str) -> Vec<Range<usize>> {
    fn scan(text: &str, start: usize, out: &mut Vec<Range<usize>>) {
        let inner = text
            .trim_start_matches(['(', '[', '{', '<', '"', '\'', '“', '‘'])
            .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '>', '"', '\'', '”', '’', '。', '，', '！', '？']);
        if inner.is_empty() {
            return;
        }
        let offset = start + (inner.as_ptr() as usize - text.as_ptr() as usize);
        if protected(inner) {
            out.push(offset..offset + inner.len());
            return;
        }
        // A link in brackets, after a field label, or beside another token may have
        // no separating whitespace. Test an entire URL before looking inside it.
        for part in inner.split(['(', ')', '[', ']', '{', '}', '<', '>', ',', ';', '，', '；']) {
            if part.is_empty() {
                continue;
            }
            if part.len() < inner.len() {
                let at = offset + (part.as_ptr() as usize - inner.as_ptr() as usize);
                scan(part, at, out);
            } else if let Some((_, tail)) = part.split_once(':') {
                if !tail.starts_with("//") {
                    let at = offset + (tail.as_ptr() as usize - inner.as_ptr() as usize);
                    // Keep the field label as prose.
                    if protected(tail) {
                        out.push(at..at + tail.len());
                    }
                }
            }
        }
    }
    let mut ranges = Vec::new();
    for token in text.split_whitespace() {
        scan(token, token.as_ptr() as usize - text.as_ptr() as usize, &mut ranges);
    }
    // OCR often spaces the punctuation in a link, or reads its dot as a comma.
    // Demand a domain suffix AND a nonempty path for these ambiguous joins.
    // For a completely missing dot, require a compact suffix directly on the slash.
    static OCR_LINK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b[\pL\pN](?:[\pL\pN-]*[\pL\pN])?(?:\s*[.,]\s*[a-z]{2,63}\s*/|[\t ]+[a-z]{2,3}/)\s*[@\pL\pN_~%-][^\s<>\[\](){},;]*").unwrap()
    });
    let mut extended = false;
    for hit in OCR_LINK.find_iter(text) {
        let path = hit.as_str().trim_end_matches(['.', ':', '!', '?', '"', '\'', '”', '’', '。', '，', '！', '？']);
        if !path.is_empty() {
            ranges.push(hit.start()..hit.start() + path.len());
            extended = true;
        }
    }
    if extended {
        ranges.sort_unstable_by_key(|r| r.start);
        let mut merged: Vec<Range<usize>> = Vec::new();
        for r in ranges {
            if let Some(last) = merged.last_mut().filter(|last| r.start < last.end) {
                last.end = last.end.max(r.end);
            } else {
                merged.push(r);
            }
        }
        return merged;
    }
    ranges
}

/// Visible prose for language selection, excluding characters that belong to an address.
pub(crate) fn prose(text: &str) -> std::borrow::Cow<'_, str> {
    let spans = ranges(text);
    if spans.is_empty() {
        return text.into();
    }
    let mut kept = String::new();
    let mut start = 0;
    for span in spans {
        kept.push_str(&text[start..span.start]);
        kept.push(' ');
        start = span.end;
    }
    kept.push_str(&text[start..]);
    kept.into()
}

pub(crate) fn only(text: &str) -> bool {
    let spans = ranges(text);
    if spans.is_empty() {
        return false;
    }
    let mut end = 0;
    for r in spans {
        if text[end..r.start].chars().any(char::is_alphabetic) {
            return false;
        }
        end = r.end;
    }
    !text[end..].chars().any(char::is_alphabetic)
}

pub(crate) fn valid_answer(source: &str, answer: &str) -> bool {
    let original = ranges(source);
    original.is_empty() || original.into_iter().map(|r| &source[r]).eq(ranges(answer).into_iter().map(|r| &answer[r]))
}

enum Part<'a> {
    Copy(&'a str),
    Translate(usize),
}

/// Send only the surrounding prose. The provider cannot alter an address or omit it.
/// Each completed original line is still delivered immediately, including out-of-order answers.
pub(crate) fn translate_each(provider: &mut dyn Translator, batch: &Batch, each: &mut dyn FnMut(usize, String)) -> Result<(), Failure> {
    let spans: Vec<_> = batch.lines.iter().map(|l| ranges(&l.text)).collect();
    if spans.iter().all(Vec::is_empty) {
        return provider.translate_each(batch, each);
    }
    let mut request = Batch { target: batch.target.clone(), lines: Vec::new() };
    let mut parts = Vec::new();
    let mut owner = Vec::new();
    let mut remaining = Vec::new();
    for (id, (line, spans)) in batch.lines.iter().zip(spans).enumerate() {
        let mut row = Vec::new();
        let mut start = 0;
        let first = request.lines.len();
        for r in spans.into_iter().chain(std::iter::once(line.text.len()..line.text.len())) {
            let plain = &line.text[start..r.start];
            if plain.chars().any(char::is_alphabetic) {
                let body = plain.trim();
                let leading = plain.len() - plain.trim_start().len();
                row.push(Part::Copy(&plain[..leading]));
                row.push(Part::Translate(request.lines.len()));
                request.lines.push(Item { text: body.to_owned(), source: line.source.clone() });
                owner.push(id);
                row.push(Part::Copy(&plain[leading + body.len()..]));
            } else {
                row.push(Part::Copy(plain));
            }
            row.push(Part::Copy(&line.text[r.clone()]));
            start = r.end;
        }
        remaining.push(request.lines.len() - first);
        if remaining[id] == 0 {
            each(id, line.text.clone());
        }
        parts.push(row);
    }
    if request.lines.is_empty() {
        return Ok(());
    }
    let mut answers = vec![None; request.lines.len()];
    provider.translate_each(&request, &mut |i, text| {
        let Some(&id) = owner.get(i) else { return };
        if answers[i].replace(text).is_some() {
            return;
        }
        remaining[id] -= 1;
        if remaining[id] == 0 {
            let mut out = String::new();
            let mut after_prose = false;
            for part in &parts[id] {
                let (s, prose) = match part {
                    Part::Copy("") => continue,
                    Part::Copy(s) => (*s, false),
                    Part::Translate(j) => (answers[*j].as_deref().unwrap(), true),
                };
                // (a name a sentence was written straight on from, in a language with no spaces: kept whole)
                if let (Some(a), Some(b)) = (out.chars().last(), s.chars().next()) {
                    if (prose || after_prose) && (a.is_alphanumeric() || a == '@') && (b.is_alphanumeric() || b == '@') {
                        out.push(' ');
                    }
                }
                out.push_str(s);
                after_prose = prose;
            }
            each(id, out);
        }
    })
}

/// Two-eye verification establishes the address. For the next provisional lifetime, the same
/// printed token read in pieces cannot suddenly become prose. A different word is never held.
pub(crate) struct AddressRow {
    source: crate::place::Placed,
    spelling: String,
    seen: f64,
}

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub(crate) fn exclude_fragments(
    known: &mut Vec<AddressRow>,
    now: f64,
    look: &crate::pipeline::Look,
    left: &[crate::ocr::Line],
    mut world: Vec<crate::track::Sighting>,
) -> Vec<crate::track::Sighting> {
    known.retain(|a| now - a.seen <= crate::track::PROVISIONAL_S);
    for s in world.iter().filter(|s| only(&s.text)) {
        let row = AddressRow { source: s.placed, spelling: letters(&s.text), seen: now };
        if let Some(old) = known.iter_mut().find(|a| crate::track::occupies_row(&a.source, &s.placed)) {
            *old = row;
        } else {
            known.push(row);
        }
    }
    if known.is_empty() {
        return world;
    }
    for a in known.iter_mut() {
        let view = &look.pair.views[0];
        let Some(centre) = view.project(a.source.centre()) else { continue };
        if left.iter().any(|l| {
            only(&l.text) && crate::ocr::Polygon(l.boxed.corners.to_vec()).contains(centre) && crate::track::alike(&a.spelling, &letters(&l.text)) >= 0.75
        }) {
            // A whole address shape still occupies this source. This can only protect
            // fragments of its known spelling and cannot establish a translated word.
            a.seen = now;
        }
    }
    world.retain(|s| {
        if only(&s.text) {
            return true;
        } // still disprove older, translated words at that location
        let word = letters(&s.text);
        !known.iter().any(|a| {
            !word.is_empty()
                && a.spelling.contains(&word)
                && (crate::track::occupies_row(&a.source, &s.placed)
                    || look.pair.views.iter().all(|v| {
                        let pts: Option<Vec<_>> = a.source.corners().into_iter().map(|p| v.project(p)).collect();
                        pts.zip(v.project(s.placed.centre())).is_some_and(|(corners, centre)| crate::ocr::Polygon(corners).contains(centre))
                    }))
        })
    });
    world
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_misread_separator_protects_the_whole_address_and_preserves_its_bytes() {
        for address in ["patreon,com/sumeru", "host . net / @team", "host, org/ profile",
                        "host com/team", "host.co / team", "école . fr / élève"] {
            assert!(only(address), "{address}");
            let line = format!("Find us at {address} today.");
            assert_eq!(ranges(&line).iter().map(|r| &line[r.clone()]).collect::<Vec<_>>(), [address]);
            assert_eq!(prose(&line), "Find us at   today.");
        }
        for plain in ["Wait, come here", "Meet . Then leave", "Take this / that"] {
            assert!(ranges(plain).is_empty(), "{plain}");
        }
    }

    /// Japanese writes a name straight on into the sentence; English does not ("(@tamsco274It is frozen" was refused, its name no longer whole).
    #[test]
    fn a_name_in_the_middle_of_a_sentence_stays_whole_in_its_translation() {
        struct Says;
        impl Translator for Says {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
                Ok(batch.lines.iter().map(|i| if i.text.contains('連') { "Write to".into() } else { "if it is closed".into() }).collect())
            }
        }
        let source = "連絡先: @tamsco274 が凍結";
        for source in [source, "連絡先@tamsco274", "連絡は(@tamsco274)が凍結し"] {
            let mut said = Vec::new();
            translate_each(&mut Says, &Batch { target: "en".into(), lines: vec![Item { text: source.into(), source: None }] }, &mut |_, t| said.push(t)).unwrap();
            assert!(valid_answer(source, &said[0]), "{source}: {:?} {said:?}", ranges(source).into_iter().map(|r| &source[r]).collect::<Vec<_>>());
        }
    }

    #[test]
    fn addresses_and_codes_never_reach_the_provider_and_survive_sentence_translation() {
        struct Recording(Vec<String>);
        impl Translator for Recording {
            fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
                self.0.extend(batch.lines.iter().map(|i| i.text.clone()));
                Ok(batch
                    .lines
                    .iter()
                    .map(|i| {
                        match i.text.as_str() {
                            "Please visit" => "Consultez",
                            "for details." => "pour en savoir plus.",
                            other => panic!("unexpected provider input {other:?}"),
                        }
                        .to_owned()
                    })
                    .collect())
            }
        }
        let inputs = [
            "discord.gg/gnbxTvOB7g",
            "discord.gg",
            "twitter.com/SumeruVRC",
            "patreon.com/sumeru",
            "@name",
            "A7C9",
            "example.net @other K8-J2",
            "https://example.net:443/q?a=42",
            "Please visit twitter.com/SumeruVRC for details.",
        ];
        for (marked, kept) in [
            ("See(@name),today", "@name"),
            ("Contact:sample.example", "sample.example"),
            ("Visit (https://tour.example/a?x=5).", "https://tour.example/a?x=5"),
        ] {
            assert_eq!(ranges(marked).into_iter().map(|r| &marked[r]).collect::<Vec<_>>(), [kept]);
        }
        assert!(ranges("Meet at Gate 4").is_empty());
        // Batch 1209: a heading of Japanese letters and a digit is prose, not a code.
        for heading in ["3Dモデラーノデザイナー", "3Dモデラー / デザイナー", "第2部"] {
            assert!(ranges(heading).is_empty(), "{heading}");
            assert!(crate::language::needs_translating(heading, "en", &[]), "{heading}");
        }
        let mut provider = Recording(Vec::new());
        let batch = Batch { target: "fr".into(), lines: inputs.iter().map(|s| Item { text: (*s).into(), source: None }).collect() };
        let mut result = vec![None; inputs.len()];
        translate_each(&mut provider, &batch, &mut |i, text| result[i] = Some(text)).unwrap();
        assert_eq!(provider.0, ["Please visit", "for details."]);
        for (i, s) in inputs[..inputs.len() - 1].iter().enumerate() {
            assert!(only(s));
            assert!(!crate::language::needs_translating(s, "fr", &[]));
            assert_eq!(result[i].as_deref(), Some(*s));
        }
        assert_eq!(result.last().unwrap().as_deref(), Some("Consultez twitter.com/SumeruVRC pour en savoir plus."));
        assert!(crate::language::needs_translating(inputs.last().unwrap(), "fr", &[]));
        let mut cache = crate::provider::Cache::default();
        cache.put("fr", inputs[1], "Défaut GG".into());
        cache.put("fr", inputs.last().unwrap(), "Consultez les nouvelles.".into());
        assert_eq!(cache.len(), 0);
    }
}
