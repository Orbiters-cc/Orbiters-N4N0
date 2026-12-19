// A viewer's radix sort (batch 1229, kernels): the same stable LSD sort of (key, value) pairs, 4 bits a pass, as sort.wgsl,
// sized on the GPU by the entries the view really made (scan.wgsl `total`: [1] is the clamped count) instead of the sort's
// room, and with three dispatches a pass instead of five:
//   count_blocks: each block of BLOCK entries' histogram of the pass's digit → hist[digit · blocks + block]
//   scan_hist:    one workgroup scans the 16 · blocks counters (exclusive) into hist_out: every (digit, block)'s first slot
//   scatter_blocks: each block, read into the workgroup's memory; each invocation counts the digits of PER consecutive entries
//                 in packed counters (16 digits × 16 bits in eight words), one workgroup prefix sum of those gives each its
//                 entries' ranks among the block's with the same digit, they are placed in digit order in the workgroup's memory
//                 and written out in that order, neighbouring invocations to neighbouring slots. sort.wgsl's scatter needed five
//                 1-bit splits of eight steps each a row of 256 (about 90 barriers); this needs one prefix sum of eight steps a block
//                 of 2048, and no subgroup operations, which D3D12's shader compiler here does not have.
// Blocks are BLOCK entries in index order and ranks in index order inside a block: the placement, and so the sorted keys and
// values, are sort.wgsl's bit for bit (crate::gpu tests `training_and_viewers_sort_alike`).

const ROW: u32 = 256u;
const CHUNKS: u32 = 8u;
const BLOCK: u32 = 2048u;
// Entries an invocation counts and places: BLOCK / ROW.
const PER: u32 = 8u;

struct SortInfo {
    // Elements at most (the sort's room), unused, shift of this pass, unused.
    n: u32,
    blocks: u32,
    shift: u32,
    pad: u32,
}

@group(0) @binding(0) var<uniform> info: SortInfo;
@group(0) @binding(1) var<storage, read> keys_in: array<u32>;
@group(0) @binding(2) var<storage, read> values_in: array<u32>;
// count_blocks writes the histograms here; scatter_blocks reads the scanned ones (bound to hist_out's buffer).
@group(0) @binding(3) var<storage, read_write> hist: array<u32>;
@group(0) @binding(4) var<storage, read_write> keys_out: array<u32>;
@group(0) @binding(5) var<storage, read_write> values_out: array<u32>;
@group(0) @binding(6) var<storage, read> totals: array<u32>;
@group(0) @binding(7) var<storage, read_write> hist_out: array<u32>;

fn entries() -> u32 {
    return min(info.n, totals[1]);
}

fn block_count() -> u32 {
    return (entries() + BLOCK - 1u) / BLOCK;
}

// The workgroup's block: rows of 65,535 workgroups as scan.wgsl's `total` writes them (common.wgsl `counted_index`, no
// `num_workgroups`).
fn block_of(wid: vec3<u32>) -> u32 {
    return wid.x + wid.y * 65535u;
}

// One-hot packed counters: digit d adds 1 << 16·(d & 1) to word d >> 1 (words 0-3 the first vector, 4-7 the second).
fn one_lo(d: u32) -> vec4<u32> {
    return select(vec4<u32>(0u), vec4<u32>(1u << ((d & 1u) * 16u)), LANES == vec4<u32>(d >> 1u));
}

fn one_hi(d: u32) -> vec4<u32> {
    return select(vec4<u32>(0u), vec4<u32>(1u << ((d & 1u) * 16u)), LANES + vec4<u32>(4u) == vec4<u32>(d >> 1u));
}

// The packed counters of the workgroup's invocations (a reduction in count_blocks, a prefix sum in scatter_blocks).
var<workgroup> packed_lo: array<vec4<u32>, 256>;
var<workgroup> packed_hi: array<vec4<u32>, 256>;

@compute @workgroup_size(256)
fn count_blocks(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>) {
    let block = block_of(wid);
    let blocks = block_count();
    let n = entries();
    // Counted in registers (the order does not matter here, so neighbouring invocations read neighbouring entries), then summed.
    var lo = vec4<u32>(0u);
    var hi = vec4<u32>(0u);
    for (var c = 0u; c < CHUNKS; c++) {
        let i = block * BLOCK + c * ROW + li;
        if (i < n) {
            let d = (keys_in[i] >> info.shift) & 15u;
            lo += one_lo(d);
            hi += one_hi(d);
        }
    }
    packed_lo[li] = lo;
    packed_hi[li] = hi;
    for (var off = 128u; off > 0u; off = off >> 1u) {
        workgroupBarrier();
        if (li < off) {
            packed_lo[li] += packed_lo[li + off];
            packed_hi[li] += packed_hi[li + off];
        }
    }
    workgroupBarrier();
    if (li < 16u && block < blocks) {
        hist[li * blocks + block] = field(packed_lo[0], packed_hi[0], li);
    }
}

var<workgroup> partial: array<u32, 256>;

