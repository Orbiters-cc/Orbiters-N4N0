// Training-only 4-pass 8-bit Warp-Level Multi-Split (WLMS) subgroup radix sort of (key, value) pairs.
// Enabled when training on a 32-lane subgroup GPU with >= 28 KB workgroup memory; viewers and other GPUs
// keep sort_viewer.wgsl. Produces bit-for-bit identical stable sorted output to sort_viewer.wgsl
// (verified by gpu::tests::training_and_viewers_sort_alike) in half the global passes (4 vs 8),
// 20 barriers total vs ~152, and 256 parallel coalesced histogram-scan workgroups instead of 1.

const ROW: u32 = 256u;
const CHUNKS: u32 = 8u;
const BLOCK: u32 = 2048u;
const RADIX: u32 = 256u;

struct SortInfo {
    // Elements at most (the sort's room), unused, shift of this pass (0, 8, 16, 24), unused.
    n: u32,
    blocks: u32,
    shift: u32,
    pad: u32,
}

@group(0) @binding(0) var<uniform> info: SortInfo;
@group(0) @binding(1) var<storage, read> keys_in: array<u32>;
@group(0) @binding(2) var<storage, read> values_in: array<u32>;
// Per-block 256-bin histograms: hist[digit * blocks + block], scanned in place per digit by scan_hist_digits.
@group(0) @binding(3) var<storage, read_write> hist: array<u32>;
@group(0) @binding(4) var<storage, read_write> keys_out: array<u32>;
@group(0) @binding(5) var<storage, read_write> values_out: array<u32>;
@group(0) @binding(6) var<storage, read> totals: array<u32>;
// Per-digit global totals (256 u32s), scanned exclusively in place by scan_digits.
@group(0) @binding(7) var<storage, read_write> digit_totals: array<u32>;

fn entries() -> u32 {
    return min(info.n, totals[1]);
}

fn block_of(wid: vec3<u32>) -> u32 {
    return wid.x + wid.y * 65535u;
}

var<workgroup> wg_entries: u32;
var<workgroup> sg_sums: array<u32, 8>;
var<workgroup> wg_total: u32;
// 26,660 bytes total workgroup storage (< 28 KB -> 3 blocks/SM on Ada Lovelace):
// 8 warp-private 256-bin histograms + 2048-entry key/value reorder buffers + digit & global offsets.
var<workgroup> warp_hist: array<u32, 2048>;
var<workgroup> block_keys: array<u32, BLOCK>;
var<workgroup> block_vals: array<u32, BLOCK>;
var<workgroup> digit_off: array<u32, RADIX>;
var<workgroup> global_off: array<u32, RADIX>;

@compute @workgroup_size(256)
fn count_blocks8(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>, @builtin(subgroup_invocation_id) lane: u32) {
    let block = block_of(wid);
    if (li == 0u) {
        wg_entries = entries();
    }
    let n = workgroupUniformLoad(&wg_entries);
    let blocks = (n + BLOCK - 1u) / BLOCK;
    if (block >= blocks) {
        return;
    }
    let sg_id = li >> 5u;
    let wh_base = sg_id * RADIX;
    for (var r = 0u; r < 8u; r++) {
        warp_hist[wh_base + r * 32u + lane] = 0u;
    }
    let base = block * BLOCK;
    let m = min(BLOCK, n - base);
    for (var r = 0u; r < 8u; r++) {
        let j = sg_id * 256u + r * 32u + lane;
        let valid = j < m;
        let k = select(0u, keys_in[base + j], valid);
        let d = (k >> info.shift) & 255u;
        var peer = subgroupBallot(valid).x;
        for (var bit = 0u; bit < 8u; bit++) {
            let has = ((d >> bit) & 1u) != 0u;
            let b = subgroupBallot(has).x;
            peer &= select(~b, b, has);
        }
        peer = select(0u, peer, valid);
        let leader = firstTrailingBit(peer);
        if (valid && lane == leader) {
            warp_hist[wh_base + d] += countOneBits(peer);
        }
        // The next round's leader of this digit may be another lane.
        subgroupBarrier();
    }
    workgroupBarrier();
    var sum = 0u;
    for (var w = 0u; w < 8u; w++) {
        sum += warp_hist[w * RADIX + li];
    }
    hist[li * blocks + block] = sum;
}

// 256 workgroups (one per 8-bit digit d = wid.x): coalesced in-place exclusive prefix scan of
// hist[d * blocks .. (d + 1) * blocks], writing the digit's grand total to digit_totals[d].
@compute @workgroup_size(256)
fn scan_hist_digits(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>, @builtin(subgroup_invocation_id) lane: u32) {
    let d = wid.x;
    if (li == 0u) {
        wg_entries = entries();
    }
    let n = workgroupUniformLoad(&wg_entries);
    let blocks = (n + BLOCK - 1u) / BLOCK;
    let row_base = d * blocks;
    let sg_id = li >> 5u;
    var carry = 0u;
    for (var base = 0u; base < blocks; base += 256u) {
        let idx = base + li;
        let v = select(0u, hist[row_base + idx], idx < blocks);
        let sg_ex = subgroupExclusiveAdd(v);
        if (lane == 31u) {
            sg_sums[sg_id] = sg_ex + v;
        }
        workgroupBarrier();
        let s = select(0u, sg_sums[lane], lane < 8u);
        let p = subgroupExclusiveAdd(s);
        if (sg_id == 0u && lane < 8u) {
            sg_sums[lane] = p;
        }
        if (li == 8u) {
            wg_total = p;
        }
        workgroupBarrier();
        if (idx < blocks) {
            hist[row_base + idx] = carry + sg_sums[sg_id] + sg_ex;
        }
        carry += wg_total;
        workgroupBarrier();
    }
    if (li == 0u) {
        digit_totals[d] = carry;
    }
}

