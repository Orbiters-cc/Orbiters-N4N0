//! A short world label must survive a trip back to the source language. All model calls run on the translator thread.
use crate::provider::{Batch, Failure, Item, Translator};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) fn short(text: &str) -> bool {
    matches!(text.unicode_words().take(3).count(), 1 | 2)
}

/// A label of three words or more, or a short sentence: [`longer`].
pub(crate) fn long(text: &str) -> bool {
    matches!(text.unicode_words().take(10).count(), 3..=9)
}

fn is_latin(text: &str) -> bool {
    text.chars().filter(|c| c.is_alphabetic()).all(|c| c < '\u{250}')
}

/// Where answers for English labels of three to nine words are kept: those of an ordinary batch were never weighed.
const WEIGHED: &str = "world-weighed-v1/";

/// Where checked answers for short labels are kept.
const CHECKED: &str = "world-roundtrip-v2/";
/// Where they were until 0.3.17-nightly.33, with the label itself as the answer for one refused. Those were refused before
/// [`other_wordings`] and [`crate::labels`]: they are asked again.
const CHECKED_BEFORE: &str = "world-roundtrip-v1/";

/// Where an answer kept by an earlier version goes now; `None` for one to ask again.
pub(crate) fn kept_from_before(target: &str, text: &str, answer: &str) -> Option<String> {
    match target.strip_prefix(CHECKED_BEFORE) {
        Some(_) if crate::core::same_text(text, answer) => None,
        Some(language) => Some(format!("{CHECKED}{language}")),
        None => Some(target.to_owned()),
    }
}

/// Older forward results can seed a check, but only decisions in this namespace can paint a short world row.
pub(crate) fn cache_target<'a>(target: &'a str, text: &str, world: bool) -> Cow<'a, str> {
    if world && short(text) {
        // Re-evaluate only ambiguous labels: an old rejection is cached as
        // the source itself, so another look would otherwise never retry it.
        if crate::language::han_only(text) {
            format!("world-roundtrip-han-v2/{target}").into()
        } else {
            format!("{CHECKED}{target}").into()
        }
    } else if world && long(text) && is_latin(text) {
        format!("{WEIGHED}{target}").into()
    } else {
        target.into()
    }
}

/// Which of the lines waiting, the most looked at first, are asked for next. One of three words or more takes several times as
/// long as a short label: it never goes with others nor before them, so a sign's short labels wait for none of its long ones,
/// and one that comes meanwhile waits for one long line at most.
pub(crate) fn asked_together<'a>(waiting: impl Iterator<Item = &'a str>, weighed: bool) -> Vec<String> {
    let (mut keys, mut slow) = (Vec::<String>::new(), None);
    for key in waiting {
        if weighed && long(key) && crate::language::guess(key).is_none_or(|l| crate::language::primary(&l) == "en") {
            slow.get_or_insert(key);
        } else if keys.len() < crate::core::MOST_IN_BATCH && !keys.iter().any(|k| k == key) {
            keys.push(key.to_owned());
        }
    }
    if keys.is_empty() { keys.extend(slow.map(str::to_owned)); }
    keys
}

pub(crate) fn translate(
    model: &mut dyn Translator,
    batch: &Batch,
    world: bool,
    cached: &[Option<String>],
    each: &mut dyn FnMut(usize, String),
) -> Result<(), Failure> {
    if !world || !batch.lines.iter().any(|line| short(&line.text) || model.weighs() && long(&line.text)) {
        return crate::addresses::translate_each(model, batch, each);
    }
    if !model.weighs() {
        return compared(model, batch, cached, each);
    }
    let english = |line: &Item| {
        crate::language::primary(line.source.as_deref().unwrap_or("en")) == "en"
            && crate::language::primary(&batch.target) != "en"
            && !crate::addresses::only(&line.text)
    };
    let (labels, others): (Vec<usize>, Vec<usize>) = (0..batch.lines.len()).partition(|&i| short(&batch.lines[i].text) && english(&batch.lines[i]));
    labelled(model, batch, &labels, each)?;
    let (lines, others): (Vec<usize>, Vec<usize>) = others.into_iter().partition(|&i| long(&batch.lines[i].text) && english(&batch.lines[i]));
    longer(model, batch, &lines, each)?;
    // "Y", "X": a letter alone (a controller's button) says nothing in any language.
    let (letters, others): (Vec<usize>, Vec<usize>) = others.into_iter().partition(|&i| is_a_letter(&batch.lines[i].text));
    for i in letters { each(i, batch.lines[i].text.clone()); }
    if others.is_empty() {
        return Ok(());
    }
    let rest = Batch { target: batch.target.clone(), lines: others.iter().map(|&i| batch.lines[i].clone()).collect() };
    let cached: Vec<Option<String>> = others.iter().map(|&i| cached.get(i).cloned().flatten()).collect();
    compared(model, &rest, &cached, &mut |i, text| each(others[i], text))
}

