//! The translator built into the app, for a computer with no AI app: Meta's M2M100 418M (MIT), one model for 100
//! languages, int8 ONNX (Xenova's export), through the ONNX Runtime the app already ships, on the processor. Downloaded the
//! first time it is needed (632 MB). Measured on this computer (i7-12700K, two threads, 2026-11-13): 0.2 to 1 s a line,
//! greedy; good on simple signs and chat, weak on dense notices ("関係者以外立入禁止" came out "Prohibited entrance outside
//! of the entity"). An AI app on the computer or the network translates better and is preferred when one answers.
//!
//! The tokenizer is SentencePiece's BPE, read from its model file: pieces merged pair by pair, the highest-scoring merge
//! first, as SentencePiece does; their ids are M2M100's `vocab.json`'s. Generation is greedy with the decoder's cache.

use crate::models::ModelFile;
use crate::provider::{Batch, Failure, Translator};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

macro_rules! xenova {
    ($file:literal) => {
        concat!("https://huggingface.co/Xenova/m2m100_418M/resolve/", "9c374f0b7aca709787cea97b047bfbbd1559d177", "/", $file)
    };
}

pub const FILES: [ModelFile; 4] = [
    ModelFile { name: "m2m100-418m-encoder-int8.onnx", url: xenova!("onnx/encoder_model_quantized.onnx"), size: 287856370, sha256: "13a94e354a9140764eb81102d77d3ec6952d796e6f113c651eeb3c3443da0386" },
    ModelFile { name: "m2m100-418m-decoder-int8.onnx", url: xenova!("onnx/decoder_model_merged_quantized.onnx"), size: 344128178, sha256: "007654bcabb6cea6fd3bde34ce933137b431330b3755781145d7b6906270b45a" },
    ModelFile { name: "m2m100-418m-sentencepiece.model", url: xenova!("sentencepiece.bpe.model"), size: 2423393, sha256: "d8f7c76ed2a5e0822be39f0a4f95a55eb19c78f4593ce609e2edbc2aea4d380a" },
    ModelFile { name: "m2m100-418m-vocab.json", url: xenova!("vocab.json"), size: 3708092, sha256: "b6e77e474aeea8f441363aca7614317c06381f3eacfe10fb9856d5081d1074cc" },
];

/// M2M100's languages, in the order their tokens follow the vocabulary.
const LANGUAGES: &[&str] = &[
    "af", "am", "ar", "ast", "az", "ba", "be", "bg", "bn", "br", "bs", "ca", "ceb", "cs", "cy", "da", "de", "el", "en", "es", "et", "fa", "ff", "fi", "fr", "fy", "ga", "gd", "gl", "gu", "ha", "he", "hi", "hr", "ht", "hu", "hy", "id", "ig", "ilo", "is", "it", "ja", "jv", "ka", "kk", "km", "kn", "ko", "lb", "lg", "ln", "lo", "lt", "lv", "mg", "mk", "ml", "mn", "mr", "ms", "my", "ne", "nl", "no", "ns", "oc", "or", "pa", "pl", "ps", "pt", "ro", "ru", "sd", "si", "sk", "sl", "so", "sq", "sr", "ss", "su", "sv", "sw", "ta", "th", "tl", "tn", "tr", "uk", "ur", "uz", "vi", "wo", "xh", "yi", "yo", "zh", "zu",
];
/// Earlier cache files used a table that omitted Somali: source and target
/// IDs from that slot through the last language were selected incorrectly.
pub(crate) fn formerly_misrouted(tag: &str) -> bool {
    let code = crate::language::primary(tag);
    LANGUAGES.iter().rev().take_while(|&&lang| lang != "sl").any(|&lang| lang == code)
}

fn language_token(vocabulary_len: usize, tag: &str) -> Option<i64> {
    let primary = crate::language::primary(tag);
    LANGUAGES.iter().position(|code| *code == primary).map(|i| (vocabulary_len + i) as i64)
}

const EOS: i64 = 2;
const UNK: i64 = 3;
const PAD: i64 = 1;
/// Tokens a translation may take at most: a line on a sign.
const MOST_TOKENS: usize = 64;
/// Translations weighed in one step ([`Builtin::weigh`]): a label's are a few tokens each.
const WEIGHED_AT_ONCE: usize = 8;

/// SentencePiece's BPE pieces and their scores, from a `.model` file (a protobuf: field 1 holds each piece, whose field 1 is
/// its text and field 2 its score).
pub struct Pieces {
    score: HashMap<String, f32>,
}

fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*at)?;
        *at += 1;
        v |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

