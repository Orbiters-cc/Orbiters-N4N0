//! The built-in translator's shared table in parts (batch 1230, stream "memory").
//!
//! M2M100's decoder, as downloaded, ends each step with `MatMul(hidden, DequantizeLinear(Transpose(table)))`: the shared table of
//! 128 112 tokens by 1 024, held in 8-bit integers, made whole in 32-bit floats at every step (524 MB), after a transpose that
//! ONNX Runtime folds into a second 8-bit copy of the table at load, one for each branch of the decoder (250 MB held for as long
//! as the translator is loaded). The step's 524 MB went into ONNX Runtime's arena, once for each branch: 2 GB while translating,
//! for a model of 632 MB.
//!
//! The same numbers come out of the same weights taken [`PARTS`] slices of tokens at a time. The table becomes [`PARTS`] tables
//! of consecutive tokens (its rows as they lie in the file: nothing is copied); at each step each slice is dequantized as before
//! and multiplied as `MatMul(slice, hiddenᵀ)`, which reads the slice's rows as they are stored, and the slices' logits are put
//! together. A token's embedding is read from the slice that holds it (`Where` picks the row of the right slice: a choice, no
//! arithmetic). No weight and no precision changes: each logit is the same dot product of the same values, and the translations
//! are the same word for word (`examples/translate_memory --compare`: 224 translations, none differs).
//!
//! The rewritten decoder is a small file beside the downloaded one ([`decoder`]): its graph, whose weights are not copied but
//! named by their place in the downloaded file (ONNX's external data: location, offset, length). Made once, at the first load
//! after the download; the downloaded file stays as it is (its size and digest are what the download checks).

use std::path::{Path, PathBuf};

/// How many slices of tokens the table is taken in: 16 014 tokens a slice, 64 MB of 32-bit floats at a time.
pub const PARTS: usize = 8;

/// [`PARTS`], or another count for the bench (`examples/translate_memory --parts n`).
pub static PARTS_NOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(PARTS);

fn parts() -> usize {
    PARTS_NOW.load(std::sync::atomic::Ordering::Relaxed).clamp(1, 64)
}

/// The rows of the shared table: the tokens of M2M100's vocabulary.
const TOKENS: u64 = 128_112;
/// A row's width: the model's hidden size.
const WIDTH: u64 = 1024;

/// Whether the decoder is loaded in parts (the default); off, the downloaded decoder as it is (`examples/translate_memory --whole`, to compare).
pub static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// A weight is named by its place in the downloaded file from this size up; smaller ones stay in the graph's file.
const EXTERNAL_FROM: usize = 1024;

/// The decoder to load: the rewritten one beside `original`, made now if it is not there yet, or the error that kept it from being made
/// (another model than the one expected): the caller then loads `original`.
pub fn decoder(original: &Path) -> anyhow::Result<PathBuf> {
    let derived = derived_path(original);
    if !derived.exists() {
        make(original, &derived)?;
    }
    Ok(derived)
}

/// Where the rewritten decoder of `original` lives (the version in its name: another rewrite is another file).
pub fn derived_path(original: &Path) -> PathBuf {
    let stem = original.file_stem().and_then(|s| s.to_str()).unwrap_or("decoder");
    original.with_file_name(format!("{stem}.parts{}-v2.onnx", parts()))
}

/// Writes the rewritten decoder of `original` into `to` (through a file of its own, renamed once whole).
pub fn make(original: &Path, to: &Path) -> anyhow::Result<()> {
    let file = std::fs::File::open(original)?;
    // SAFETY: the downloaded model is only ever replaced by renaming another file onto it, never written in place.
    let map = unsafe { memmap2::Mmap::map(&file)? };
    let location = original.file_name().and_then(|n| n.to_str()).ok_or_else(|| anyhow::anyhow!("a model's name that is not text"))?; // i18n: not shown (log detail)
    let bytes = rewrite(&map, location, parts())?;
    let part = to.with_extension("onnx.part");
    std::fs::write(&part, &bytes)?;
    std::fs::rename(&part, to)?;
    Ok(())
}