/// English labels of one or two words. In turn: the lists ([`crate::labels`], also a plural of theirs); the label put together
/// from its words ([`crate::phrases`]), written the way the translator finds most likely; the translator's own best answer
/// ([`answered`]); else as written, which a name is meant to be.
fn labelled(model: &mut dyn Translator, batch: &Batch, labels: &[usize], each: &mut dyn FnMut(usize, String)) -> Result<(), Failure> {
    let target = batch.target.as_str();
    let read: Vec<&str> = batch.lines.iter().map(|l| l.text.as_str()).collect();
    let batch = &Batch { target: batch.target.clone(), lines: batch.lines.iter().map(|l| Item { text: crate::labels::respelled(&l.text), source: l.source.clone() }).collect() };
    // One that stays as written stays as it was read.
    let each: &mut dyn FnMut(usize, String) = &mut |i, answer: String| each(i, if answer == batch.lines[i].text { read[i].to_owned() } else { answer });
    let mut left = Vec::new();
    for &i in labels {
        let text = &batch.lines[i].text;
        match crate::labels::label(text, target).map(str::to_owned).or_else(|| crate::phrases::inflected(text, target)) {
            Some(known) => each(i, capital_as(text, &known)),
            None => left.push(i),
        }
    }
    // The words the lists do not have are asked alone, once: a label has two at most.
    let mut asked = HashMap::new();
    let mut put: Vec<(usize, Vec<String>)> = Vec::new();
    let mut whole = Vec::new();
    // Labels with a word the translator could not say for sure: only put together when it cannot say the whole either.
    let mut unsure: HashMap<usize, Vec<String>> = HashMap::new();
    let mut refused = std::collections::HashSet::new();
    for round in 0..3 {
        let mut words = Vec::<String>::new();
        let mut waiting = Vec::new();
        for i in left {
            match crate::phrases::ways(&batch.lines[i].text, target, &asked) {
                Ok(ways) if ways.is_empty() => whole.push(i),
                Ok(ways) if batch.lines[i].text.split_whitespace().any(|w| refused.contains(&crate::phrases::bare(w))) => {
                    unsure.insert(i, ways);
                    whole.push(i);
                }
                Ok(ways) => put.push((i, ways)),
                Err(word) if round < 2 => {
                    if !words.contains(&word) { words.push(word); }
                    waiting.push(i);
                }
                Err(_) => whole.push(i),
            }
        }
        left = waiting;
        if left.is_empty() { break; }
        // As the labels write them: a word in capitals or with one is as likely a name.
        let shown: Vec<String> = words.iter().map(|w| {
            let written = left.iter().flat_map(|&i| batch.lines[i].text.split_whitespace()).find(|t| crate::phrases::bare(t) == *w);
            written.map_or_else(|| w.clone(), |t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_owned())
        }).collect();
        let answers = answered(model, &shown, target)?;
        for ((word, shown), answer) in words.into_iter().zip(shown).zip(answers) {
            if answer.is_none() { refused.insert(word.clone()); }
            asked.insert(word, answer.map_or(crate::phrases::Word::Name(shown), crate::phrases::Word::Translated));
        }
    }
    let texts: Vec<String> = whole.iter().map(|&i| batch.lines[i].text.clone()).collect();
    for (&i, answer) in whole.iter().zip(answered(model, &texts, target)?) {
        let text = &batch.lines[i].text;
        match (answer, unsure.remove(&i)) {
            (Some(answer), _) => each(i, capital_as(text, &answer)),
            (None, Some(ways)) => put.push((i, ways)),
            (None, None) => each(i, text.clone()),
        }
    }
    let ways: Vec<(Item, String)> = put.iter().filter(|(_, ways)| ways.len() > 1).flat_map(|(i, ways)| {
        let line = item(&batch.lines[*i].text.to_lowercase(), "en");
        ways.iter().map(move |w| (line.clone(), w.clone()))
    }).collect();
    let weights = weights(model, &ways, target)?;
    let mut at = 0;
    for (i, ways) in &put {
        let mut best = 0;
        if ways.len() > 1 {
            let mine = &weights[at..at + ways.len()];
            best = (0..ways.len()).fold(0, |b, k| if mine[k] > mine[b] { k } else { b });
            at += ways.len();
        }
        each(*i, capital_as(&batch.lines[*i].text, &ways[best]));
    }
    Ok(())
}

/// English labels of three words or more, and short sentences. The translator takes "Hide Advanced Settings" for a name or a
/// sentence as often as for an order, and one wording of it for what another is not: each is asked as written, in lower case
/// and as a sentence, begun with the order or the thing the lists know it starts with, and put together from the lists where
/// they have every word ([`crate::phrases::parts`]). The likeliest both ways is kept, when it is likely enough.
fn longer(model: &mut dyn Translator, batch: &Batch, lines: &[usize], each: &mut dyn FnMut(usize, String)) -> Result<(), Failure> {
    let target = batch.target.as_str();
    let mut left = Vec::new();
    for &i in lines {
        let text = &batch.lines[i].text;
        match crate::labels::label(text, target) {
            Some(known) => each(i, capital_as(text, known)),
            None => left.push(i),
        }
    }
    for some in left.chunks(LINES_AT_ONCE) {
        let texts: Vec<&str> = some.iter().map(|&i| batch.lines[i].text.as_str()).collect();
        let mut best: Vec<Option<Weighed>> = vec![None; some.len()];
        // As written first: a sentence is most often right at once, and what follows takes four times as long.
        let mut found = Vec::new();
        let there = Batch { target: target.to_owned(), lines: texts.iter().map(|t| item(t, "en")).collect() };
        crate::addresses::translate_each(model, &there, &mut |n, answer| {
            if let Some(text) = texts.get(n) { found.push((n, tidied(text, &answer))); }
        })?;
        weighed(model, &texts, found, target, &mut best)?;
        let again: Vec<usize> = (0..some.len()).filter(|&n| {
            let sure = best[n].as_ref().is_some_and(|b| b.said.unsaid == 0 && b.whole >= SURE_A_WORD * words_in(texts[n]));
            if sure { each(some[n], shown(texts[n], best[n].as_ref())); }
            !sure
        }).collect();
        if again.is_empty() { continue; }
        // Which line, what is asked, and the order that follows its answer (Japanese).
        let mut asked: Vec<(usize, String, String)> = Vec::new();
        let mut begun: Vec<(usize, Item, String)> = Vec::new();
        let mut found = Vec::new();
        for &n in &again {
            let parts = crate::phrases::parts(texts[n], target);
            asked.extend(line_wordings(texts[n]).into_iter().map(|w| (n, w, String::new())));
            if let Some((rest, order)) = parts.ends { asked.push((n, rest.to_lowercase(), order)); }
            begun.extend(parts.starts.into_iter().map(|start| (n, item(texts[n], "en"), start)));
            found.extend(parts.ways.iter().map(|way| (n, capital_as(texts[n], way))));
        }
        let there = Batch { target: target.to_owned(), lines: asked.iter().map(|(_, w, _)| item(w, "en")).collect() };
        crate::addresses::translate_each(model, &there, &mut |k, answer| {
            if let Some((n, _, order)) = asked.get(k) {
                found.push((*n, if order.is_empty() { tidied(texts[*n], &answer) } else { format!("{}{order}", answer.trim().trim_end_matches(['。', '！', '.'])) }));
            }
        })?;
        if !begun.is_empty() {
            let rows: Vec<(Item, String)> = begun.iter().map(|(_, l, s)| (l.clone(), s.clone())).collect();
            for ((n, ..), answer) in begun.iter().zip(model.begin(&rows, target).unwrap_or_else(|| Ok(Vec::new()))?) { found.push((*n, tidied(texts[*n], &answer))); }
        }
        weighed(model, &texts, found, target, &mut best)?;
        for n in again { each(some[n], shown(texts[n], best[n].as_ref())); }
    }
    Ok(())
}