impl Pieces {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let mut score = HashMap::new();
        let mut at = 0;
        while at < bytes.len() {
            let key = varint(bytes, &mut at)?;
            let (field, wire) = (key >> 3, key & 7);
            match wire {
                0 => {
                    varint(bytes, &mut at)?;
                }
                1 => at += 8,
                5 => at += 4,
                2 => {
                    let len = varint(bytes, &mut at)? as usize;
                    let body = bytes.get(at..at + len)?;
                    at += len;
                    if field == 1 {
                        let (mut text, mut s, mut i) = (None, 0f32, 0);
                        while i < body.len() {
                            let k = varint(body, &mut i)?;
                            match (k >> 3, k & 7) {
                                (1, 2) => {
                                    let l = varint(body, &mut i)? as usize;
                                    text = Some(String::from_utf8_lossy(body.get(i..i + l)?).into_owned());
                                    i += l;
                                }
                                (2, 5) => {
                                    s = f32::from_le_bytes(body.get(i..i + 4)?.try_into().ok()?);
                                    i += 4;
                                }
                                (_, 0) => {
                                    varint(body, &mut i)?;
                                }
                                (_, 2) => {
                                    let l = varint(body, &mut i)? as usize;
                                    i += l;
                                }
                                (_, 5) => i += 4,
                                (_, 1) => i += 8,
                                _ => return None,
                            }
                        }
                        if let Some(t) = text {
                            score.insert(t, s);
                        }
                    }
                }
                _ => return None,
            }
        }
        (!score.is_empty()).then_some(Self { score })
    }

    /// A text as pieces: spaces as "▁", one before the text, then the best-scoring merges first.
    pub fn encode(&self, text: &str) -> Vec<String> {
        let normal = format!("▁{}", text.split_whitespace().collect::<Vec<_>>().join("▁"));
        let mut parts: Vec<String> = normal.chars().map(|c| c.to_string()).collect();
        // What each part and the next one score as one piece: a merge changes its neighbours' only (N4N-21).
        let score = |pair: &[String]| self.score.get(&pair.concat()).copied();
        let mut scores: Vec<Option<f32>> = parts.windows(2).map(score).collect();
        loop {
            // The first of the best.
            let mut best: Option<(usize, f32)> = None;
            for (i, s) in scores.iter().enumerate() {
                if let Some(s) = s.filter(|s| best.is_none_or(|(_, b)| *s > b)) {
                    best = Some((i, s));
                }
            }
            let Some((i, _)) = best else { break };
            let next = parts.remove(i + 1);
            parts[i].push_str(&next);
            scores.remove(i);
            for at in i.saturating_sub(1)..(i + 1).min(scores.len()) {
                scores[at] = score(&parts[at..at + 2]);
            }
        }
        parts
    }
}

pub struct Builtin {
    encoder: ort::session::Session,
    decoder: ort::session::Session,
    pieces: Pieces,
    ids: HashMap<String, i64>,
    words: HashMap<i64, String>,
    /// The decoder's cache inputs (`past_key_values.N.decoder.key` …) and its heads and head size.
    past: Vec<String>,
    heads: usize,
    head_size: usize,
    /// The decoder's steps of the last [`Builtin::lines`].
    pub steps: usize,
    /// Set when nobody waits for its translations any more ([`Translator::stop_when`]): a batch ends at the next step.
    stop: Option<Arc<AtomicBool>>,
}

impl Builtin {
    pub fn installed() -> bool {
        FILES.iter().all(crate::models::present)
    }

    pub fn load(threads: usize) -> anyhow::Result<Self> {
        Self::load_with(threads, false)
    }

    /// With the decoder's threads spinning between its many small steps, or not (`tests/still.rs` measures both).
    pub fn load_with(threads: usize, spinning: bool) -> anyhow::Result<Self> {
        let path = |f: &ModelFile| crate::models::path(f);
        anyhow::ensure!(Self::installed(), "the built-in translator is not downloaded"); // i18n: not shown (log detail)
        let encoder = Self::encoder(&path(&FILES[0]), threads)?;
        let decoder = Self::decoder(&path(&FILES[1]), threads, spinning)?;
        let pieces = Pieces::parse(&std::fs::read(path(&FILES[2]))?).ok_or_else(|| anyhow::anyhow!("unreadable SentencePiece model"))?; // i18n: not shown (log detail)
        let ids: HashMap<String, i64> = serde_json::from_str(&std::fs::read_to_string(path(&FILES[3]))?)?;
        let words = ids.iter().map(|(k, v)| (*v, k.clone())).collect();
        let past: Vec<String> = decoder.inputs.iter().map(|i| i.name.clone()).filter(|n| n.starts_with("past_key_values")).collect();
        Ok(Self { encoder, decoder, pieces, ids, words, past, heads: 16, head_size: 64, steps: 0, stop: None })
    }

    /// The encoder with its weights mapped from the downloaded file ([`crate::lm_parts::encoder`]: 125 MB less of the process's own), or as
    /// downloaded when that cannot be made or loaded (said in the log).
    fn encoder(original: &std::path::Path, threads: usize) -> anyhow::Result<ort::session::Session> {
        if crate::lm_parts::ON.load(std::sync::atomic::Ordering::Relaxed) {
            match crate::lm_parts::encoder(original) {
                Ok(mapped) => match crate::ocr::session(&mapped, threads) {
                    Ok(session) => return Ok(session),
                    Err(e) => {
                        eprintln!("translator: the mapped encoder did not load, the downloaded one is used: {e:#}"); // i18n: not shown (log detail)
                        let _ = std::fs::remove_file(&mapped);
                    }
                },
                Err(e) => eprintln!("translator: the encoder could not be mapped, the downloaded one is used: {e:#}"), // i18n: not shown (log detail)
            }
        }
        crate::ocr::session(original, threads)
    }