/// The encoder to load: beside `original`, the same graph with its weights named by their place in `original` (made now if it is not there
/// yet), or the error that kept it from being made: the caller then loads `original`. ONNX Runtime maps such weights from the file
/// instead of copying them where it can: the embedding table (125 MB, read by `Gather` alone) stays the file's pages, which the
/// system shares and can drop and read again, instead of the process's own memory.
pub fn encoder(original: &Path) -> anyhow::Result<PathBuf> {
    let stem = original.file_stem().and_then(|s| s.to_str()).unwrap_or("encoder");
    let derived = original.with_file_name(format!("{stem}.mapped-v1.onnx"));
    if !derived.exists() {
        let file = std::fs::File::open(original)?;
        // SAFETY: as in [`make`].
        let map = unsafe { memmap2::Mmap::map(&file)? };
        let location = original.file_name().and_then(|n| n.to_str()).ok_or_else(|| anyhow::anyhow!("a model's name that is not text"))?; // i18n: not shown (log detail)
        let bytes = mapped(&map, location)?;
        let part = derived.with_extension("onnx.part");
        std::fs::write(&part, &bytes)?;
        std::fs::rename(&part, &derived)?;
    }
    Ok(derived)
}

/// `model` with its big weights named by their place in the file called `location`, and nothing else changed.
pub fn mapped(model: &[u8], location: &str) -> anyhow::Result<Vec<u8>> {
    let none = Table::default();
    let mut done = Done::default();
    let mut out = Vec::with_capacity(16 << 20);
    let mut graphs = 0;
    for f in fields(model, 0)? {
        if f.number == 7 && f.wire == LEN {
            let mut graph = Vec::with_capacity(16 << 20);
            for g in fields(f.payload, f.start)? {
                if g.number == 5 && g.wire == LEN {
                    out_tensor(&mut graph, model, &g, location, &none, 0, &mut done)?;
                } else {
                    graph.extend_from_slice(g.whole);
                }
            }
            put_len(&mut out, 7, &graph);
            graphs += 1;
        } else {
            out.extend_from_slice(f.whole);
        }
    }
    anyhow::ensure!(graphs == 1, "a model without its graph"); // i18n: not shown (log detail)
    Ok(out)
}

/// The table and how it is dequantized, as the output projection names them.
#[derive(Clone, Debug, Default)]
struct Table {
    name: String,
    scale: String,
    zero: String,
}

/// The decoder's model (`model`, the downloaded file's bytes) with its shared table in `n` parts, every weight named by its place in the
/// file called `location`.
pub fn rewrite(model: &[u8], location: &str, n: usize) -> anyhow::Result<Vec<u8>> {
    let top = fields(model, 0)?;
    // The default domain's operator set: `Unsqueeze` takes its axes as an attribute before 13, as an input from 13.
    let mut opset = 0;
    for f in top.iter().filter(|f| f.number == 8 && f.wire == LEN) {
        let (mut domain, mut version) = (String::new(), 0);
        for p in fields(f.payload, f.start)? {
            match (p.number, p.wire) {
                (1, LEN) => domain = String::from_utf8_lossy(p.payload).into_owned(),
                (2, VARINT) => version = varint_value(p.whole)?,
                _ => {}
            }
        }
        if domain.is_empty() || domain == "ai.onnx" {
            opset = version;
        }
    }
    anyhow::ensure!(opset >= 11, "an operator set older than 11"); // i18n: not shown (log detail)
    let graph = top.iter().find(|f| f.number == 7 && f.wire == LEN).ok_or_else(|| anyhow::anyhow!("a model without a graph"))?; // i18n: not shown (log detail)
    let table = find_table(graph)?;
    let mut done = Done::default();
    let mut out = Vec::with_capacity(16 << 20);
    for f in &top {
        if f.number == 7 && f.wire == LEN {
            let rewritten = outer_graph(model, f.start, f.payload, location, &table, n, opset, &mut done)?;
            put_len(&mut out, 7, &rewritten);
        } else {
            out.extend_from_slice(f.whole);
        }
    }
    anyhow::ensure!(done.table && done.projections == 2 && done.embeddings == 2 && !done.other_use, "the decoder is not the one expected: {done:?}"); // i18n: not shown (log detail)
    Ok(out)
}

