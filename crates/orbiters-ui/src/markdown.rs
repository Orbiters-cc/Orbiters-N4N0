//! Markdown as the interface draws it (batch 1216 [7]): release notes are written in Markdown and were shown raw (`**`,
//! `- `) in Settings > About. One reader for every place that shows notes: headings, bold, italic, struck text, bullet
//! and numbered lists (nested), links (web addresses only, opened by the caller), inline code, code blocks, rules and
//! paragraphs. Raw HTML and images are never rendered: they show as the text they were written as.
//!
//! [`parse`] turns the text into [`Block`]s (pulldown-cmark reads the Markdown); [`show`] lays them out in a `Ui`, one
//! galley a block, and answers the link pressed. The parse is kept in the context by the text's hash, so a page drawn
//! every frame reads its notes once.

use crate::theme::{self, weight, Txt};
use egui::text::{LayoutJob, TextFormat};
use egui::{pos2, vec2, Color32, CursorIcon, Id, Pos2, Rect, Sense, Stroke, Ui};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;
use std::sync::Arc;

/// A run of text of one style.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// The address of a web link (`http://` or `https://`); a link to anything else is its text alone.
    pub link: Option<String>,
}

impl Span {
    fn same_style(&self, other: &Span) -> bool {
        self.bold == other.bold && self.italic == other.italic && self.strike == other.strike && self.code == other.code && self.link == other.link
    }
}

/// What starts a list item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Marker {
    Bullet,
    Number(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// `level` 1 to 6.
    Heading { level: u8, spans: Vec<Span> },
    /// A paragraph; `indent` is the depth of the lists it sits in (a list item's second paragraph).
    Paragraph { indent: u8, spans: Vec<Span> },
    /// A list item's first lines, `depth` 1 for a top-level list.
    Item { depth: u8, marker: Marker, spans: Vec<Span> },
    Code { indent: u8, text: String },
    Rule,
}

/// A parsed text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doc {
    pub blocks: Vec<Block>,
}

/// Whether `url` may be opened in the browser: web addresses only.
pub fn is_web(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

/// Reads `text` as Markdown.
pub fn parse(text: &str) -> Doc {
    let mut b = Builder::default();
    let mut image_depth = 0usize;
    for (event, range) in Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH).into_offset_iter() {
        // An image is its source text, whatever is inside it.
        if image_depth > 0 {
            match event {
                Event::Start(Tag::Image { .. }) => image_depth += 1,
                Event::End(TagEnd::Image) => image_depth -= 1,
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => b.open_inline(),
                Tag::Heading { level, .. } => {
                    b.flush();
                    b.current = Some(Open::Heading(level as u8));
                }
                Tag::BlockQuote(_) => {
                    b.flush();
                    b.quote += 1;
                }
                Tag::CodeBlock(_) => {
                    b.flush();
                    b.code = Some(String::new());
                }
                Tag::List(start) => {
                    b.flush();
                    b.lists.push(start);
                }
                Tag::Item => {
                    b.flush();
                    let depth = b.lists.len().max(1);
                    let marker = match b.lists.last_mut() {
                        Some(Some(n)) => {
                            let m = Marker::Number(*n);
                            *n += 1;
                            m
                        }
                        _ => Marker::Bullet,
                    };
                    b.item = Some((depth as u8, marker));
                }
                Tag::Emphasis => b.italic += 1,
                Tag::Strong => b.bold += 1,
                Tag::Strikethrough => b.strike += 1,
                Tag::Link { dest_url, .. } => b.links.push(is_web(&dest_url).then(|| dest_url.trim().to_string())),
                Tag::Image { .. } => {
                    image_depth = 1;
                    b.text(&text[range]);
                }
                Tag::HtmlBlock => b.open_inline(),
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::HtmlBlock => b.flush(),
                TagEnd::BlockQuote(_) => {
                    b.flush();
                    b.quote = b.quote.saturating_sub(1);
                }
                TagEnd::CodeBlock => {
                    if let Some(code) = b.code.take() {
                        let indent = b.indent();
                        b.doc.blocks.push(Block::Code { indent, text: code.trim_end_matches('\n').to_string() });
                    }
                }
                TagEnd::List(_) => {
                    b.flush();
                    b.lists.pop();
                }
                TagEnd::Item => {
                    b.flush();
                    // An empty item still shows its marker.
                    if let Some((depth, marker)) = b.item.take() {
                        b.doc.blocks.push(Block::Item { depth, marker, spans: Vec::new() });
                    }
                }
                TagEnd::Emphasis => b.italic = b.italic.saturating_sub(1),
                TagEnd::Strong => b.bold = b.bold.saturating_sub(1),
                TagEnd::Strikethrough => b.strike = b.strike.saturating_sub(1),
                TagEnd::Link => {
                    b.links.pop();
                }
                _ => {}
            },
            Event::Text(t) => {
                if let Some(code) = b.code.as_mut() {
                    code.push_str(&t);
                } else {
                    b.text(&t);
                }
            }
            Event::Code(t) => b.push(&t, true),
            // Written HTML is shown as it was written, never rendered.
            Event::Html(t) | Event::InlineHtml(t) => b.text(t.trim_end_matches('\n')),
            Event::SoftBreak => b.text(" "),
            Event::HardBreak => b.text("\n"),
            Event::Rule => {
                b.flush();
                b.doc.blocks.push(Block::Rule);
            }
            _ => {}
        }
    }
    b.flush();
    b.doc
}