    /// The decoder with its shared table in parts ([`crate::lm_parts`]): the same translations, word for word; with the mapped encoder, the
    /// translator holds 456 MB loaded instead of 957, and at most 599 MB while translating instead of 2 028 (batch 1230, `translate_memory`).
    /// As downloaded when that cannot be made or loaded (said in the log).
    fn decoder(original: &std::path::Path, threads: usize, spinning: bool) -> anyhow::Result<ort::session::Session> {
        if !crate::lm_parts::ON.load(std::sync::atomic::Ordering::Relaxed) {
            return crate::ocr::session_with(original, threads, spinning);
        }
        match crate::lm_parts::decoder(original) {
            Ok(parts) => match crate::ocr::session_with(&parts, threads, spinning) {
                Ok(session) => return Ok(session),
                Err(e) => {
                    eprintln!("translator: the decoder in parts did not load, the downloaded one is used: {e:#}"); // i18n: not shown (log detail)
                    let _ = std::fs::remove_file(&parts);
                }
            },
            Err(e) => eprintln!("translator: the decoder could not be put in parts, the downloaded one is used: {e:#}"), // i18n: not shown (log detail)
        }
        crate::ocr::session_with(original, threads, spinning)
    }

    /// One line, greedy.
    pub fn line(&mut self, text: &str, source: &str, target: &str) -> anyhow::Result<String> {
        let mut out = None;
        self.lines(&[(text, source)], target, &mut |_, t| out = Some(t))?;
        out.ok_or_else(|| anyhow::anyhow!("no translation")) // i18n: not shown (log detail)
    }

    /// Several lines at once into `target`, greedy, each handed to `done` (its index, its translation) as soon as it is
    /// finished. One pass of the decoder serves every line: on the processor a step's time is mostly the reading of the
    /// model's weights (330 MB a step), about the same for one line or eight, so eight lines take not much longer than the
    /// longest of them alone (`tests/still.rs`, `the_built_in_translator_translates_lines_together`). A source language
    /// the model does not know is read as English.
    pub fn lines(&mut self, items: &[(&str, &str)], target: &str, done: &mut dyn FnMut(usize, String)) -> anyhow::Result<()> {
        self.decode(items, target, done)
    }

    /// Nothing more to translate for now ([`Translator::rest`]): the runs' scratch memory goes back to the system.
    pub fn rest(&mut self) {
        if let Err(e) = self.give_back() {
            eprintln!("translator: the scratch memory could not be given back: {e:#}"); // i18n: not shown (log detail)
        }
    }

    /// The runs' scratch memory back to the system once the translator is quiet (batch 1202 footprint). A step of the decoder needs
    /// about 520 MB of scratch whatever the batch (the output projection over M2M100's 128 112 tokens, made in 32-bit floats
    /// from the int8 weights at each run), a batch of eight lines about 1 GB; ONNX Runtime keeps it in its arena for the next
    /// run, so a translator that had translated once held 2 GB for as long as translation was on, 1 GB of it for nothing
    /// between batches. One tiny run of each session (a single token) with arena shrinkage gives it back; it is done once the
    /// translator has had nothing to do for [`crate::core::QUIET`], so that batches that follow each other keep their arena and
    /// their speed (a give-back after every batch cost each about 140 ms, `examples/translate_memory.rs`).
    fn give_back(&mut self) -> anyhow::Result<()> {
        use ort::value::Tensor;
        let e = |e: ort::Error| anyhow::anyhow!("{e}");
        let run = crate::ocr::lean_run()?;
        let mask = Tensor::from_array(([1usize, 1usize], vec![1i64])).map_err(e)?.into_dyn();
        let hidden = {
            let ids = Tensor::from_array(([1usize, 1usize], vec![EOS])).map_err(e)?.into_dyn();
            let outputs = self.encoder.run_with_options(ort::inputs!["input_ids" => &ids, "attention_mask" => &mask], &run).map_err(e)?;
            let (shape, values) = outputs[0].try_extract_tensor::<f32>().map_err(e)?;
            let shape: Vec<usize> = shape.iter().map(|d| *d as usize).collect();
            Tensor::from_array((shape, values.to_vec())).map_err(e)?.into_dyn()
        };
        let mut zeros = Vec::with_capacity(self.past.len());
        for _ in &self.past {
            zeros.push(Tensor::<f32>::from_array(([1, self.heads, 1, self.head_size], vec![0f32; self.heads * self.head_size])).map_err(e)?.into_dyn());
        }
        let mut inputs: Vec<(String, ort::session::SessionInputValue)> = vec![
            ("input_ids".into(), Tensor::from_array(([1usize, 1usize], vec![EOS])).map_err(e)?.into()),
            ("encoder_attention_mask".into(), (&mask).into()),
            ("encoder_hidden_states".into(), (&hidden).into()),
            ("use_cache_branch".into(), Tensor::from_array(([1usize], vec![false])).map_err(e)?.into()),
        ];
        for (name, zero) in self.past.iter().zip(&zeros) {
            inputs.push((name.clone(), zero.into()));
        }
        drop(self.decoder.run_with_options(inputs, &run).map_err(e)?);
        Ok(())
    }