/// A translation of a line, how likely it is (there and back, less what it leaves out), and what it says of the line's words.
#[derive(Clone, Debug)]
struct Weighed {
    answer: String,
    whole: f32,
    said: crate::phrases::Said,
}

/// `answer` ended as `text` is, with its names written as there.
fn tidied(text: &str, answer: &str) -> String {
    let answer = answer.trim();
    let ends = text.ends_with(['.', '!', '?', '…', '。', '！', '？']);
    crate::phrases::names_as_written(text, if ends { answer } else { answer.trim_end_matches(['.', '。', '!', '！']).trim_end() })
}

fn words_in(text: &str) -> f32 {
    text.unicode_words().count() as f32 + 1.0
}

/// Puts the likeliest of `found` (a line's index in `texts`, a translation of it) in `best`, over what is there.
fn weighed(model: &mut dyn Translator, texts: &[&str], found: Vec<(usize, String)>, target: &str, best: &mut [Option<Weighed>]) -> Result<(), Failure> {
    let mut rows: Vec<(usize, String)> = Vec::new();
    for (n, answer) in found {
        if !answer.is_empty() && best[n].as_ref().is_none_or(|b| b.answer != answer) && !rows.iter().any(|(m, a)| *m == n && *a == answer) { rows.push((n, answer)); }
    }
    let low: Vec<String> = texts.iter().map(|t| t.to_lowercase()).collect();
    let forward: Vec<(Item, String)> = rows.iter().flat_map(|(n, a)| [(item(texts[*n], "en"), a.clone()), (item(&low[*n], "en"), a.to_lowercase())]).collect();
    let forward = weights(model, &forward, target)?;
    let back: Vec<(Item, String)> = rows.iter().flat_map(|(n, a)| [(item(a, target), low[*n].clone()), (item(a, target), texts[*n].to_owned())]).collect();
    let back = weights(model, &back, "en")?;
    for (k, (n, answer)) in rows.into_iter().enumerate() {
        let there = 0.5 * (forward[2 * k] + forward[2 * k + 1]);
        let again = back[2 * k].max(back[2 * k + 1]);
        let said = crate::phrases::said(texts[n], &answer, target);
        let english = crate::phrases::left_english(texts[n], &answer, target);
        let whole = there + again - LEFT_ENGLISH * english as f32 - UNSAID * said.unsaid as f32 - if said.order_unsaid { ORDER_UNSAID } else { 0.0 };
        #[cfg(test)]
        if std::env::var_os("ORBITERS_WEIGH_SHOW").is_some() {
            println!("LONG\t{target}\t{}\t{answer}\t{there:.1}\t{again:.1}\t{:.2}\t{}/{}", texts[n], whole / words_in(texts[n]), said.unsaid, said.known);
        }
        if best[n].as_ref().is_none_or(|b| whole > b.whole) { best[n] = Some(Weighed { answer, whole, said }); }
    }
    Ok(())
}

/// The translation to show for `text`: the text itself where none is likely enough. One that says every word the lists have
/// needs less; one that says none of several is about something else.
fn shown(text: &str, best: Option<&Weighed>) -> String {
    best.filter(|b| {
        let least = if b.said.unsaid == 0 && b.said.known > 1 { LEAST_A_WORD_ALL_SAID } else { LEAST_A_WORD };
        b.whole >= least * words_in(text) && !(b.said.known > 1 && b.said.unsaid == b.said.known)
    }).map_or_else(|| text.to_owned(), |b| capital_as(text, &b.answer))
}

/// Lines asked together by [`longer`], each in up to five wordings.
const LINES_AT_ONCE: usize = 3;
/// What an English word left in a translation costs it, where the lists have its translation.
const LEFT_ENGLISH: f32 = 4.0;
/// What a word it says nothing of costs it, where the lists have that word.
const UNSAID: f32 = 2.5;
/// What it costs when that word is the order the label starts with, besides.
const ORDER_UNSAID: f32 = 2.5;
/// The likelihood there and back together a translation of [`longer`] needs for each word of its label.
const LEAST_A_WORD: f32 = -5.2;
/// The same for one that says every word of its label the lists have.
const LEAST_A_WORD_ALL_SAID: f32 = -7.0;
/// From here the first answer is kept without asking further.
const SURE_A_WORD: f32 = -3.0;

/// Other wordings of a line: in lower case, and as a sentence.
fn line_wordings(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let low = text.to_lowercase();
    let mut sentence = capital_as("A", &low);
    if !sentence.ends_with(['.', '!', '?', '…', ':']) { sentence.push('.'); }
    for w in [low, sentence] {
        if w != text && !out.contains(&w) { out.push(w); }
    }
    out
}

fn is_a_letter(text: &str) -> bool {
    let text = text.trim();
    text.chars().count() == 1 && !crate::phrases::is_wide(text)
}

fn item(text: &str, source: &str) -> Item {
    Item { text: text.to_owned(), source: Some(source.to_owned()) }
}