#[derive(Default)]
struct Builder {
    doc: Doc,
    current: Option<Open>,
    spans: Vec<Span>,
    /// Each open list: its next number, or none for bullets.
    lists: Vec<Option<u64>>,
    /// An item opened whose first text has not come yet.
    item: Option<(u8, Marker)>,
    code: Option<String>,
    quote: u8,
    bold: u32,
    italic: u32,
    strike: u32,
    links: Vec<Option<String>>,
}

enum Open {
    Heading(u8),
    Paragraph(u8),
    Item(u8, Marker),
}

impl Builder {
    fn indent(&self) -> u8 {
        (self.lists.len() as u8).saturating_add(self.quote)
    }

    /// A paragraph opens: a list item's first one is the item.
    fn open_inline(&mut self) {
        if self.current.is_some() {
            return;
        }
        self.current = Some(match self.item.take() {
            Some((depth, marker)) => Open::Item(depth, marker),
            None => Open::Paragraph(self.indent()),
        });
    }

    fn text(&mut self, t: &str) {
        self.push(t, false);
    }

    fn push(&mut self, t: &str, code: bool) {
        if t.is_empty() {
            return;
        }
        self.open_inline();
        let span = Span { text: t.to_string(), bold: self.bold > 0, italic: self.italic > 0, strike: self.strike > 0, code, link: self.links.last().cloned().flatten() };
        match self.spans.last_mut() {
            Some(last) if last.same_style(&span) => last.text.push_str(&span.text),
            _ => self.spans.push(span),
        }
    }

    fn flush(&mut self) {
        let Some(open) = self.current.take() else { return };
        let mut spans = std::mem::take(&mut self.spans);
        // A paragraph's own line ends are not drawn.
        if let Some(last) = spans.last_mut() {
            let trimmed = last.text.trim_end().len();
            last.text.truncate(trimmed);
        }
        spans.retain(|s| !s.text.is_empty());
        let block = match open {
            Open::Heading(level) => Block::Heading { level, spans },
            Open::Paragraph(indent) => {
                if spans.is_empty() {
                    return;
                }
                Block::Paragraph { indent, spans }
            }
            Open::Item(depth, marker) => Block::Item { depth, marker, spans },
        };
        self.doc.blocks.push(block);
    }
}