    /// How likely the model finds each of `written` (a line, its language, a translation) as a translation into `target`: the
    /// logarithm, whole translation. One step of the decoder for [`WEIGHED_AT_ONCE`] of them: no more scratch memory than a batch of lines.
    pub fn weigh(&mut self, written: &[(&str, &str, &str)], target: &str) -> anyhow::Result<Vec<f32>> {
        use ort::value::Tensor;
        let e = |e: ort::Error| anyhow::anyhow!("{e}");
        let Some(tgt) = language_token(self.ids.len(), target) else { anyhow::bail!("language not known to the model") }; // i18n: not shown (log detail)
        let mut out = Vec::with_capacity(written.len());
        for some in written.chunks(WEIGHED_AT_ONCE) {
            if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Relaxed)) {
                anyhow::bail!("stopped: translation turned off"); // i18n: not shown (log detail)
            }
            let items: Vec<(&str, &str)> = some.iter().map(|w| (w.0, w.1)).collect();
            let (mask, hidden, _) = self.encoded(&items, tgt)?;
            let answers: Vec<Vec<i64>> = some
                .iter()
                .map(|w| {
                    let mut v: Vec<i64> = self.pieces.encode(w.2).iter().map(|p| *self.ids.get(p).unwrap_or(&UNK)).collect();
                    v.truncate(MOST_TOKENS);
                    v.push(EOS);
                    v
                })
                .collect();
            let (b, n) = (some.len(), answers.iter().map(Vec::len).max().unwrap_or(1) + 1);
            let feed: Vec<i64> = answers.iter().flat_map(|v| [EOS, tgt].into_iter().chain(v[..v.len() - 1].iter().copied()).chain(std::iter::repeat_n(PAD, n - 1 - v.len()))).collect();
            let mut zeros = Vec::with_capacity(self.past.len());
            for _ in &self.past {
                zeros.push(Tensor::<f32>::from_array(([b, self.heads, 1, self.head_size], vec![0f32; b * self.heads * self.head_size])).map_err(e)?.into_dyn());
            }
            let mut inputs: Vec<(String, ort::session::SessionInputValue)> = vec![
                ("input_ids".into(), Tensor::from_array(([b, n], feed)).map_err(e)?.into()),
                ("encoder_attention_mask".into(), (&mask).into()),
                ("encoder_hidden_states".into(), (&hidden).into()),
                ("use_cache_branch".into(), Tensor::from_array(([1usize], vec![false])).map_err(e)?.into()),
            ];
            for (name, zero) in self.past.iter().zip(&zeros) {
                inputs.push((name.clone(), zero.into()));
            }
            let outputs = self.decoder.run(inputs).map_err(e)?;
            let (shape, logits) = outputs[0].try_extract_tensor::<f32>().map_err(e)?;
            let vocab = shape[shape.len() - 1] as usize;
            for (r, answer) in answers.iter().enumerate() {
                out.push(answer.iter().enumerate().map(|(i, &token)| {
                    let row = &logits[(r * n + i + 1) * vocab..][..vocab];
                    let most = row.iter().copied().fold(f32::MIN, f32::max);
                    row[token as usize] - most - row.iter().map(|v| (v - most).exp()).sum::<f32>().ln()
                }).sum());
            }
        }
        Ok(out)
    }

    /// `items` through the encoder: their mask, what it makes of them, and how many tokens each is.
    fn encoded(&mut self, items: &[(&str, &str)], tgt: i64) -> anyhow::Result<(ort::value::DynValue, ort::value::DynValue, Vec<usize>)> {
        use ort::value::Tensor;
        let e = |e: ort::Error| anyhow::anyhow!("{e}");
        let english = language_token(self.ids.len(), "en").unwrap_or(tgt);
        let inputs: Vec<Vec<i64>> = items
            .iter()
            .map(|(text, source)| {
                let mut v = vec![language_token(self.ids.len(), source).unwrap_or(english)];
                v.extend(self.pieces.encode(text).iter().map(|p| *self.ids.get(p).unwrap_or(&UNK)));
                v.truncate(MOST_TOKENS);
                v.push(EOS);
                v
            })
            .collect();
        let b = inputs.len();
        let n = inputs.iter().map(Vec::len).max().unwrap_or(1);
        let (mut ids, mut mask) = (Vec::with_capacity(b * n), Vec::with_capacity(b * n));
        for v in &inputs {
            ids.extend(v.iter().copied().chain(std::iter::repeat_n(PAD, n - v.len())));
            mask.extend(std::iter::repeat_n(1i64, v.len()).chain(std::iter::repeat_n(0, n - v.len())));
        }
        let mask = Tensor::from_array(([b, n], mask)).map_err(e)?.into_dyn();
        let hidden = {
            let ids = Tensor::from_array(([b, n], ids)).map_err(e)?.into_dyn();
            let outputs = self.encoder.run(ort::inputs!["input_ids" => &ids, "attention_mask" => &mask]).map_err(e)?;
            let (shape, values) = outputs[0].try_extract_tensor::<f32>().map_err(e)?;
            let shape: Vec<usize> = shape.iter().map(|d| *d as usize).collect();
            Tensor::from_array((shape, values.to_vec())).map_err(e)?.into_dyn()
        };
        Ok((mask, hidden, inputs.iter().map(Vec::len).collect()))
    }

    /// [`Builtin::lines`]' decoding.
    fn decode(&mut self, items: &[(&str, &str)], target: &str, done: &mut dyn FnMut(usize, String)) -> anyhow::Result<()> {
        use ort::value::Tensor;
        let e = |e: ort::Error| anyhow::anyhow!("{e}");
        let Some(tgt) = language_token(self.ids.len(), target) else { anyhow::bail!("language not known to the model") }; // i18n: not shown (log detail)
        if items.is_empty() {
            return Ok(());
        }
        let (mask, hidden, lengths) = self.encoded(items, tgt)?;
        let b = items.len();
        let shrink = if crate::ocr::SHRINK.load(std::sync::atomic::Ordering::Relaxed) {
            let mut o = ort::session::RunOptions::new().map_err(e)?;
            o.add_config_entry("memory.enable_memory_arena_shrinkage", "cpu:0").map_err(e)?;
            Some(o)
        } else {
            None
        };
        let mut past: HashMap<String, ort::value::DynValue> = HashMap::new();
        // The first step reads no cache (use_cache_branch false), but its inputs need a shape: ONNX Runtime takes no
        // zero-length tensor from data, so one step of zeros stands in.
        for name in &self.past {
            past.insert(name.clone(), Tensor::<f32>::from_array(([b, self.heads, 1, self.head_size], vec![0f32; b * self.heads * self.head_size])).map_err(e)?.into_dyn());
        }
        // A sign's translation is at most about three times its tokens: past that the model repeats itself, and every step
        // costs all the lines of the pass.
        let limit: Vec<usize> = lengths.iter().map(|n| (3 * n + 8).min(MOST_TOKENS)).collect();
        let mut out: Vec<Vec<i64>> = vec![Vec::new(); b];
        let mut finished = vec![false; b];
        let mut feed: Vec<i64> = (0..b).flat_map(|_| [EOS, tgt]).collect();
        let mut width = 2;
        // (one that never came to its end, however short its line, went on for its own sake: [`sensible`])
        let text_of = |r: usize, out: &[i64], ended: bool, words: &HashMap<i64, String>| {
            let text = out.iter().filter_map(|i| words.get(i)).cloned().collect::<String>().replace('▁', " ").trim().to_string();
            if (ended || limit[r] == MOST_TOKENS) && sensible(items[r].0, &text) { text } else { items[r].0.to_string() }
        };
        for step in 0..MOST_TOKENS {
            if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Relaxed)) {
                anyhow::bail!("stopped: translation turned off"); // i18n: not shown (log detail)
            }
            let mut inputs: Vec<(String, ort::session::SessionInputValue)> = vec![
                ("input_ids".into(), Tensor::from_array(([b, width], std::mem::take(&mut feed))).map_err(e)?.into()),
                ("encoder_attention_mask".into(), (&mask).into()),
                ("encoder_hidden_states".into(), (&hidden).into()),
                ("use_cache_branch".into(), Tensor::from_array(([1usize], vec![step > 0])).map_err(e)?.into()),
            ];
            // Borrowed: the encoder's part of the cache stays for every later step.
            for name in &self.past {
                inputs.push((name.clone(), (&past[name]).into()));
            }
            let mut outputs = match &shrink {
                Some(o) => self.decoder.run_with_options(inputs, o),
                None => self.decoder.run(inputs),
            }
            .map_err(e)?;
            self.steps = step + 1;
            let next: Vec<i64> = {
                let (shape, logits) = outputs[0].try_extract_tensor::<f32>().map_err(e)?;
                let vocab = shape[shape.len() - 1] as usize;
                (0..b)
                    .map(|r| {
                        if finished[r] {
                            return PAD;
                        }
                        let at = (r * width + width - 1) * vocab;
                        logits[at..at + vocab].iter().enumerate().fold((0usize, f32::MIN), |m, (i, &v)| if v > m.1 { (i, v) } else { m }).0 as i64
                    })
                    .collect()
            };
            for name in &self.past {
                let present = name.replace("past_key_values", "present");
                // The encoder's part of the cache is made once, on the first step; the decoder's grows each step.
                if step == 0 || name.contains(".decoder.") {
                    past.insert(name.clone(), outputs.remove(&present).ok_or_else(|| anyhow::anyhow!("no {present}"))?); // i18n: not shown (log detail)
                }
            }
            drop(outputs);
            for r in 0..b {
                if finished[r] {
                    feed.push(next[r]);
                } else if next[r] == EOS || out[r].len() >= limit[r] {
                    finished[r] = true;
                    done(r, text_of(r, &out[r], next[r] == EOS, &self.words));
                    feed.push(PAD);
                } else {
                    out[r].push(next[r]);
                    feed.push(next[r]);
                }
            }
            if finished.iter().all(|f| *f) {
                return Ok(());
            }
            width = 1;
        }
        for r in (0..b).filter(|r| !finished[*r]) {
            done(r, text_of(r, &out[r], false, &self.words));
        }
        Ok(())
    }
}