fn weights(model: &mut dyn Translator, written: &[(Item, String)], target: &str) -> Result<Vec<f32>, Failure> {
    if written.is_empty() {
        return Ok(Vec::new());
    }
    let weights = model.weigh(written, target).unwrap_or_else(|| Ok(Vec::new()))?;
    if weights.len() == written.len() { Ok(weights) } else { Err(Failure::BadAnswer("weights missing".into())) } // i18n: not shown (log detail)
}

/// The likelihood a translation needs back into English, and there and back together, as logarithms: below them the label
/// stays as written. A lone word needs more, being as likely a name or a word cut short.
fn likely(text: &str, there: f32, back: f32) -> bool {
    let (least_back, least) = match (text.split_whitespace().nth(1), text.chars().count()) {
        (Some(_), _) => (-10.5, -15.0),
        (None, 5..) => (-8.5, -13.5),
        // "Tis", "Los": a piece of a word more often than a word.
        _ => (-5.0, -8.0),
    };
    back >= least_back && there + back >= least
}

/// The translator's best answer for each English label of `texts`; `None` where none is likely enough, or where it gives the
/// label back (a name). Each is asked as written, in lower case and after "the" ([`other_wordings`]), and of what comes
/// back the answer kept is the one the translator finds likeliest both ways: its translation back need not be the label
/// word for word, only a likely way to say it.
fn answered(model: &mut dyn Translator, texts: &[String], target: &str) -> Result<Vec<Option<String>>, Failure> {
    let mut out = Vec::with_capacity(texts.len());
    for some in texts.chunks(LABELS_AT_ONCE) {
        let asked: Vec<(usize, String)> =
            some.iter().enumerate().flat_map(|(n, t)| std::iter::once(t.clone()).chain(other_wordings(t)).map(move |w| (n, w))).collect();
        let mut found: Vec<Vec<String>> = vec![Vec::new(); some.len()];
        let there = Batch { target: target.to_owned(), lines: asked.iter().map(|(_, w)| item(w, "en")).collect() };
        crate::addresses::translate_each(model, &there, &mut |k, answer| {
            let Some(&(n, _)) = asked.get(k) else { return };
            let ending = |t: &str| t.trim_end_matches(['.', '!', '?', '。', '！']).trim().to_owned();
            let answer = crate::phrases::without_article(&if some[n].ends_with(['.', '!', '?']) { answer.trim().to_owned() } else { ending(&answer) }, target);
            let kept = answer.unicode_words().any(|w| some[n].unicode_words().any(|o| o.eq_ignore_ascii_case(w)));
            // An article alone ("Die" into "Les") is no translation of a label.
            let article = answer.chars().count() <= 3 && some[n].chars().count() <= 3 && !crate::phrases::is_wide(&answer);
            if !answer.is_empty() && !article && (!kept || crate::core::same_text(&answer, &some[n])) && !found[n].iter().any(|f| crate::core::same_text(f, &answer)) {
                found[n].push(answer);
            }
        })?;
        let rows: Vec<(usize, &String)> = found.iter().enumerate().flat_map(|(n, f)| f.iter().map(move |a| (n, a))).collect();
        let low = |n: usize| some[n].to_lowercase();
        let forward: Vec<(Item, String)> = rows.iter().flat_map(|(n, a)| [(item(&some[*n], "en"), (*a).clone()), (item(&low(*n), "en"), a.to_lowercase())]).collect();
        let forward = weights(model, &forward, target)?;
        let back: Vec<(Item, String)> = rows.iter().flat_map(|(n, a)| [(item(a, target), low(*n)), (item(a, target), format!("the {}", low(*n)))]).collect(); // i18n: not shown (asked of the translator)
        let back = weights(model, &back, "en")?;
        let mut best: Vec<Option<(f32, &String)>> = vec![None; some.len()];
        for (k, (n, answer)) in rows.iter().enumerate() {
            let there = 0.5 * (forward[2 * k] + forward[2 * k + 1]);
            let again = back[2 * k].max(back[2 * k + 1]);
            #[cfg(test)]
            if std::env::var_os("ORBITERS_WEIGH_SHOW").is_some() {
                println!("WEIGHED\t{target}\t{}\t{answer}\t{there:.1}\t{again:.1}", some[*n]);
            }
            let whole = there + again;
            if likely(&some[*n], there, again) && best[*n].is_none_or(|(b, _)| whole > b) {
                best[*n] = Some((whole, answer));
            }
        }
        out.extend(best.into_iter().zip(some).map(|(b, text)| b.map(|(_, a)| a.clone()).filter(|a| !crate::core::same_text(a, text))));
    }
    Ok(out)
}

/// Labels asked together by [`answered`], each in up to three wordings.
const LABELS_AT_ONCE: usize = 4;