/// What the rewrite found and changed: the table split, the projection and the embedding in each branch, no other use of the table.
#[derive(Debug, Default)]
struct Done {
    table: bool,
    projections: usize,
    embeddings: usize,
    other_use: bool,
}

/// The table the output projection reads, from the first branch that has it: `MatMul(h, DequantizeLinear(Transpose(table), scale, zero))`.
fn find_table(graph: &Field) -> anyhow::Result<Table> {
    for f in fields(graph.payload, graph.start)? {
        if f.number != 1 || f.wire != LEN || op_type(f.payload)? != "If" {
            continue;
        }
        for a in fields(f.payload, f.start)?.into_iter().filter(|a| a.number == 5 && a.wire == LEN) {
            for g in fields(a.payload, a.start)?.into_iter().filter(|g| g.number == 6 && g.wire == LEN) {
                let nodes = nodes_of(g.payload, g.start)?;
                if let Some((_, _, turn, deq)) = projection(&nodes) {
                    return Ok(Table { name: turn.inputs[0].clone(), scale: deq.inputs[1].clone(), zero: deq.inputs[2].clone() });
                }
            }
        }
    }
    anyhow::bail!("no output projection of the expected shape in this model") // i18n: not shown (log detail)
}

/// The outer graph: its big weights named by their place, the table in parts, the branches of its `If` rewritten.
#[allow(clippy::too_many_arguments)]
fn outer_graph(file: &[u8], at: usize, graph: &[u8], location: &str, table: &Table, n: usize, opset: u64, done: &mut Done) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(16 << 20);
    for f in fields(graph, at)? {
        match (f.number, f.wire) {
            (5, LEN) => out_tensor(&mut out, file, &f, location, table, n, done)?,
            (1, LEN) => {
                let node = node_of(&f)?;
                if node.op == "If" {
                    let rewritten = if_node(f.payload, f.start, table, n, opset, done)?;
                    put_len(&mut out, 1, &rewritten);
                } else {
                    done.other_use |= node.inputs.contains(&table.name);
                    out.extend_from_slice(f.whole);
                }
            }
            _ => out.extend_from_slice(f.whole),
        }
    }
    Ok(out)
}

/// The bounds of slice `i` of `n`, in tokens.
fn bounds(i: usize, n: usize) -> (u64, u64) {
    let step = TOKENS.div_ceil(n as u64);
    ((i as u64 * step).min(TOKENS), ((i as u64 + 1) * step).min(TOKENS))
}

/// The name of slice `i` of the table.
fn slice_name(table: &Table, i: usize) -> String {
    format!("{}_part{i}", table.name)
}