/// Whether `answer` can be shown for `text`: not once the model wrote a token it has no letters for, went round in circles, or wrote far
/// more than it was given (a small model does, on a line cut short or read wrong). The line keeps its own words then.
pub(crate) fn sensible(text: &str, answer: &str) -> bool {
    !["<unk>", "<pad>", "<s>", "</s>", "\u{2047}"].iter().any(|t| answer.contains(t))
        && answer.chars().count() <= 20 + text.chars().map(|c| if crate::phrases::is_wide(c.encode_utf8(&mut [0; 4])) { 8 } else { 3 }).sum::<usize>()
        && (!goes_round(answer, false) || goes_round(text, true))
}

/// Whether `text` says the same again and again: a word four times running, two or three words three times, four or more twice; letters where a language writes no spaces.
/// `at_all`: it repeats something at all over a good part of it, as a line does that means to ("Stop! Stop! Stop!").
fn goes_round(text: &str, at_all: bool) -> bool {
    let words: Vec<String> = text.split_whitespace().map(|w| w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()).filter(|w: &String| !w.is_empty()).collect();
    let letters: Vec<String> = text.chars().filter(|c| c.is_alphanumeric()).map(|c| c.to_string()).collect();
    let round = |of: &[String], times: &dyn Fn(usize) -> usize| {
        (1..=of.len() / 2).any(|long| {
            let mut run = 0;
            (long..of.len()).any(|i| {
                run = if of[i] == of[i - long] { run + 1 } else { 0 };
                let times_over = if at_all { 2 } else { times(long) };
                run + long >= times_over * long && (!at_all || 2 * (run + long) >= of.len())
            })
        })
    };
    let wide = crate::phrases::is_wide(text);
    round(&words, &|long| match long { 1 => 4, 2 | 3 => 3, _ => 2 }) || (wide || at_all) && round(&letters, &|long| match long { 1 => 5, 2 | 3 => 4, _ => 3 })
}