/// Labels checked by what they come back as, word for word: for a translator that cannot weigh, and for languages other
/// than English.
fn compared(model: &mut dyn Translator, batch: &Batch, cached: &[Option<String>], each: &mut dyn FnMut(usize, String)) -> Result<(), Failure> {
    let mut unasked = Batch { target: batch.target.clone(), lines: Vec::new() };
    let mut indices = Vec::new();
    let mut reverse = BTreeMap::<String, Vec<(usize, String)>>::new();
    // English labels whose first answer was refused, or gave the label back: asked once more in other wordings.
    let mut again = Vec::new();
    let rewordable = |line: &Item| {
        crate::language::primary(line.source.as_deref().unwrap_or("en")) == "en" && crate::language::primary(&batch.target) != "en" && !other_wordings(&line.text).is_empty()
    };
    let mut forward = |i: usize, answer: String| {
        let line = &batch.lines[i];
        if !short(&line.text) {
            each(i, answer);
        } else if crate::core::same_text(&line.text, &answer) {
            if rewordable(line) { again.push(i) } else { each(i, answer) }
        } else {
            // The local model uses English for an undetermined Latin source. If that is
            // also the target, a translation back into it cannot establish a different source.
            let source = line.source.as_deref().unwrap_or("en");
            if crate::language::primary(source) == crate::language::primary(&batch.target) || answer.trim().is_empty() {
                each(i, line.text.clone());
            } else {
                reverse.entry(source.to_owned()).or_default().push((i, answer));
            }
        }
    };
    for (i, line) in batch.lines.iter().enumerate() {
        if let Some(answer) = cached.get(i).and_then(Option::as_ref) {
            forward(i, answer.clone());
        } else {
            indices.push(i);
            unasked.lines.push(line.clone());
        }
    }
    if !indices.is_empty() {
        crate::addresses::translate_each(model, &unasked, &mut |i, text| {
            if let Some(&j) = indices.get(i) {
                forward(j, text);
            }
        })?;
    }
    let mut japanese = Vec::new();
    for (source, rows) in reverse {
        let back =
            Batch { target: source.clone(), lines: rows.iter().map(|(_, text)| Item { text: text.clone(), source: Some(batch.target.clone()) }).collect() };
        crate::addresses::translate_each(model, &back, &mut |k, text| {
            if let Some((i, answer)) = rows.get(k) {
                let original = &batch.lines[*i].text;
                if agrees(original, &text, &source) {
                    each(*i, answer.clone());
                } else if source == "zh" && crate::language::han_only(original) && crate::language::primary(&batch.target) != "ja" {
                    // A Chinese return can change both script and wording.
                    // Require the same exact check in Japanese before painting.
                    japanese.push((*i, answer.clone()));
                } else if rewordable(&batch.lines[*i]) {
                    again.push(*i);
                } else {
                    each(*i, original.clone());
                }
            }
        })?;
    }
    if !japanese.is_empty() {
        let back = Batch {
            target: "ja".into(),
            lines: japanese.iter().map(|(_, text)| Item { text: text.clone(), source: Some(batch.target.clone()) }).collect(),
        };
        crate::addresses::translate_each(model, &back, &mut |k, text| {
            if let Some((i, answer)) = japanese.get(k) {
                let original = &batch.lines[*i].text;
                each(*i, if agrees(original, &text, "ja") { answer } else { original }.clone());
            }
        })?;
    }
    for some in again.chunks(REWORDED_AT_ONCE) {
        reworded(model, batch, some, each)?;
    }
    Ok(())
}

/// Labels asked again in one pass (each in two wordings): as many lines as an ordinary batch at most.
const REWORDED_AT_ONCE: usize = crate::core::MOST_IN_BATCH / 2;

/// A lone capitalised word reads as a name to the built-in translator, which gives it back or guesses. The same word in
/// lower case, or after "the", reads as a word.
fn other_wordings(text: &str) -> Vec<String> {
    if !text.chars().all(|c| c.is_ascii_alphabetic() || matches!(c, ' ' | '-' | '\'')) {
        return Vec::new();
    }
    let lower = text.to_ascii_lowercase();
    let mut out = Vec::new();
    if lower != text {
        out.push(lower.clone());
    }
    if !lower.starts_with("the ") {
        out.push(format!("the {lower}")); // i18n: not shown (asked of the translator)
    }
    out
}

/// The labels at `some` asked in their other wordings, each answer checked as the first one was: the first that comes back
/// as the label is kept. None does: the label itself, as before.
fn reworded(model: &mut dyn Translator, batch: &Batch, some: &[usize], each: &mut dyn FnMut(usize, String)) -> Result<(), Failure> {
    let asked: Vec<(usize, String)> = some.iter().flat_map(|&i| other_wordings(&batch.lines[i].text).into_iter().map(move |w| (i, w))).collect();
    let mut answers = vec![String::new(); asked.len()];
    let there = Batch { target: batch.target.clone(), lines: asked.iter().map(|(_, w)| item(w, "en")).collect() };
    crate::addresses::translate_each(model, &there, &mut |k, text| {
        if let Some(a) = answers.get_mut(k) { *a = text; }
    })?;
    // "the twilight" answered "le twilight" comes back as the label without having been translated.
    let translated = |i: usize, answer: &str| {
        let original = &batch.lines[i].text;
        !answer.trim().is_empty() && !answer.unicode_words().any(|w| original.unicode_words().any(|o| o.eq_ignore_ascii_case(w)))
    };
    let checked: Vec<usize> = (0..asked.len()).filter(|&k| translated(asked[k].0, &answers[k])).collect();
    let mut kept: Vec<Option<usize>> = vec![None; some.len()];
    if !checked.is_empty() {
        let mut agreed = vec![false; asked.len()];
        let back = Batch { target: "en".into(), lines: checked.iter().map(|&k| item(&answers[k], &batch.target)).collect() };
        crate::addresses::translate_each(model, &back, &mut |n, text| {
            if let Some(&k) = checked.get(n) { agreed[k] = agrees(&batch.lines[asked[k].0].text, &text, "en"); }
        })?;
        for (n, &i) in some.iter().enumerate() {
            kept[n] = (0..asked.len()).find(|&k| asked[k].0 == i && agreed[k]);
        }
    }
    for (n, &i) in some.iter().enumerate() {
        let original = &batch.lines[i].text;
        each(i, kept[n].map_or_else(|| original.clone(), |k| capital_as(original, &answers[k])));
    }
    Ok(())
}

/// `answer` starting with a capital where `original` does.
fn capital_as(original: &str, answer: &str) -> String {
    let mut letters = answer.chars();
    match letters.next() {
        Some(first) if original.chars().next().is_some_and(char::is_uppercase) => first.to_uppercase().chain(letters).collect(),
        _ => answer.to_owned(),
    }
}