/// How the text is drawn.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// The body's size; headings are larger.
    pub size: f32,
    pub line_height: f32,
    pub color: Color32,
    /// Bold text and headings.
    pub strong: Color32,
}

impl Look {
    /// Notes in a dialog or a card: 13.5 points, the body's colour.
    pub fn body() -> Self {
        Self { size: 13.5, line_height: 20.0, color: theme::fg_2(), strong: theme::fg() }
    }

    /// Smaller and quieter: a preview under a setting.
    pub fn quiet() -> Self {
        Self { size: 12.0, line_height: 18.0, color: theme::fg_3(), strong: theme::fg_2() }
    }
}

/// What [`show`] drew.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    /// A link pressed: its web address.
    pub clicked: Option<String>,
    /// Blocks were left out (`max_blocks`).
    pub cut: bool,
}

/// The parse of `text`, kept in the context.
pub fn cached(ctx: &egui::Context, text: &str) -> Arc<Doc> {
    // By the text's hash: an id keeps what it was made of in a debug build, and notes are long.
    let hash = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut h);
        h.finish()
    };
    let id = Id::unique(("orbiters-markdown", hash));
    if let Some(doc) = ctx.data(|d| d.get_temp::<Arc<Doc>>(id)) {
        return doc;
    }
    let doc = Arc::new(parse(text));
    ctx.data_mut(|d| d.insert_temp(id, doc.clone()));
    doc
}

/// Lays `text` out in `ui`, as wide as it is, top to bottom; at most `max_blocks` blocks when given.
pub fn show(ui: &mut Ui, text: &str, look: &Look, max_blocks: Option<usize>) -> Shown {
    let doc = cached(ui.ctx(), text);
    show_doc(ui, &doc, look, max_blocks)
}

/// Room for a list's marker.
const MARKER_W: f32 = 18.0;