impl Translator for Builtin {
    fn warm_up(&mut self) {
        let _ = self.line("OK", "en", "fr");
    }

    fn stop_when(&mut self, stop: Arc<AtomicBool>) {
        self.stop = Some(stop);
    }

    fn rest(&mut self) {
        Builtin::rest(self);
    }

    fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
        let mut out = vec![String::new(); batch.lines.len()];
        self.translate_each(batch, &mut |i, t| out[i] = t)?;
        Ok(out)
    }

    fn translate_each(&mut self, batch: &Batch, each: &mut dyn FnMut(usize, String)) -> Result<(), Failure> {
        let sources: Vec<String> = batch.lines.iter().map(|l| l.source.clone().or_else(|| crate::language::guess(&l.text).map(str::to_string)).unwrap_or_else(|| "en".into())).collect();
        let items: Vec<(&str, &str)> = batch.lines.iter().zip(&sources).map(|(l, s)| (l.text.as_str(), s.as_str())).collect();
        self.lines(&items, &batch.target, each).map_err(|e| Failure::BadAnswer(e.to_string()))
    }

    fn weighs(&self) -> bool {
        true
    }

    fn weigh(&mut self, written: &[(crate::provider::Item, String)], target: &str) -> Option<Result<Vec<f32>, Failure>> {
        let rows: Vec<(&str, &str, &str)> = written.iter().map(|(l, w)| (l.text.as_str(), l.source.as_deref().unwrap_or("en"), w.as_str())).collect();
        Some(Builtin::weigh(self, &rows, target).map_err(|e| Failure::BadAnswer(e.to_string())))
    }
}

/// Where the built-in translator's model is, for the page that shows it (batch 1203, Enzo: "show the memory usage when the
/// local translation model is running [...] see it go to 0 MB when he turns the translation off").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Held {
    /// Not asked for yet.
    #[default]
    None,
    /// Being read into memory (2-4 s for its 632 MB of files, about 960 MB once in memory).
    Loading,
    InMemory,
    /// Let go: translation turned off or another translator chosen.
    Released,
    /// It could not be loaded: why (a technical detail).
    Failed(String),
}

/// [`Held`] shared between the translator's thread, which loads the model and lets it go, and whoever shows it.
#[derive(Clone, Debug, Default)]
pub struct ModelWatch(Arc<Mutex<Held>>);

impl ModelWatch {
    pub fn now(&self) -> Held {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// As [`Self::now`], but `None` rather than a wait while another thread has it: for a loop that must never wait on the
    /// translator's threads (the overlay's turn, batch 1205: a wait there with a trigger taken from VRChat ends the overlay).
    pub fn try_now(&self) -> Option<Held> {
        match self.0.try_lock() {
            Ok(held) => Some(held.clone()),
            Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner().clone()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }

    fn set(&self, held: Held) {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = held;
    }

    /// Test helper: simulate the model being mid-load without opening ONNX files.
    #[doc(hidden)]
    pub fn mark_loading_for_test(&self) {
        self.set(Held::Loading);
    }
}

/// Ask the Windows process heap to coalesce and return free committed pages to the OS after
/// unloading large ONNX sessions. No-op on non-Windows platforms.
pub fn trim_process_heap() {
    #[cfg(windows)]
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetProcessHeap() -> *mut std::ffi::c_void;
            fn HeapCompact(heap: *mut std::ffi::c_void, flags: u32) -> usize;
        }
        let heap = GetProcessHeap();
        if !heap.is_null() {
            let _ = HeapCompact(heap, 0);
        }
    }
}

/// The built-in translator, loaded lazily on the translator's thread only when the first uncached line needs
/// translating (0 MB of ONNX RAM while all visible text is cached or in a language the user already reads),
/// and unloaded after an idle period ([`Translator::unload_idle`]) with process-heap compaction so resting RAM
/// drops back to baseline. Reloads cleanly on the next uncached batch. Dropped (translation off), the model goes with it.
pub struct Lazy {
    threads: usize,
    model: Option<Builtin>,
    watch: ModelWatch,
    stop: Option<Arc<AtomicBool>>,
    /// Stands in for [`Builtin::load`] in tests.
    load: fn(usize) -> anyhow::Result<Builtin>,
}

impl Lazy {
    pub fn new(threads: usize, watch: ModelWatch) -> Self {
        Self { threads, model: None, watch, stop: None, load: Builtin::load }
    }

    pub fn is_loaded(&self) -> bool {
        self.model.is_some()
    }

    fn failure(&self) -> Failure {
        match self.watch.now() {
            Held::Failed(why) => Failure::BadAnswer(why),
            _ => Failure::NotInstalled,
        }
    }