// Single workgroup exclusive scan of the 256 per-digit totals in place.
@compute @workgroup_size(256)
fn scan_digits(@builtin(local_invocation_index) li: u32, @builtin(subgroup_invocation_id) lane: u32) {
    let sg_id = li >> 5u;
    let v = digit_totals[li];
    let sg_ex = subgroupExclusiveAdd(v);
    if (lane == 31u) {
        sg_sums[sg_id] = sg_ex + v;
    }
    workgroupBarrier();
    let s = select(0u, sg_sums[lane], lane < 8u);
    let p = subgroupExclusiveAdd(s);
    if (sg_id == 0u && lane < 8u) {
        sg_sums[lane] = p;
    }
    workgroupBarrier();
    digit_totals[li] = sg_sums[sg_id] + sg_ex;
}

@compute @workgroup_size(256)
fn scatter_blocks8(@builtin(local_invocation_index) li: u32, @builtin(workgroup_id) wid: vec3<u32>, @builtin(subgroup_invocation_id) lane: u32) {
    let block = block_of(wid);
    if (li == 0u) {
        wg_entries = entries();
    }
    let n = workgroupUniformLoad(&wg_entries);
    let blocks = (n + BLOCK - 1u) / BLOCK;
    if (block >= blocks) {
        return;
    }
    let sg_id = li >> 5u;
    let base = block * BLOCK;
    let m = min(BLOCK, n - base);

    // Zero this warp's private 256-bin histogram (disjoint across warps; no barrier needed before WLMS).
    let wh_base = sg_id * RADIX;
    for (var r = 0u; r < 8u; r++) {
        warp_hist[wh_base + r * 32u + lane] = 0u;
    }
    global_off[li] = digit_totals[li] + hist[li * blocks + block];

    // Each warp owns a contiguous 256-entry slab [sg_id * 256 .. (sg_id + 1) * 256) in strict index order,
    // coalesced 32-wide across lanes, ranking ties stably via ITS-safe full-warp 8-bit WLMS ballots.
    var k_reg: array<u32, 8>;
    var v_reg: array<u32, 8>;
    var rank_reg: array<u32, 8>;
    let lower_mask = (1u << lane) - 1u;
    for (var r = 0u; r < 8u; r++) {
        let j = sg_id * 256u + r * 32u + lane;
        let valid = j < m;
        let k = select(0u, keys_in[base + j], valid);
        let v = select(0u, values_in[base + j], valid);
        k_reg[r] = k;
        v_reg[r] = v;
        let d = (k >> info.shift) & 255u;

        // Full-warp 8-bit ballot intersection (all 32 lanes active -> Volta/Ada ITS-safe).
        var peer = subgroupBallot(valid).x;
        for (var bit = 0u; bit < 8u; bit++) {
            let has = ((d >> bit) & 1u) != 0u;
            let b = subgroupBallot(has).x;
            peer &= select(~b, b, has);
        }
        peer = select(0u, peer, valid);

        let rank_in_round = countOneBits(peer & lower_mask);
        let count_in_round = countOneBits(peer);
        let leader = firstTrailingBit(peer);
        let is_leader = valid && (lane == leader);
        var prev = 0u;
        if (is_leader) {
            prev = warp_hist[wh_base + d];
            warp_hist[wh_base + d] = prev + count_in_round;
        }
        let base_in_warp = subgroupShuffle(prev, select(0u, leader, valid));
        rank_reg[r] = base_in_warp + rank_in_round;
        // The next round's leader of this digit may be another lane.
        subgroupBarrier();
    }
    workgroupBarrier();

    // Thread li owns digit d = li: exclusive prefix across the 8 warps, yielding block-wide digit total sum_d.
    var sum_d = 0u;
    for (var w = 0u; w < 8u; w++) {
        let c = warp_hist[w * RADIX + li];
        warp_hist[w * RADIX + li] = sum_d;
        sum_d += c;
    }

    // Exclusive prefix sum of sum_d across digits 0..255 -> digit_off[d].
    let sg_ex = subgroupExclusiveAdd(sum_d);
    if (lane == 31u) {
        sg_sums[sg_id] = sg_ex + sum_d;
    }
    workgroupBarrier();
    let s = select(0u, sg_sums[lane], lane < 8u);
    let p = subgroupExclusiveAdd(s);
    if (sg_id == 0u && lane < 8u) {
        sg_sums[lane] = p;
    }
    workgroupBarrier();
    digit_off[li] = sg_sums[sg_id] + sg_ex;
    workgroupBarrier();

    // Scatter keys and values into workgroup memory in digit-sorted stable order.
    for (var r = 0u; r < 8u; r++) {
        let j = sg_id * 256u + r * 32u + lane;
        if (j < m) {
            let d = (k_reg[r] >> info.shift) & 255u;
            // These kernels run without runtime checks: whatever a driver makes of the ranks, no write leaves its buffer.
            let dst = (digit_off[d] + warp_hist[wh_base + d] + rank_reg[r]) & (BLOCK - 1u);
            block_keys[dst] = k_reg[r];
            block_vals[dst] = v_reg[r];
        }
    }
    workgroupBarrier();

    // Coalesced global scatter in digit order.
    for (var c = 0u; c < CHUNKS; c++) {
        let j = c * ROW + li;
        if (j < m) {
            let k = block_keys[j];
            let d = (k >> info.shift) & 255u;
            let dst = min(global_off[d] + (j - digit_off[d]), n - 1u);
            keys_out[dst] = k;
            values_out[dst] = block_vals[j];
        }
    }
}