pub fn show_doc(ui: &mut Ui, doc: &Doc, look: &Look, max_blocks: Option<usize>) -> Shown {
    let mut shown = Shown::default();
    let width = ui.available_width();
    let blocks = match max_blocks {
        Some(n) if n < doc.blocks.len() => {
            shown.cut = true;
            &doc.blocks[..n]
        }
        _ => &doc.blocks[..],
    };
    let saved = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let mut before: Option<&Block> = None;
    for block in blocks {
        let gap = before.map_or(0.0, |b| gap_between(b, block, look));
        if gap > 0.0 {
            ui.add_space(gap);
        }
        match block {
            Block::Heading { level, spans } => {
                let size = match level {
                    1 => look.size * 1.45,
                    2 => look.size * 1.25,
                    _ => look.size * 1.08,
                };
                let job = job(spans, size, (size * 1.35).round(), look.strong, look.strong, weight::SEMIBOLD, width);
                paragraph(ui, job, spans, 0.0, &mut shown);
            }
            Block::Paragraph { indent, spans } => {
                let x = *indent as f32 * MARKER_W;
                let job = job(spans, look.size, look.line_height, look.color, look.strong, weight::REGULAR, width - x);
                paragraph(ui, job, spans, x, &mut shown);
            }
            Block::Item { depth, marker, spans } => {
                let x = (*depth as f32 - 1.0) * MARKER_W;
                let marker_w = match marker {
                    Marker::Number(k) if *k >= 10 => MARKER_W + 6.0,
                    _ => MARKER_W,
                };
                let job = job(spans, look.size, look.line_height, look.color, look.strong, weight::REGULAR, width - x - marker_w);
                let top = ui.cursor().top();
                paragraph(ui, job, spans, x + marker_w, &mut shown);
                let left = ui.max_rect().left() + x;
                let mid = top + look.line_height * 0.5;
                let p = ui.painter();
                match marker {
                    Marker::Bullet => match depth {
                        1 => {
                            p.circle_filled(pos2(left + 6.0, mid), 2.6, look.color);
                        }
                        2 => {
                            p.circle_stroke(pos2(left + 6.0, mid), 2.4, Stroke::new(1.2, look.color));
                        }
                        _ => {
                            p.rect_filled(Rect::from_center_size(pos2(left + 6.0, mid), vec2(4.0, 4.0)), 1.0, look.color);
                        }
                    },
                    Marker::Number(k) => {
                        let t = Txt::new(format!("{k}."), look.size).color(look.color).weight(weight::MEDIUM);
                        let g = p.layout_job(t.job(f32::INFINITY));
                        p.galley(pos2(left + marker_w - 6.0 - g.size().x, mid - g.size().y * 0.5), g, look.color);
                    }
                }
            }
            Block::Code { indent, text } => {
                let x = *indent as f32 * MARKER_W;
                let pad = 10.0;
                let t = Txt::new(text.as_str(), look.size * 0.95).mono().color(look.color).line_height(look.line_height);
                let g = ui.painter().layout_job(t.job(width - x - 2.0 * pad));
                let (r, _) = ui.allocate_exact_size(vec2(width, g.size().y + 2.0 * pad), Sense::hover());
                let card = Rect::from_min_max(pos2(r.left() + x, r.top()), r.max);
                ui.painter().rect_filled(card, theme::radius(10.0), theme::black(0.28));
                ui.painter().galley(card.min + vec2(pad, pad), g, look.color);
            }
            Block::Rule => {
                let (r, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
                ui.painter().hline(r.x_range(), r.center().y, theme::hairline());
            }
        }
        before = Some(block);
    }
    ui.spacing_mut().item_spacing = saved;
    shown
}

/// Space between two blocks.
fn gap_between(before: &Block, block: &Block, look: &Look) -> f32 {
    match (before, block) {
        (_, Block::Heading { level, .. }) => look.size * if *level <= 2 { 1.4 } else { 1.0 },
        (Block::Heading { .. }, _) => look.size * 0.5,
        (Block::Item { .. }, Block::Item { .. }) => look.size * 0.35,
        (Block::Rule, _) | (_, Block::Rule) => look.size * 0.9,
        _ => look.size * 0.75,
    }
}

/// The layout of `spans`, and the character ranges of their links.
fn job(spans: &[Span], size: f32, line_height: f32, color: Color32, strong: Color32, base_weight: f32, width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for s in spans {
        let colour = if s.link.is_some() {
            theme::caret()
        } else if s.bold {
            strong
        } else {
            color
        };
        let w = if s.bold { weight::BOLD.max(base_weight) } else { base_weight };
        let mut t = Txt::new("", size).weight(w).color(colour).line_height(line_height);
        if s.code {
            t = t.mono();
        }
        let mut format: TextFormat = t.format();
        format.italics = s.italic;
        if s.strike {
            format.strikethrough = Stroke::new(1.0, colour);
        }
        if s.code {
            format.background = theme::white(0.08);
            format.expand_bg = 2.0;
        }
        job.append(&s.text, 0.0, format);
    }
    job.wrap.max_width = width.max(20.0);
    job
}

/// The character ranges of `spans`' links, in the order the layout holds them.
fn link_ranges(spans: &[Span]) -> Vec<(Range<usize>, &str)> {
    let mut at = 0;
    let mut out = Vec::new();
    for s in spans {
        let n = s.text.chars().count();
        if let Some(url) = &s.link {
            out.push((at..at + n, url.as_str()));
        }
        at += n;
    }
    out
}

/// Draws one block's text at `x` from the left, its links pressable.
fn paragraph(ui: &mut Ui, job: LayoutJob, spans: &[Span], x: f32, shown: &mut Shown) {
    let g = ui.painter().layout_job(job);
    let width = ui.available_width();
    let links = link_ranges(spans);
    let sense = if links.is_empty() { Sense::hover() } else { Sense::click() };
    let (r, response) = ui.allocate_exact_size(vec2(width, g.size().y), sense);
    let origin = pos2(r.left() + x, r.top());
    if !links.is_empty() {
        let pointer = response.hover_pos();
        for (range, url) in &links {
            let rects = glyph_rects(&g, range.clone(), origin);
            let over = pointer.is_some_and(|p| rects.iter().any(|r| r.contains(p)));
            if over {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                for r in &rects {
                    ui.painter().hline(r.x_range(), r.bottom() - 1.0, Stroke::new(1.0, theme::caret()));
                }
                if response.clicked() {
                    shown.clicked = Some((*url).to_string());
                }
                response.clone().on_hover_text_at_pointer(*url);
            }
        }
    }
    ui.painter().galley(origin, g, theme::fg());
}

/// The rectangles, one a row, that the characters `range` take in `g` laid out at `origin`.
fn glyph_rects(g: &egui::Galley, range: Range<usize>, origin: Pos2) -> Vec<Rect> {
    let mut out = Vec::new();
    let mut at = 0usize;
    for row in &g.rows {
        let mut rect = Rect::NOTHING;
        for glyph in &row.glyphs {
            if range.contains(&at) {
                rect = rect.union(glyph.logical_rect().translate(row.pos.to_vec2() + origin.to_vec2()));
            }
            at += 1;
        }
        if row.ends_with_newline {
            at += 1;
        }
        if rect.is_positive() {
            out.push(rect);
        }
    }
    out
}

/// Markdown as plain words, for a line too small for its blocks (a tooltip, a log).
pub fn plain(text: &str) -> String {
    let doc = parse(text);
    let mut out = String::new();
    for block in &doc.blocks {
        let spans = match block {
            Block::Heading { spans, .. } | Block::Paragraph { spans, .. } | Block::Item { spans, .. } => spans,
            Block::Code { text, .. } => {
                out.push_str(text);
                out.push('\n');
                continue;
            }
            Block::Rule => continue,
        };
        for s in spans {
            out.push_str(&s.text);
        }
        out.push('\n');
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn a_release_notes_list_reads_as_items_with_bold_leads() {
        let doc = parse("- **Events: live instances.** While an event is under way,\n  its window lists them.\n- **Home.** Shorter.\n");
        assert_eq!(doc.blocks.len(), 2, "{doc:#?}");
        let Block::Item { depth: 1, marker: Marker::Bullet, spans } = &doc.blocks[0] else { panic!("{doc:#?}") };
        assert!(spans[0].bold && spans[0].text == "Events: live instances.", "{spans:#?}");
        assert!(!spans[1].bold);
        assert_eq!(words(spans), "Events: live instances. While an event is under way, its window lists them.");
        assert!(!words(spans).contains("**"));
    }

    #[test]
    fn headings_paragraphs_and_rules() {
        let doc = parse("# Title\n\nSome *slanted* and ~~struck~~ text.\n\n---\n\n## New\n");
        assert!(matches!(&doc.blocks[0], Block::Heading { level: 1, spans } if words(spans) == "Title"));
        let Block::Paragraph { indent: 0, spans } = &doc.blocks[1] else { panic!("{doc:#?}") };
        assert!(spans.iter().any(|s| s.italic && s.text == "slanted"));
        assert!(spans.iter().any(|s| s.strike && s.text == "struck"));
        assert_eq!(doc.blocks[2], Block::Rule);
        assert!(matches!(&doc.blocks[3], Block::Heading { level: 2, .. }));
    }

    #[test]
    fn nested_and_numbered_lists_keep_their_depth_and_numbers() {
        let doc = parse("1. One\n2. Two\n   - under two\n     - deeper\n3. Three\n");
        let items: Vec<(u8, Marker, String)> = doc
            .blocks
            .iter()
            .map(|b| match b {
                Block::Item { depth, marker, spans } => (*depth, marker.clone(), words(spans)),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            items,
            vec![
                (1, Marker::Number(1), "One".into()),
                (1, Marker::Number(2), "Two".into()),
                (2, Marker::Bullet, "under two".into()),
                (3, Marker::Bullet, "deeper".into()),
                (1, Marker::Number(3), "Three".into()),
            ]
        );
        // A list that starts at 4 counts from 4.
        assert!(matches!(&parse("4. Four\n5. Five\n").blocks[1], Block::Item { marker: Marker::Number(5), .. }));
    }

    #[test]
    fn a_loose_item_s_second_paragraph_is_indented_under_it() {
        let doc = parse("- First line.\n\n  More about it.\n\n- Next.\n");
        assert!(matches!(&doc.blocks[0], Block::Item { depth: 1, spans, .. } if words(spans) == "First line."));
        assert!(matches!(&doc.blocks[1], Block::Paragraph { indent: 1, spans } if words(spans) == "More about it."));
        assert!(matches!(&doc.blocks[2], Block::Item { .. }));
    }

    #[test]
    fn only_web_links_are_links() {
        let doc = parse("See [the site](https://orbiters.cc), [a file](file:///C:/x) and [js](javascript:alert(1)).");
        let Block::Paragraph { spans, .. } = &doc.blocks[0] else { panic!() };
        let links: Vec<&str> = spans.iter().filter_map(|s| s.link.as_deref()).collect();
        assert_eq!(links, vec!["https://orbiters.cc"]);
        assert_eq!(words(spans), "See the site, a file and js.");
        let ranges = link_ranges(spans);
        assert_eq!(ranges.len(), 1);
        assert_eq!(ranges[0].0, 4..12, "\"the site\" after \"See \"");
        assert!(is_web("HTTP://a.b") && !is_web("mailto:a@b") && !is_web("vrchat://launch"));
    }

    #[test]
    fn inline_and_block_code() {
        let doc = parse("Run `cargo xtask`:\n\n```\nline one\n  line two\n```\n");
        let Block::Paragraph { spans, .. } = &doc.blocks[0] else { panic!() };
        assert!(spans.iter().any(|s| s.code && s.text == "cargo xtask"));
        assert_eq!(doc.blocks[1], Block::Code { indent: 0, text: "line one\n  line two".into() });
    }

    #[test]
    fn html_and_images_stay_text_and_are_never_rendered() {
        let doc = parse("A <b>bold</b> word and ![a cat](https://example.com/cat.png) here.\n\n<div>block</div>\n");
        let Block::Paragraph { spans, .. } = &doc.blocks[0] else { panic!("{doc:#?}") };
        assert_eq!(words(spans), "A <b>bold</b> word and ![a cat](https://example.com/cat.png) here.");
        assert!(spans.iter().all(|s| s.link.is_none() && !s.bold), "the image's address is no link: {spans:#?}");
        assert!(matches!(&doc.blocks[1], Block::Paragraph { spans, .. } if words(spans) == "<div>block</div>"), "{doc:#?}");
    }

    #[test]
    fn plain_text_has_no_marks() {
        assert_eq!(plain("## New\n- **Bold** and *it*\n"), "New\nBold and it");
    }

    /// The real notes of 0.3.14 (stable): every block reads, no Markdown mark is left in the words.
    #[test]
    fn the_stable_0_3_14_notes_read_without_marks() {
        let doc = parse(include_str!("../tests/notes-0.3.14.md"));
        assert!(doc.blocks.iter().filter(|b| matches!(b, Block::Heading { level: 2, .. })).count() >= 10, "{:#?}", &doc.blocks[..4]);
        assert!(doc.blocks.iter().filter(|b| matches!(b, Block::Item { .. })).count() > 60);
        for b in &doc.blocks {
            if let Block::Item { spans, .. } | Block::Paragraph { spans, .. } | Block::Heading { spans, .. } = b {
                let w = words(spans);
                assert!(!w.contains("**") && !w.starts_with("- ") && !w.starts_with('#'), "{w}");
            }
        }
    }
}