    fn ensure_loaded(&mut self) -> Result<&mut Builtin, Failure> {
        if self.model.is_some() {
            return Ok(self.model.as_mut().unwrap());
        }
        if self.stop.as_ref().is_some_and(|s| s.load(Ordering::Relaxed)) {
            return Err(Failure::BadAnswer("stopped: translation turned off".into())); // i18n: not shown (log detail)
        }
        if matches!(self.watch.now(), Held::Failed(_)) {
            return Err(self.failure());
        }
        self.watch.set(Held::Loading);
        match (self.load)(self.threads) {
            Ok(mut model) => {
                if let Some(stop) = &self.stop {
                    model.stop_when(stop.clone());
                }
                self.model = Some(model);
                self.watch.set(Held::InMemory);
                Ok(self.model.as_mut().unwrap())
            }
            Err(e) => {
                let msg = format!("{e:#}");
                self.watch.set(Held::Failed(msg.clone()));
                Err(Failure::BadAnswer(msg))
            }
        }
    }
}

impl Translator for Lazy {
    fn warm_up(&mut self) {
        // Truly lazy: keep 0 MB of ONNX RAM allocated until an actual uncached line needs translating.
        // If everything seen is already in `Cache` or in the user's known `reads` languages, the 632 MB
        // model never loads at all.
    }

    fn stop_when(&mut self, stop: Arc<AtomicBool>) {
        if let Some(model) = &mut self.model {
            model.stop_when(stop.clone());
        }
        self.stop = Some(stop);
    }

    fn rest(&mut self) {
        if let Some(model) = &mut self.model {
            model.rest();
        }
    }

    fn unload_idle(&mut self) {
        if self.model.take().is_some() {
            trim_process_heap();
            self.watch.set(Held::Released);
        }
    }

    fn translate(&mut self, batch: &Batch) -> Result<Vec<String>, Failure> {
        if batch.lines.is_empty() {
            return Ok(Vec::new());
        }
        self.ensure_loaded()?.translate(batch)
    }

    fn translate_each(&mut self, batch: &Batch, each: &mut dyn FnMut(usize, String)) -> Result<(), Failure> {
        if batch.lines.is_empty() {
            return Ok(());
        }
        self.ensure_loaded()?.translate_each(batch, each)
    }

    fn weighs(&self) -> bool {
        true
    }

    fn weigh(&mut self, written: &[(crate::provider::Item, String)], target: &str) -> Option<Result<Vec<f32>, Failure>> {
        if written.is_empty() {
            return Some(Ok(Vec::new()));
        }
        match self.ensure_loaded() {
            Ok(model) => Translator::weigh(model, written, target),
            Err(e) => Some(Err(e)),
        }
    }
}