/// An initializer: as it is when small, else with its bytes named by their place in the file (`data_location` EXTERNAL); the table as
/// its `n` slices of consecutive rows.
fn out_tensor(out: &mut Vec<u8>, file: &[u8], f: &Field, location: &str, table: &Table, n: usize, done: &mut Done) -> anyhow::Result<()> {
    let parts = fields(f.payload, f.start)?;
    let name = parts.iter().find(|p| p.number == 8 && p.wire == LEN).map(|p| String::from_utf8_lossy(p.payload).into_owned()).unwrap_or_default();
    if !table.name.is_empty() && (name == table.scale || name == table.zero) {
        // One scale and one zero for the whole table (per tensor): each slice is dequantized with them as the table was.
        anyhow::ensure!(dims_of(&parts)?.iter().product::<u64>() == 1, "the table is dequantized per row"); // i18n: not shown (log detail)
    }
    let Some(raw) = parts.iter().find(|p| p.number == 9 && p.wire == LEN).filter(|p| p.payload.len() >= EXTERNAL_FROM) else {
        anyhow::ensure!(table.name.is_empty() || name != table.name, "the table's bytes are not raw"); // i18n: not shown (log detail)
        out.extend_from_slice(f.whole);
        return Ok(());
    };
    anyhow::ensure!(raw.start + raw.payload.len() <= file.len(), "a weight past the file's end"); // i18n: not shown (log detail)
    // Everything but its name, its dimensions, its bytes and any earlier word of where they are.
    let rest: Vec<&Field> = parts.iter().filter(|p| !matches!(p.number, 1 | 8 | 9 | 13 | 14)).collect();
    let mut external = |name: &str, dims: &[u64], offset: usize, length: usize| {
        let mut tensor = Vec::new();
        let mut packed = Vec::new();
        for d in dims {
            put_varint(&mut packed, *d);
        }
        put_len(&mut tensor, 1, &packed);
        for p in &rest {
            tensor.extend_from_slice(p.whole);
        }
        put_len(&mut tensor, 8, name.as_bytes());
        for (key, value) in [("location", location.to_string()), ("offset", offset.to_string()), ("length", length.to_string())] {
            let mut entry = Vec::new();
            put_len(&mut entry, 1, key.as_bytes());
            put_len(&mut entry, 2, value.as_bytes());
            put_len(&mut tensor, 13, &entry);
        }
        put_varint_field(&mut tensor, 14, 1);
        put_len(out, 5, &tensor);
    };
    let dims = dims_of(&parts)?;
    if !table.name.is_empty() && name == table.name {
        let kind = parts.iter().find(|p| p.number == 2 && p.wire == VARINT).map(|p| varint_value(p.whole)).transpose()?.unwrap_or(0);
        // 8-bit integers (INT8 3, UINT8 2), TOKENS rows of WIDTH, one byte each.
        anyhow::ensure!(matches!(kind, 2 | 3) && dims == [TOKENS, WIDTH] && raw.payload.len() as u64 == TOKENS * WIDTH, "the table is not of the expected shape"); // i18n: not shown (log detail)
        for i in 0..n {
            let (a, b) = bounds(i, n);
            external(&slice_name(table, i), &[b - a, WIDTH], raw.start + (a * WIDTH) as usize, ((b - a) * WIDTH) as usize);
        }
        done.table = true;
    } else {
        external(&name, &dims, raw.start, raw.payload.len());
    }
    Ok(())
}

/// A tensor's dimensions (`dims`, packed or not).
fn dims_of(parts: &[Field]) -> anyhow::Result<Vec<u64>> {
    let mut dims = Vec::new();
    for p in parts.iter().filter(|p| p.number == 1) {
        match p.wire {
            VARINT => dims.push(varint_value(p.whole)?),
            LEN => {
                let mut at = 0;
                while at < p.payload.len() {
                    dims.push(varint(p.payload, &mut at)?);
                }
            }
            _ => anyhow::bail!("dimensions of an unknown kind"), // i18n: not shown (log detail)
        }
    }
    Ok(dims)
}

/// An `If` node whose branches are graphs: in each branch, the table's embedding and output projection in parts.
fn if_node(node: &[u8], at: usize, table: &Table, n: usize, opset: u64, done: &mut Done) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    for f in fields(node, at)? {
        if f.number == 5 && f.wire == LEN {
            let mut attribute = Vec::new();
            let mut name = String::new();
            for a in fields(f.payload, f.start)? {
                if a.number == 1 && a.wire == LEN {
                    name = String::from_utf8_lossy(a.payload).into_owned();
                }
            }
            for a in fields(f.payload, f.start)? {
                if a.number == 6 && a.wire == LEN {
                    let branch = branch_graph(a.payload, a.start, &name, table, n, opset, done)?;
                    put_len(&mut attribute, 6, &branch);
                } else {
                    attribute.extend_from_slice(a.whole);
                }
            }
            put_len(&mut out, 5, &attribute);
        } else {
            out.extend_from_slice(f.whole);
        }
    }
    Ok(out)
}