/// [`agrees_as_read`], or with the reader's one look-alike put right: a full-width slash "／" between two words is read as the
/// katakana "ノ", which is drawn the same (batch 1209, Enzo's board: "プロデューサー／ディレクター" read "プロデューサーノディレクター",
/// its translation then never shown in a headset). Where the translation back writes a slash, a "ノ" read is taken as one.
fn agrees(original: &str, returned: &str, language: &str) -> bool {
    agrees_as_read(original, returned, language)
        || returned.contains(['/', '／']) && original.contains('ノ') && agrees_as_read(&original.replace('ノ', "/"), returned, language)
}

/// Keep the same words in the same order. No edit distance: a similar spelling can
/// describe an entirely different concept. Only English has an inflection rule here.
fn agrees_as_read(original: &str, returned: &str, language: &str) -> bool {
    fn words(s: &str) -> Vec<String> {
        s.unicode_words().map(|w| w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()).collect()
    }
    let english = crate::language::primary(language) == "en";
    let same = |left: Vec<String>, right: Vec<String>| {
        let start = |s: &[String]| usize::from(english && s.len() > 1 && s[0] == "the");
        let (left, right) = (&left[start(&left)..], &right[start(&right)..]);
        !left.is_empty() && left.len() == right.len() && left.iter().zip(right).all(|(a, b)| a == b || english && (regular_form(a, b) || regular_form(b, a)))
    };
    if same(words(original), words(returned)) {
        return true;
    }
    // A hyphen or apostrophe sometimes divides a token in one reading only.
    let unpunctuated = |s: &str| {
        s.split_whitespace()
            .map(|w| w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>())
            .filter(|w| !w.is_empty())
            .collect()
    };
    same(unpunctuated(original), unpunctuated(returned))
}

/// Regular English grammatical endings. Require the complete base; fuzzy
/// prefixes would allow a new noun such as "collision" to confirm "colliders".
fn regular_form(base: &str, form: &str) -> bool {
    if regular_plural(base, form) {
        return true;
    }
    if base.len() < 3 || !base.bytes().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    if let Some(stem) = base.strip_suffix('e') {
        return form.strip_suffix('d') == Some(base) || form.strip_suffix("ing") == Some(stem) || form.strip_suffix("ing") == Some(base);
    }
    if let Some(stem) = base.strip_suffix('y') {
        if stem.ends_with(|c: char| !"aeiou".contains(c)) {
            return form.strip_suffix("ied") == Some(stem) || form.strip_suffix("ing") == Some(base);
        }
    }
    let letters = base.as_bytes();
    let last = letters[letters.len() - 1];
    let penultimate = letters[letters.len() - 2];
    let stem = form.strip_suffix("ed").or_else(|| form.strip_suffix("ing"));
    let vowels = b"aeiou";
    if vowels.contains(&penultimate) && !b"aeiouwxy".contains(&last) && !vowels.contains(&letters[letters.len() - 3]) {
        if stem.and_then(|s| s.strip_suffix(char::from(last))) == Some(base) {
            return true;
        }
        if letters.iter().filter(|c| vowels.contains(c)).count() == 1 {
            return false;
        }
    }
    stem == Some(base)
}