impl Drop for Lazy {
    fn drop(&mut self) {
        // Never loaded (turned off before its first line, or while loading): said let go too, so a watch never stays at
        // "loading" for a translator that is gone (batch 1208: the footprint's switch said "stopping" for good).
        let dropped_model = self.model.take().is_some();
        if dropped_model {
            trim_process_heap();
        }
        let had = dropped_model || matches!(self.watch.now(), Held::None | Held::Loading);
        if had {
            self.watch.set(Held::Released);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_uses_the_id_in_the_models_tokenizer() {
        // Extracted from tokenizer.json added_tokens at the same Xenova revision
        // as FILES (SHA-256 03d9e111731c2d71f39a2c2a88499743e4c251385d07f0384b4349a23ba54363).
        let rows = include_str!("../testdata/m2m100-language-tokens.tsv");
        assert_eq!(LANGUAGES.len(), rows.lines().count());
        for row in rows.lines() {
            let (id, tag) = row.split_once('\t').unwrap();
            assert_eq!(language_token(128004,tag),Some(id.parse().unwrap()),"{tag}");
        }
    }

    /// The first session in the real VRChat with this translator (2026-12-23): four lines of one sentence going round, and a token's own name.
    #[test]
    fn an_answer_that_goes_round_or_names_a_token_is_not_shown() {
        // i18n: not shown (what the translator wrote)
        let round = "This is the first and last thing that has been made to be the first and last thing that has been made to be the first and last thing that has";
        for (text, answer) in [
            ("これが最初で最後の作品", round),
            ("連絡はDiscord（tamsco274）に", "Contact us with Discord<unk>tamsco274<unk>"),
            ("お願いします", "Please, please, please, please, please"),
            ("Bienvenue", "ようこそようこそようこそようこそ"),
            ("飲み物", "drinks and drinks and drinks and drinks"),
            ("出口", "The exit of the building is on the left side of the main hall, after the stairs"),
            ("Sortie", "Exit from the building by the door that is at the end of the long corridor"),
        ] {
            assert!(!sensible(text, answer), "{text}: {answer}");
        }
        for (text, answer) in [
            ("運営", "Management"),
            ("出口はこちらです", "The exit is here"),
            ("飲み物はカウンターで注文してください", "Please order your drinks at the counter"),
            ("Merci de ne pas toucher aux tableaux", "Bitte berühren Sie die Bilder nicht"),
            ("very very good", "très très bien"),
            ("はははははは", "Ha ha ha ha ha ha"),
            ("止まれ！止まれ！止まれ！", "Stop! Stop! Stop!"),
            ("more and more", "どんどん"),
            ("The more you give, the more you get", "Plus vous donnez, plus vous recevez"),
            ("1 1 1 1 1", "1 1 1 1 1"),
            ("ゆっくり、少しずつ", "Slowly, little by little"),
            ("The door on the left and the door on the right", "La porte à gauche et la porte à droite"),
        ] {
            assert!(sensible(text, answer), "{text}: {answer}");
        }
    }

    #[test]
    fn pieces_merge_best_first() {
        let mut score = HashMap::new();
        for (p, s) in [("▁h", -1.0), ("el", -2.0), ("▁hel", -0.5), ("lo", -3.0), ("▁hello", -0.1), ("▁hell", -0.3)] {
            score.insert(p.to_string(), s);
        }
        let pieces = Pieces { score };
        assert_eq!(pieces.encode("hello"), vec!["▁hello"]);
        // As when every pair is looked up at every merge, ties and all.
        let whole = |pieces: &Pieces, text: &str| {
            let mut parts: Vec<String> = format!("▁{}", text.split_whitespace().collect::<Vec<_>>().join("▁")).chars().map(|c| c.to_string()).collect();
            loop {
                let mut best: Option<(usize, f32)> = None;
                for i in 0..parts.len().saturating_sub(1) {
                    if let Some(&s) = pieces.score.get(&format!("{}{}", parts[i], parts[i + 1])) {
                        if best.is_none_or(|(_, b)| s > b) {
                            best = Some((i, s));
                        }
                    }
                }
                let Some((i, _)) = best else { return parts };
                let next = parts.remove(i + 1);
                parts[i].push_str(&next);
            }
        };
        let mut many = Pieces { score: HashMap::new() };
        let letters = ["a", "b", "é", "出", "▁"];
        let mut seed = 7u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as usize % n
        };
        for _ in 0..120 {
            let piece: String = (0..2 + next(4)).map(|_| letters[next(5)]).collect();
            many.score.insert(piece, -(next(6) as f32));
        }
        for _ in 0..300 {
            let text: String = (0..next(40)).map(|_| [letters[next(4)], " "][(next(6) == 0) as usize]).collect();
            assert_eq!(many.encode(&text), whole(&many, &text), "{text}");
        }
        // "▁h" (-1) before "lo" (-3); "▁he" and "e▁" are no pieces.
        assert_eq!(pieces.encode("he  lo"), vec!["▁h", "e", "▁", "lo"]);
    }

    /// The built-in model loads lazily on the translator's thread only when the first uncached batch arrives
    /// (warm_up allocates 0 MB of ONNX RAM); a load that fails says why on the watch and subsequent batches fail
    /// with it, and a translator stopped before its first batch loads nothing.
    #[test]
    fn the_model_loads_on_the_translator_s_thread_and_says_where_it_is() {
        let watch = ModelWatch::default();
        let mut lazy = Lazy::new(2, watch.clone());
        lazy.load = |_| anyhow::bail!("not enough memory");
        assert_eq!(watch.now(), Held::None, "nothing loaded before a real batch");
        lazy.warm_up();
        assert_eq!(watch.now(), Held::None, "warm_up does not eagerly load the 632 MB model");
        assert!(!lazy.is_loaded());
        let empty = Batch { target: "en".into(), lines: vec![] };
        assert_eq!(lazy.translate(&empty), Ok(vec![]), "empty batch does not trigger load");
        assert_eq!(watch.now(), Held::None);
        let batch = Batch { target: "en".into(), lines: vec![crate::provider::Item { text: "Bonjour".into(), source: Some("fr".into()) }] };
        assert_eq!(lazy.translate(&batch), Err(Failure::BadAnswer("not enough memory".into())));
        assert_eq!(watch.now(), Held::Failed("not enough memory".into()));
        // A second batch sees the cached failure without retrying the loader.
        lazy.load = |_| panic!("retried after failure");
        assert_eq!(lazy.translate(&batch), Err(Failure::BadAnswer("not enough memory".into())));
        drop(lazy);
        assert_eq!(watch.now(), Held::Failed("not enough memory".into()), "a failure stays said after Off");

        let watch = ModelWatch::default();
        let mut lazy = Lazy::new(2, watch.clone());
        lazy.load = |_| panic!("loaded after Off");
        let stop = Arc::new(AtomicBool::new(true));
        lazy.stop_when(stop);
        lazy.warm_up();
        assert!(lazy.translate(&batch).is_err());
        assert_eq!(watch.now(), Held::None, "turned off before the model was asked for: never loaded");
        // Gone, it says so (batch 1208): a watch left at "not asked for" read as still loading after Off, for good.
        drop(lazy);
        assert_eq!(watch.now(), Held::Released);
    }

    /// With the model on this computer (`ORBITERS_TRANSLATE_MODELS`): lazy until first batch, released on idle, reloads cleanly, released on drop.
    #[test]
    #[ignore]
    fn the_model_is_released_when_the_translator_goes() {
        let watch = ModelWatch::default();
        let mut lazy = Lazy::new(2, watch.clone());
        lazy.warm_up();
        assert_eq!(watch.now(), Held::None);
        let batch = Batch { target: "en".into(), lines: vec![crate::provider::Item { text: "Bonjour".into(), source: Some("fr".into()) }] };
        assert!(lazy.translate(&batch).is_ok());
        assert_eq!(watch.now(), Held::InMemory);
        lazy.unload_idle();
        assert_eq!(watch.now(), Held::Released);
        assert!(!lazy.is_loaded());
        assert!(lazy.translate(&batch).is_ok());
        assert_eq!(watch.now(), Held::InMemory);
        drop(lazy);
        assert_eq!(watch.now(), Held::Released);
    }
}