/// One node, read: what is needed to recognise the table's uses.
struct Node {
    op: String,
    inputs: Vec<String>,
    outputs: Vec<String>,
    /// Its `axis` attribute, when it has one.
    axis: Option<i64>,
}

fn node_of(f: &Field) -> anyhow::Result<Node> {
    let mut n = Node { op: String::new(), inputs: Vec::new(), outputs: Vec::new(), axis: None };
    for p in fields(f.payload, f.start)? {
        let text = || String::from_utf8_lossy(p.payload).into_owned();
        match (p.number, p.wire) {
            (1, LEN) => n.inputs.push(text()),
            (2, LEN) => n.outputs.push(text()),
            (4, LEN) => n.op = text(),
            (5, LEN) => {
                let a = fields(p.payload, p.start)?;
                if a.iter().any(|x| x.number == 1 && x.wire == LEN && x.payload == b"axis") {
                    if let Some(i) = a.iter().find(|x| x.number == 3 && x.wire == VARINT) {
                        n.axis = Some(varint_value(i.whole)? as i64);
                    }
                }
            }
            _ => {}
        }
    }
    Ok(n)
}

/// The nodes of a graph, with their place among its fields.
fn nodes_of(graph: &[u8], at: usize) -> anyhow::Result<Vec<(usize, Node)>> {
    fields(graph, at)?.iter().enumerate().filter(|(_, f)| f.number == 1 && f.wire == LEN).map(|(i, f)| node_of(f).map(|n| (i, n))).collect()
}

/// The output projection among `nodes`: the places of its `MatMul`, `DequantizeLinear` and `Transpose`, and the last two.
fn projection(nodes: &[(usize, Node)]) -> Option<(usize, &Node, &Node, &Node)> {
    let producer = |name: &str| nodes.iter().find(|(_, n)| n.outputs.iter().any(|o| o == name));
    let (head_at, head) = nodes.iter().find(|(_, n)| n.op == "MatMul" && n.outputs.first().is_some_and(|o| o == "logits") && n.inputs.len() == 2)?;
    let (_, deq) = producer(&head.inputs[1]).filter(|(_, n)| n.op == "DequantizeLinear" && n.inputs.len() == 3)?;
    let (_, turn) = producer(&deq.inputs[0]).filter(|(_, n)| n.op == "Transpose" && n.inputs.len() == 1)?;
    Some((*head_at, head, turn, deq))
}

/// A branch of the decoder: its embedding (`Gather(table, ids)`) and its output projection
/// (`logits = MatMul(h, DequantizeLinear(Transpose(table), scale, zero))`) in parts.
#[allow(clippy::too_many_arguments)]
fn branch_graph(graph: &[u8], at: usize, tag: &str, table: &Table, n: usize, opset: u64, done: &mut Done) -> anyhow::Result<Vec<u8>> {
    let all = fields(graph, at)?;
    let nodes = nodes_of(graph, at)?;
    let Some((_, head, turn, deq)) = projection(&nodes) else {
        // A branch without the projection must not read the table either.
        done.other_use |= nodes.iter().any(|(_, n)| n.inputs.contains(&table.name));
        return Ok(graph.to_vec());
    };
    anyhow::ensure!(turn.inputs[0] == table.name && deq.inputs[1] == table.scale && deq.inputs[2] == table.zero, "the branches project with other tables"); // i18n: not shown (log detail)
    let hidden = head.inputs[0].clone();
    let (gone_head, gone_deq, gone_turn) = (head.outputs[0].clone(), deq.outputs[0].clone(), turn.outputs[0].clone());
    // The transposed copy feeds nothing but the projection.
    anyhow::ensure!(nodes.iter().filter(|(_, n)| n.inputs.contains(&gone_turn) || n.inputs.contains(&gone_deq)).count() == 2, "the transposed table has other uses"); // i18n: not shown (log detail)
    let last_node = all.iter().rposition(|f| f.number == 1 && f.wire == LEN).unwrap_or(0);
    let mut out = Vec::with_capacity(graph.len() + 16384);
    let mut b = Builder { out: &mut out, prefix: format!("lm_parts_{tag}"), opset, made: 0 };
    for (i, f) in all.iter().enumerate() {
        match nodes.iter().find(|(at, _)| *at == i).map(|(_, n)| n) {
            Some(node) if node.outputs.first().is_some_and(|o| *o == gone_head || *o == gone_deq || *o == gone_turn) => {}
            Some(node) if node.op == "Gather" && node.inputs.first() == Some(&table.name) && node.inputs.len() == 2 && node.axis.unwrap_or(0) == 0 => {
                b.embedding(table, n, &node.inputs[1], &node.outputs[0]);
                done.embeddings += 1;
            }
            Some(node) if node.inputs.contains(&table.name) => {
                done.other_use = true;
                b.out.extend_from_slice(f.whole);
            }
            _ => b.out.extend_from_slice(f.whole),
        }
        if i == last_node {
            b.projection(table, n, &hidden);
            done.projections += 1;
        }
    }
    Ok(out)
}

