// A viewer's radix sort (batch 1229, kernels): the same stable LSD sort of (key, value) pairs, 4 bits a pass, as sort.wgsl,
// sized on the GPU by the entries the view really made (scan.wgsl `total`: [1] is the clamped count) instead of the sort's
// room, and with three dispatches a pass instead of five:
//   count_blocks: each block of BLOCK entries' histogram of the pass's digit → hist[digit · blocks + block]
//   scan_hist:    one workgroup scans the 16 · blocks counters (exclusive) into hist_out: every (digit, block)'s first slot
//   scatter_blocks: each block, CHUNKS rows of 256 in order, ranks its entries among the row's with the same digit by one
//                 workgroup prefix sum of packed counters (16 digits × 16 bits in eight words), then writes each to its digit's
//                 slot. sort.wgsl's scatter needed five 1-bit splits of eight steps each (about 90 barriers a row); this needs
//                 eight steps (16 barriers) and no subgroup operations, which D3D12's shader compiler here does not have.
// Blocks are BLOCK entries in index order, rows in order inside a block and ranks in index order inside a row: the placement,
// and so the sorted keys and values, are sort.wgsl's bit for bit (crate::gpu tests `training_and_viewers_sort_alike`).

const ROW: u32 = 256u;
const CHUNKS: u32 = 8u;
const BLOCK: u32 = 2048u;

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

fn block_of(wid: vec3<u32>, nwg: vec3<u32>) -> u32 {
    return wid.x + wid.y * nwg.x;
}

var<workgroup> counts: array<atomic<u32>, 16>;

@compute @workgroup_size(256)
fn count_blocks(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let block = block_of(wid, nwg);
    let blocks = block_count();
    let n = entries();
    if (li < 16u) {
        atomicStore(&counts[li], 0u);
    }
    workgroupBarrier();
    for (var c = 0u; c < CHUNKS; c++) {
        let i = block * BLOCK + c * ROW + li;
        if (i < n) {
            atomicAdd(&counts[(keys_in[i] >> info.shift) & 15u], 1u);
        }
    }
    workgroupBarrier();
    if (li < 16u && block < blocks) {
        hist[li * blocks + block] = atomicLoad(&counts[li]);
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

// The packed counters of a row: digit d's count in bits 16·(d & 1) of word d >> 1, words 0-3 in `packed_lo`, 4-7 in `packed_hi`.
var<workgroup> packed_lo: array<vec4<u32>, 256>;
var<workgroup> packed_hi: array<vec4<u32>, 256>;
var<workgroup> row_keys: array<u32, 256>;
var<workgroup> row_values: array<u32, 256>;
var<workgroup> row_digits: array<u32, 256>;
// Each digit's first place in the row (sorted by digit), and its next slot in the output.
var<workgroup> row_start: array<u32, 16>;
var<workgroup> next_slot: array<u32, 16>;

const LANES: vec4<u32> = vec4<u32>(0u, 1u, 2u, 3u);

fn field(lo: vec4<u32>, hi: vec4<u32>, d: u32) -> u32 {
    let w = d >> 1u;
    let pick = select(hi, lo, vec4<bool>(w < 4u)) & select(vec4<u32>(0u), vec4<u32>(0xffffffffu), LANES == vec4<u32>(w & 3u));
    let word = pick.x | pick.y | pick.z | pick.w;
    return (word >> ((d & 1u) * 16u)) & 0xffffu;
}

// The entries this workgroup sorts at most, as a value every invocation holds alike (barriers follow it).
var<workgroup> row_entries: u32;

@compute @workgroup_size(256)
fn scatter_blocks(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let block = block_of(wid, nwg);
    if (li == 0u) {
        row_entries = entries();
    }
    let n = workgroupUniformLoad(&row_entries);
    let blocks = (n + BLOCK - 1u) / BLOCK;
    if (li < 16u && block < blocks) {
        next_slot[li] = hist[li * blocks + block];
    }
    for (var c = 0u; c < CHUNKS; c++) {
        let base = block * BLOCK + c * ROW;
        // Rows past the end: nothing left in this block (uniform: `base` is the workgroup's).
        if (block >= blocks || base >= n) {
            break;
        }
        let i = base + li;
        let valid = i < n;
        var key = 0u;
        var value = 0u;
        var digit = 16u;
        var lo = vec4<u32>(0u);
        var hi = vec4<u32>(0u);
        if (valid) {
            key = keys_in[i];
            value = values_in[i];
            digit = (key >> info.shift) & 15u;
            let one = vec4<u32>(1u << ((digit & 1u) * 16u));
            let w = digit >> 1u;
            lo = select(vec4<u32>(0u), one, LANES == vec4<u32>(w));
            hi = select(vec4<u32>(0u), one, LANES + vec4<u32>(4u) == vec4<u32>(w));
        }
        workgroupBarrier();
        packed_lo[li] = lo;
        packed_hi[li] = hi;
        // Inclusive prefix sum of the packed counters over the row.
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
        let all_lo = packed_lo[255];
        let all_hi = packed_hi[255];
        if (li < 16u) {
            var start = 0u;
            for (var d = 0u; d < li; d++) {
                start += field(all_lo, all_hi, d);
            }
            row_start[li] = start;
        }
        workgroupBarrier();
        if (valid) {
            // The entries of the row before this one with its digit, then this one.
            let rank = field(packed_lo[li], packed_hi[li], digit) - 1u;
            let at = row_start[digit] + rank;
            row_keys[at] = key;
            row_values[at] = value;
            row_digits[at] = digit;
        }
        workgroupBarrier();
        // In digit order, so neighbouring threads write neighbouring slots.
        if (li < min(ROW, n - base)) {
            let d = row_digits[li];
            let dst = next_slot[d] + (li - row_start[d]);
            keys_out[dst] = row_keys[li];
            values_out[dst] = row_values[li];
        }
        workgroupBarrier();
        if (li < 16u) {
            next_slot[li] += field(all_lo, all_hi, li);
        }
    }
}