// One workgroup: each thread sums a run of the counters, the runs' sums are scanned, and each thread writes its run's
// exclusive prefix (a viewer's few thousand counters: 16 a block of 2048 entries).
@compute @workgroup_size(256)
fn scan_hist(@builtin(local_invocation_index) li: u32) {
    let n = 16u * block_count();
    let per = (n + 255u) / 256u;
    let lo = min(li * per, n);
    let hi = min(lo + per, n);
    var sum = 0u;
    for (var k = lo; k < hi; k++) {
        sum += hist[k];
    }
    partial[li] = sum;
    for (var off = 1u; off < 256u; off = off << 1u) {
        workgroupBarrier();
        var s = partial[li];
        if (li >= off) {
            s += partial[li - off];
        }
        workgroupBarrier();
        partial[li] = s;
    }
    workgroupBarrier();
    var acc = partial[li] - sum;
    for (var k = lo; k < hi; k++) {
        let v = hist[k];
        hist_out[k] = acc;
        acc += v;
    }
}

const LANES: vec4<u32> = vec4<u32>(0u, 1u, 2u, 3u);

fn field(lo: vec4<u32>, hi: vec4<u32>, d: u32) -> u32 {
    let w = d >> 1u;
    let pick = select(hi, lo, vec4<bool>(w < 4u)) & select(vec4<u32>(0u), vec4<u32>(0xffffffffu), LANES == vec4<u32>(w & 3u));
    let word = pick.x | pick.y | pick.z | pick.w;
    return (word >> ((d & 1u) * 16u)) & 0xffffu;
}

// The block's entries, as read and then in digit order.
var<workgroup> block_keys: array<u32, BLOCK>;
var<workgroup> block_values: array<u32, BLOCK>;
// Each digit's first place in the block (sorted by digit), and its first slot in the output.
var<workgroup> digit_start: array<u32, 16>;
var<workgroup> first_slot: array<u32, 16>;
// The entries this workgroup sorts at most, as a value every invocation holds alike (barriers follow it).
var<workgroup> row_entries: u32;

@compute @workgroup_size(256)
fn scatter_blocks(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>) {
    let block = block_of(wid);
    if (li == 0u) {
        row_entries = entries();
    }
    let n = workgroupUniformLoad(&row_entries);
    let blocks = (n + BLOCK - 1u) / BLOCK;
    // Nothing of this block (uniform: `block` is the workgroup's).
    if (block >= blocks) {
        return;
    }
    let base = block * BLOCK;
    let m = min(BLOCK, n - base);
    for (var c = 0u; c < CHUNKS; c++) {
        let j = c * ROW + li;
        if (j < m) {
            block_keys[j] = keys_in[base + j];
            block_values[j] = values_in[base + j];
        }
    }
    workgroupBarrier();
    // This invocation's PER consecutive entries, and their digits counted.
    var keys: array<u32, PER>;
    var values: array<u32, PER>;
    var lo = vec4<u32>(0u);
    var hi = vec4<u32>(0u);
    for (var k = 0u; k < PER; k++) {
        let j = li * PER + k;
        if (j < m) {
            keys[k] = block_keys[j];
            values[k] = block_values[j];
            let d = (keys[k] >> info.shift) & 15u;
            lo += one_lo(d);
            hi += one_hi(d);
        }
    }
    packed_lo[li] = lo;
    packed_hi[li] = hi;
    // Inclusive prefix sum of the packed counters over the invocations.
    for (var off = 1u; off < 256u; off = off << 1u) {
        workgroupBarrier();
        var a = packed_lo[li];
        var b = packed_hi[li];
        if (li >= off) {
            a += packed_lo[li - off];
            b += packed_hi[li - off];
        }
        workgroupBarrier();
        packed_lo[li] = a;
        packed_hi[li] = b;
    }
    workgroupBarrier();
    if (li < 16u) {
        let all_lo = packed_lo[255];
        let all_hi = packed_hi[255];
        var start = 0u;
        for (var d = 0u; d < li; d++) {
            start += field(all_lo, all_hi, d);
        }
        digit_start[li] = start;
        first_slot[li] = hist[li * blocks + block];
    }
    // The entries before this invocation's with each digit: its inclusive sum less its own.
    var before_lo = packed_lo[li] - lo;
    var before_hi = packed_hi[li] - hi;
    workgroupBarrier();
    for (var k = 0u; k < PER; k++) {
        let j = li * PER + k;
        if (j < m) {
            let d = (keys[k] >> info.shift) & 15u;
            let at = digit_start[d] + field(before_lo, before_hi, d);
            block_keys[at] = keys[k];
            block_values[at] = values[k];
            before_lo += one_lo(d);
            before_hi += one_hi(d);
        }
    }
    workgroupBarrier();
    // In digit order, so neighbouring invocations write neighbouring slots.
    for (var c = 0u; c < CHUNKS; c++) {
        let j = c * ROW + li;
        if (j < m) {
            let key = block_keys[j];
            let d = (key >> info.shift) & 15u;
            let dst = first_slot[d] + (j - digit_start[d]);
            keys_out[dst] = key;
            values_out[dst] = block_values[j];
        }
    }
}