/// Writes nodes into a graph, each output named after the rewrite and its branch.
struct Builder<'a> {
    out: &'a mut Vec<u8>,
    prefix: String,
    opset: u64,
    made: usize,
}

impl Builder<'_> {
    fn name(&mut self, what: &str) -> String {
        self.made += 1;
        format!("{}_{what}_{}", self.prefix, self.made)
    }

    fn node(&mut self, op: &str, inputs: &[&str], output: &str, attributes: &[Vec<u8>]) {
        let mut n = Vec::new();
        for i in inputs {
            put_len(&mut n, 1, i.as_bytes());
        }
        put_len(&mut n, 2, output.as_bytes());
        put_len(&mut n, 3, format!("{output}_{op}").as_bytes());
        put_len(&mut n, 4, op.as_bytes());
        for a in attributes {
            put_len(&mut n, 5, a);
        }
        put_len(self.out, 1, &n);
    }

    /// `op(inputs)` into a new name.
    fn op(&mut self, op: &str, inputs: &[&str], attributes: &[Vec<u8>]) -> String {
        let out = self.name(&op.to_lowercase());
        self.node(op, inputs, &out, attributes);
        out
    }

    /// A constant of 64-bit integers: a scalar when `shape` is empty, else of that shape.
    fn ints(&mut self, values: &[i64], shape: &[u64]) -> String {
        let out = self.name("const");
        let mut t = Vec::new();
        if !shape.is_empty() {
            let mut packed = Vec::new();
            for d in shape {
                put_varint(&mut packed, *d);
            }
            put_len(&mut t, 1, &packed);
        }
        put_varint_field(&mut t, 2, 7); // INT64
        let mut packed = Vec::new();
        for v in values {
            put_varint(&mut packed, *v as u64);
        }
        put_len(&mut t, 7, &packed);
        put_len(&mut t, 8, out.as_bytes());
        let mut a = Vec::new();
        put_len(&mut a, 1, b"value");
        put_len(&mut a, 5, &t);
        put_varint_field(&mut a, 20, 4); // TENSOR
        self.node("Constant", &[], &out, &[a]);
        out
    }

    fn int_attr(name: &str, v: i64) -> Vec<u8> {
        let mut a = Vec::new();
        put_len(&mut a, 1, name.as_bytes());
        put_varint_field(&mut a, 3, v as u64);
        put_varint_field(&mut a, 20, 2); // INT
        a
    }

    fn ints_attr(name: &str, values: &[i64]) -> Vec<u8> {
        let mut a = Vec::new();
        put_len(&mut a, 1, name.as_bytes());
        for v in values {
            put_varint_field(&mut a, 8, *v as u64);
        }
        put_varint_field(&mut a, 20, 7); // INTS
        a
    }

    /// `x` with a last axis of 1 added.
    fn unsqueeze_last(&mut self, x: &str) -> String {
        if self.opset >= 13 {
            let axes = self.ints(&[-1], &[1]);
            self.op("Unsqueeze", &[x, &axes], &[])
        } else {
            self.op("Unsqueeze", &[x], &[Self::ints_attr("axes", &[-1])])
        }
    }

    /// `output = Gather(table, ids)`, read from the slice that holds each token: in each slice, the row of the token if it is there
    /// (else its first row), and `Where` keeps the row of the slice that holds it. The 8-bit row as stored, as `Gather` gave it.
    fn embedding(&mut self, table: &Table, n: usize, ids: &str, output: &str) {
        let zero = self.ints(&[0], &[]);
        let mut chosen: Option<String> = None;
        for i in 0..n {
            let (a, b) = bounds(i, n);
            let (lo, hi) = (self.ints(&[a as i64], &[]), self.ints(&[b as i64], &[]));
            let below = self.op("Less", &[ids, &lo], &[]);
            let from = self.op("Not", &[&below], &[]);
            let before = self.op("Less", &[ids, &hi], &[]);
            let inside = self.op("And", &[&from, &before], &[]);
            let local = self.op("Sub", &[ids, &lo], &[]);
            let index = self.op("Where", &[&inside, &local, &zero], &[]);
            let rows = self.op("Gather", &[&slice_name(table, i), &index], &[Self::int_attr("axis", 0)]);
            chosen = Some(match chosen {
                None => rows,
                Some(so_far) => {
                    let mask = self.unsqueeze_last(&inside);
                    if i + 1 == n {
                        self.node("Where", &[&mask, &rows, &so_far], output, &[]);
                        output.to_string()
                    } else {
                        self.op("Where", &[&mask, &rows, &so_far], &[])
                    }
                }
            });
        }
        if n == 1 {
            self.node("Identity", &[chosen.as_deref().unwrap_or_default()], output, &[]);
        }
    }

    /// `logits = MatMul(h, DequantizeLinear(table)ᵀ)` as the slices' `MatMul(DequantizeLinear(slice), hᵀ)`, put together and turned back.
    fn projection(&mut self, table: &Table, n: usize, hidden: &str) {
        let flat = self.ints(&[-1, WIDTH as i64], &[2]);
        let vocab = self.ints(&[TOKENS as i64], &[1]);
        let (s0, s2) = (self.ints(&[0], &[1]), self.ints(&[2], &[1]));
        let shape = self.op("Shape", &[hidden], &[]);
        let lead = self.op("Slice", &[&shape, &s0, &s2], &[]);
        let out_shape = self.op("Concat", &[&lead, &vocab], &[Self::int_attr("axis", 0)]);
        let rows = self.op("Reshape", &[hidden, &flat], &[]);
        let turned = self.op("Transpose", &[&rows], &[Self::ints_attr("perm", &[1, 0])]);
        let mut logits = Vec::new();
        for i in 0..n {
            let values = self.op("DequantizeLinear", &[&slice_name(table, i), &table.scale, &table.zero], &[]);
            logits.push(self.op("MatMul", &[&values, &turned], &[]));
        }
        let names: Vec<&str> = logits.iter().map(String::as_str).collect();
        let together = self.op("Concat", &names, &[Self::int_attr("axis", 0)]);
        let back = self.op("Transpose", &[&together], &[Self::ints_attr("perm", &[1, 0])]);
        self.node("Reshape", &[&back, &out_shape], "logits", &[]);
    }
}