/// Singular and regular plural, including consonant-y and sibilant endings.
/// Keep numbers and very short forms literal.
fn regular_plural(singular: &str, plural: &str) -> bool {
    if singular.len() < 3 || !singular.bytes().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    if let Some(base) = singular.strip_suffix('y') {
        if base.ends_with(|c: char| !"aeiou".contains(c)) {
            return plural.strip_suffix("ies") == Some(base);
        }
    }
    if singular.ends_with(['s', 'x', 'z']) || singular.ends_with("ch") || singular.ends_with("sh") {
        return plural.strip_suffix("es") == Some(singular);
    }
    plural.strip_suffix('s') == Some(singular)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_han_labels_require_an_exact_return_in_either_language() {
        struct Model;
        impl Translator for Model {
            fn translate(&mut self, b: &Batch) -> Result<Vec<String>, Failure> {
                Ok(match b.target.as_str() {
                    "zh" => vec!["镜子".into(), "海".into(), "雨".into()],
                    "ja" => {
                        assert_eq!(b.lines.len(), 2);
                        vec!["鏡".into(), "海".into()]
                    }
                    _ => panic!("expected only reverse reads"),
                })
            }
        }
        let batch = Batch { target: "fr".into(), lines: ["鏡", "水", "雨"].map(|s| Item { text: s.into(), source: crate::language::guess(s).map(str::to_owned) }).to_vec() };
        let mut out = vec![String::new(); 3];
        let cached = ["Le miroir", "La mer", "La pluie"].map(|s| Some(s.into()));
        translate(&mut Model, &batch, true, &cached, &mut |i, t| out[i] = t).unwrap();
        assert_eq!(out, ["Le miroir", "水", "La pluie"]);
        assert_ne!(cache_target("fr", "鏡", true), "world-roundtrip-v2/fr");
        assert_eq!(cache_target("fr", "On", true), "world-roundtrip-v2/fr");
        assert_eq!(cache_target("fr", "鏡", false), "fr");
    }

    #[test]
    #[ignore = "requires installed OCR and translation models and an offline capture of two mirror labels"]
    fn read_both_mirror_labels_and_verify_their_french_translation() {
        let picture = crate::picture::Picture::load_png(std::path::Path::new(&std::env::var("ORBITERS_MIRROR_PAIR").unwrap())).unwrap();
        let mut engine = crate::pipeline::Engine::load(2).unwrap();
        let area = [0, 0, picture.width, picture.height];
        let (read, _) = engine.read_masked(picture.view(), [0; 2], area, None, &[]).unwrap();
        let labels: Vec<_> = read.complete.iter().filter(|l| l.text == "鏡").collect();
        assert_eq!(labels.len(), 2);
        let mut model = crate::builtin::Builtin::load(2).unwrap();
        let batch = Batch { target: "fr".into(), lines: vec![Item { text: labels[0].text.clone(), source: crate::language::guess(&labels[0].text).map(str::to_owned) }] };
        let mut answers = vec![];
        translate(&mut model, &batch, true, &[], &mut |_, text| answers.push(text)).unwrap();
        assert_eq!(answers.len(), 1);
        assert!(answers[0].to_lowercase().contains("miroir"), "{answers:?}");
    }

    /// Batch 1209: a slash read as "ノ" still agrees with a translation back that writes the slash; nothing else is let through by it.
    #[test]
    fn a_slash_read_as_no_agrees_with_its_translation_back() {
        assert!(agrees("プロデューサーノディレクター", "プロデューサー / ディレクター", "ja"));
        assert!(agrees("3Dモデラーノデザイナー", "3Dモデラー／デザイナー", "ja"));
        assert!(!agrees("プロデューサーノディレクター", "プロデューサー", "ja"));
        assert!(!agrees("プロデューサーノディレクター", "プロデューサー / デザイナー", "ja"));
        assert!(agrees("ノート", "ノート", "ja"));
        // A real "ノ" in a word is not a slash: with one back, nothing more agrees than before.
        assert!(!agrees("ノートノメモ", "ノート / メモ", "ja"));
    }
    /// Re-evaluate the measured provider answers with the exact production classifier.
    #[test]
    #[ignore = "requires a JSON recording of source, language, forward and reverse answers"]
    fn measured_short_source_decisions() {
        let path = std::env::var("ORBITERS_ROUNDTRIP_CASES").unwrap();
        let rows: Vec<[String; 4]> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for [source, lang, forward, back] in rows {
            let outcome = if crate::addresses::only(&source) {
                "address/code"
            } else if !short(&source) {
                "outside guard"
            } else if crate::core::same_text(&source, &forward) {
                "identical"
            } else if lang != "fr" && agrees(&source, &back, &lang) {
                "keep"
            } else {
                "reject"
            };
            println!("MEASURED {}", serde_json::to_string(&[source, lang, forward, back, outcome.to_owned()]).unwrap());
        }
    }

    #[test]
    fn short_sources_require_the_same_meaningful_words() {
        for (src, back) in [
            ("Chairs", "chair"),
            ("Rain", "The rain!"),
            ("Pickups", "Pickup"),
            ("Cities", "city"),
            ("Boxes", "box"),
            ("Live Now", "Live now"),
            ("Board", "Boarding"),
            ("Close", "Closed"),
            ("carry", "carried"),
            ("Stop", "Stopping"),
            ("Pick-ups", "Pickups"),
        ] {
            assert!(agrees(src, back, "en"));
        }
        for (src, back) in [
            ("Iwilignt", "He is"),
            ("Pens", "thought"),
            ("Ambience", "Ambition"),
            ("fo", "Fury"),
            ("Rain", "No rain"),
            ("Colliders", "Collision"),
            ("Respawn Pickups", "The Pickups"),
            ("Open", "Open later"),
            ("04", "4"),
            ("hop", "hoping"),
        ] {
            assert!(!agrees(src, back, "en"));
        }
        assert!(!agrees("les", "le", "fr"));
        assert!(!short("This is three") && !short("这是完整的一句话"));
    }

    #[test]
    fn refusals_kept_by_earlier_versions_are_asked_again_and_their_answers_stay() {
        assert_eq!(kept_from_before("world-roundtrip-v1/fr", "Pens", "Pens"), None);
        assert_eq!(kept_from_before("world-roundtrip-v1/fr", "Chairs", "Chaise").as_deref(), Some("world-roundtrip-v2/fr"));
        assert_eq!(kept_from_before("world-roundtrip-v2/fr", "Pens", "Pens").as_deref(), Some("world-roundtrip-v2/fr"));
        assert_eq!(kept_from_before("fr", "Info", "Info").as_deref(), Some("fr"));
    }

    #[test]
    fn historic_answers_need_one_reverse_read_and_rejections_are_cacheable() {
        struct Model(Vec<Batch>);
        impl Translator for Model {
            fn translate(&mut self, b: &Batch) -> Result<Vec<String>, Failure> {
                self.0.push(b.clone());
                Ok(b.lines
                    .iter()
                    .map(|l| {
                        match (b.target.as_str(), l.text.as_str()) {
                            ("fr", "Chairs") => "Chaise",
                            ("en", "Chaise") => "chair",
                            ("en", "Il est") => "He is",
                            ("fr", "See the board") => "Voir le tableau",
                            ("fr", "iwilignt" | "the iwilignt") => "Il est",
                            ("fr", "twilight") => "crépuscule",
                            ("fr", "the twilight") => "le twilight",
                            ("en", "crépuscule") => "twilight",
                            any => panic!("unexpected request {any:?}"),
                        }
                        .to_owned()
                    })
                    .collect())
            }
        }
        let mut model = Model(Vec::new());
        let keys = ["Iwilignt", "Chairs", "Twilight", "See the board"];
        let batch = Batch { target: "fr".into(), lines: keys.iter().map(|s| Item { text: (*s).into(), source: Some("en".into()) }).collect() };
        let mut out = vec![String::new(); 4];
        translate(&mut model, &batch, true, &[Some("Il est".into()), None, Some("Twilight".into()), None], &mut |i, text| out[i] = text).unwrap();
        // "Twilight" was given back as it is: asked again in lower case, it is translated and comes back as the label. The
        // misread word is still refused, whatever its wording.
        assert_eq!(out, ["Iwilignt", "Chaise", "Crépuscule", "Voir le tableau"]);
        assert_eq!(model.0.len(), 4, "one pass there and one back for the refused, together");
        let mut cache = crate::provider::Cache::default();
        for (i, key) in keys.iter().enumerate() {
            cache.put(&cache_target("fr", key, true), key, out[i].clone());
        }
        for (i, key) in keys.iter().enumerate() {
            assert_eq!(cache.get(&cache_target("fr", key, true), key), Some(&out[i]));
        }
    }

    /// "Hide Advanced Settings" answered with something else as written: the other wordings and the order the lists know are
    /// asked, and the likeliest is shown. A line nothing likely comes back for stays as written; a sure sentence is asked once.
    #[test]
    fn a_longer_label_shows_its_likeliest_translation_or_stays() {
        struct Model { asked: usize }
        impl Translator for Model {
            fn translate(&mut self, b: &Batch) -> Result<Vec<String>, Failure> {
                self.asked += b.lines.len();
                Ok(b.lines.iter().map(|l| match l.text.as_str() {
                    "What would you like to do?" => "Que voulez-vous faire ?".into(),
                    t if t.to_lowercase().contains("zorblax") => "La cabane au bord du lac".into(),
                    _ => "Mettre en place les paramètres".into(),
                }).collect())
            }
            fn weighs(&self) -> bool { true }
            fn begin(&mut self, lines: &[(Item, String)], _: &str) -> Option<Result<Vec<String>, Failure>> {
                Some(Ok(lines.iter().map(|(_, start)| format!("{start} quelque chose")).collect()))
            }
            fn weigh(&mut self, written: &[(Item, String)], _: &str) -> Option<Result<Vec<f32>, Failure>> {
                let good = ["masquer les paramètres avancés", "que voulez-vous faire ?"];
                Some(Ok(written.iter().map(|(l, w)| if good.iter().any(|g| l.text.to_lowercase() == *g || w.to_lowercase() == *g) { -2.0 } else { -20.0 }).collect()))
            }
        }
        let keys = ["Hide Advanced Settings", "What would you like to do?", "Zorblax Of Zorblax"];
        let batch = Batch { target: "fr".into(), lines: keys.iter().map(|s| Item { text: (*s).into(), source: Some("en".into()) }).collect() };
        let mut out = vec![String::new(); 3];
        let mut model = Model { asked: 0 };
        translate(&mut model, &batch, true, &[], &mut |i, text| out[i] = text).unwrap();
        assert_eq!(out, ["Masquer les paramètres avancés", "Que voulez-vous faire ?", "Zorblax Of Zorblax"]);
        assert_eq!(model.asked, 3 + 4, "the sentence once, the two others in two more wordings");
        assert_ne!(cache_target("fr", keys[0], true), "fr", "what earlier versions kept unweighed is asked again");
        assert_eq!(cache_target("fr", keys[0], false), "fr");
    }

    #[test]
    fn a_long_label_never_holds_up_the_short_ones_of_its_sign() {
        let sign = ["Hide Advanced Settings", "Pens", "Open Link In New Tab", "Chairs", "Pens"];
        assert_eq!(asked_together(sign.into_iter(), true), ["Pens", "Chairs"]);
        assert_eq!(asked_together([sign[0], sign[2]].into_iter(), true), [sign[0]]);
        assert_eq!(asked_together(["a"; 0].into_iter(), true), Vec::<String>::new());
        let many: Vec<String> = (0..20).map(|i| format!("Room {i}")).collect();
        assert_eq!(asked_together(many.iter().map(String::as_str), true).len(), crate::core::MOST_IN_BATCH);
        // Nothing is weighed outside the world or by a service: the lines go together, as they come.
        assert_eq!(asked_together(sign.into_iter(), false).len(), 4);
        // Nor from another language than English.
        let french = ["Bienvenue dans notre monde", "Merci de votre visite chez nous"];
        assert_eq!(asked_together(french.into_iter(), true), french);
    }

    /// When each label of a sign (ORBITERS_LABELS) is there, asked for as the app does. By hand, on an idle computer.
    #[test]
    #[ignore = "requires the built-in translator and ORBITERS_LABELS, a file of English labels"]
    fn a_sign_as_it_is_filled() {
        let labels = std::fs::read_to_string(std::env::var("ORBITERS_LABELS").unwrap()).unwrap();
        let threads = std::env::var("ORBITERS_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(2);
        let mut model = crate::builtin::Builtin::load(threads).unwrap();
        for target in ["fr", "es", "pt-BR", "ja"] {
            let mut waiting: Vec<&str> = labels.lines().filter(|l| !l.is_empty()).collect();
            let started = std::time::Instant::now();
            while !waiting.is_empty() {
                let keys = asked_together(waiting.iter().copied(), true);
                let batch = Batch { target: target.into(), lines: keys.iter().map(|l| Item { text: l.clone(), source: crate::language::guess(l).map(str::to_owned) }).collect() };
                translate(&mut model, &batch, true, &[], &mut |i, text| println!("LABEL\t{target}\t{}\t{text}\t{:?}", keys[i], started.elapsed())).unwrap();
                waiting.retain(|w| !keys.iter().any(|k| k == w));
            }
            println!("TIME\t{target}\t{:?}", started.elapsed());
        }
    }

    /// Every label of a list, in the four languages, by the real translator, for a person to read. The same test run on an
    /// older version says what that one showed.
    #[test]
    #[ignore = "requires the built-in translator and ORBITERS_LABELS, a file of English labels"]
    fn labels_as_they_are_shown() {
        let labels = std::fs::read_to_string(std::env::var("ORBITERS_LABELS").unwrap()).unwrap();
        let labels: Vec<&str> = labels.lines().filter(|l| !l.is_empty()).collect();
        let mut model = crate::builtin::Builtin::load(4).unwrap();
        let only = std::env::var("ORBITERS_TARGETS").unwrap_or_default();
        for target in ["fr", "es", "pt-BR", "ja"].into_iter().filter(|t| only.is_empty() || only.split(',').any(|o| o == *t)) {
            let started = std::time::Instant::now();
            for some in labels.chunks(crate::core::MOST_IN_BATCH) {
                let batch = Batch { target: target.into(), lines: some.iter().map(|l| Item { text: (*l).into(), source: crate::language::guess(l).map(str::to_owned) }).collect() };
                translate(&mut model, &batch, true, &[], &mut |i, text| println!("LABEL\t{target}\t{}\t{text}", some[i])).unwrap();
            }
            println!("TIME\t{target}\t{} labels\t{:?}", labels.len(), started.elapsed());
        }
    }
}