fn op_type(node: &[u8]) -> anyhow::Result<String> {
    for f in fields(node, 0)? {
        if f.number == 4 && f.wire == LEN {
            return Ok(String::from_utf8_lossy(f.payload).into_owned());
        }
    }
    Ok(String::new())
}

/// The value of a varint field (`whole`: its key and its value).
fn varint_value(whole: &[u8]) -> anyhow::Result<u64> {
    let mut at = 0;
    varint(whole, &mut at)?;
    varint(whole, &mut at)
}

// Protocol Buffers' wire format, as much of it as the rewrite needs.

const VARINT: u8 = 0;
const I64: u8 = 1;
const LEN: u8 = 2;
const I32: u8 = 5;

/// A field of a message: its number and wire type, its bytes as they are (`whole`, the key included), and for a length-delimited
/// one its payload and where that starts in the file.
struct Field<'a> {
    number: u32,
    wire: u8,
    whole: &'a [u8],
    payload: &'a [u8],
    start: usize,
}

fn varint(buf: &[u8], at: &mut usize) -> anyhow::Result<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let b = *buf.get(*at).ok_or_else(|| anyhow::anyhow!("a number cut short"))?; // i18n: not shown (log detail)
        *at += 1;
        v |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok(v);
        }
    }
    anyhow::bail!("a number too long") // i18n: not shown (log detail)
}

/// The fields of the message `buf`, which starts at `base` in the file.
fn fields(buf: &[u8], base: usize) -> anyhow::Result<Vec<Field<'_>>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < buf.len() {
        let begin = at;
        let key = varint(buf, &mut at)?;
        let (number, wire) = ((key >> 3) as u32, (key & 7) as u8);
        let (payload_at, end) = match wire {
            VARINT => {
                varint(buf, &mut at)?;
                (begin, at)
            }
            I64 => (at, at + 8),
            LEN => {
                let n = varint(buf, &mut at)? as usize;
                (at, at.checked_add(n).ok_or_else(|| anyhow::anyhow!("a length too long"))?) // i18n: not shown (log detail)
            }
            I32 => (at, at + 4),
            _ => anyhow::bail!("a field of an unknown kind"), // i18n: not shown (log detail)
        };
        anyhow::ensure!(end <= buf.len(), "a field past its message's end"); // i18n: not shown (log detail)
        out.push(Field { number, wire, whole: &buf[begin..end], payload: &buf[payload_at..end], start: base + payload_at });
        at = end;
    }
    Ok(out)
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn put_varint_field(out: &mut Vec<u8>, number: u32, v: u64) {
    put_varint(out, u64::from(number) << 3 | u64::from(VARINT));
    put_varint(out, v);
}

fn put_len(out: &mut Vec<u8>, number: u32, bytes: &[u8]) {
    put_varint(out, u64::from(number) << 3 | u64::from(LEN));
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_fields_read_back_as_written() {
        let mut m = Vec::new();
        put_varint_field(&mut m, 3, 300);
        put_len(&mut m, 7, b"inner");
        put_varint_field(&mut m, 20, u64::MAX);
        let f = fields(&m, 10).unwrap();
        assert_eq!(f.len(), 3);
        assert_eq!((f[0].number, f[0].wire), (3, VARINT));
        assert_eq!(varint_value(f[0].whole).unwrap(), 300);
        assert_eq!(varint_value(f[2].whole).unwrap(), u64::MAX);
        assert_eq!((f[1].number, f[1].payload, f[1].start), (7, &b"inner"[..], 10 + 5)); // after 3 bytes of the first field, a key and a length
        assert_eq!(f.iter().map(|x| x.whole.len()).sum::<usize>(), m.len());
    }

    #[test]
    fn a_cut_message_is_refused() {
        let mut m = Vec::new();
        put_len(&mut m, 1, b"abcdef");
        assert!(fields(&m[..m.len() - 2], 0).is_err());
    }

    /// A model without the projection is refused (and the original is then loaded).
    #[test]
    fn a_model_without_the_projection_is_refused() {
        let mut node = Vec::new();
        put_len(&mut node, 1, b"x");
        put_len(&mut node, 2, b"y");
        put_len(&mut node, 4, b"Relu");
        let mut graph = Vec::new();
        put_len(&mut graph, 1, &node);
        let mut model = Vec::new();
        put_varint_field(&mut model, 1, 8);
        put_len(&mut model, 7, &graph);
        assert!(rewrite(&model, "m.onnx", 8).is_err());
    }
}
