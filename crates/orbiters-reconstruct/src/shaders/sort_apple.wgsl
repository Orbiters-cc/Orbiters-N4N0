// Stable 8-bit training radix. Same buffers and dispatches as sort_train.wgsl.
// Assign the work by SIMD group and lane, independent of local invocation order.
// Each of eight groups ranks a contiguous slab of 256 keys in eight rounds.
const BLOCK = 2048u;
const RADIX = 256u;
struct SortInfo { n: u32, blocks: u32, shift: u32, pad: u32 }
@group(0) @binding(0) var<uniform> info: SortInfo;
@group(0) @binding(1) var<storage, read> keys_in: array<u32>;
@group(0) @binding(2) var<storage, read> values_in: array<u32>;
@group(0) @binding(3) var<storage, read_write> hist: array<u32>;
@group(0) @binding(4) var<storage, read_write> keys_out: array<u32>;
@group(0) @binding(5) var<storage, read_write> values_out: array<u32>;
@group(0) @binding(6) var<storage, read> totals: array<u32>;
@group(0) @binding(7) var<storage, read_write> digit_totals: array<u32>;

var<workgroup> rows: array<u32, BLOCK>;
var<workgroup> block_keys: array<u32, BLOCK>;
var<workgroup> block_values: array<u32, BLOCK>;
var<workgroup> digit_off: array<u32, RADIX>;
var<workgroup> global_off: array<u32, RADIX>;
var<workgroup> sums: array<u32, 8>;
var<workgroup> offsets: array<u32, 9>;
var<workgroup> entry_count: u32;

fn entries(i: u32) -> u32 {
    if (i == 0u) { entry_count = min(info.n, totals[1]); }
    return workgroupUniformLoad(&entry_count);
}

fn clear_row(row: u32, lane: u32) {
    for (var i = lane; i < RADIX; i += 32u) { rows[row + i] = 0u; }
    subgroupBarrier();
}

// Every lane participates, including the tail. Only the first peer updates the row.
fn peers(d: u32, valid: bool) -> u32 {
    var mask = subgroupBallot(valid).x;
    for (var bit = 0u; bit < 8u; bit++) {
        let has_bit = ((d >> bit) & 1u) != 0u;
        let b = subgroupBallot(has_bit).x;
        mask &= select(~b, b, has_bit);
    }
    return select(0u, mask, valid);
}

// Exclusive workgroup prefix and grand total. Separate scratch for the two levels.
fn scan(v: u32, sg: u32, lane: u32) -> vec2<u32> {
    let pre = subgroupExclusiveAdd(v);
    if (lane == 31u) { sums[sg] = pre + v; }
    workgroupBarrier();
    var s = 0u;
    if (lane < 8u) { s = sums[lane]; }
    let off = subgroupExclusiveAdd(s);
    if (sg == 0u && lane <= 8u) { offsets[lane] = off; }
    workgroupBarrier();
    return vec2<u32>(pre + offsets[sg], offsets[8]);
}

@compute @workgroup_size(256)
fn count_blocks8(@builtin(workgroup_id) wid: vec3<u32>, @builtin(subgroup_id) sg: u32, @builtin(subgroup_invocation_id) lane: u32) {
    let i = sg * 32u + lane;
    let block = wid.x + wid.y * 65535u;
    let n = entries(i);
    let blocks = (n + BLOCK - 1u) / BLOCK;
    if (block >= blocks) { return; }
    let row = sg * RADIX;
    clear_row(row, lane);
    for (var r = 0u; r < 8u; r++) {
        let j = block * BLOCK + row + r * 32u + lane;
        var d = 0u;
        if (j < n) { d = (keys_in[j] >> info.shift) & 255u; }
        let mask = peers(d, j < n);
        if (j < n && lane == firstTrailingBit(mask)) { rows[row + d] += countOneBits(mask); }
        subgroupBarrier();
    }
    workgroupBarrier();
    var sum = 0u;
    for (var w = 0u; w < 8u; w++) { sum += rows[w * RADIX + i]; }
    hist[i * blocks + block] = sum;
}

// Scan each digit's block counts in place, carrying across chunks of 256 blocks.
@compute @workgroup_size(256)
fn scan_hist_digits(@builtin(workgroup_id) wid: vec3<u32>, @builtin(subgroup_id) sg: u32, @builtin(subgroup_invocation_id) lane: u32) {
    let i = sg * 32u + lane;
    let blocks = (entries(i) + BLOCK - 1u) / BLOCK;
    var carry = 0u;
    for (var base = 0u; base < blocks; base += 256u) {
        let j = wid.x * blocks + base + i;
        var v = 0u;
        if (base + i < blocks) { v = hist[j]; }
        let p = scan(v, sg, lane);
        if (base + i < blocks) { hist[j] = carry + p.x; }
        carry += p.y;
        workgroupBarrier();
    }
    if (i == 0u) { digit_totals[wid.x] = carry; }
}

@compute @workgroup_size(256)
fn scan_digits(@builtin(subgroup_id) sg: u32, @builtin(subgroup_invocation_id) lane: u32) {
    let i = sg * 32u + lane;
    digit_totals[i] = scan(digit_totals[i], sg, lane).x;
}

@compute @workgroup_size(256)
fn scatter_blocks8(@builtin(workgroup_id) wid: vec3<u32>, @builtin(subgroup_id) sg: u32, @builtin(subgroup_invocation_id) lane: u32) {
    let i = sg * 32u + lane;
    let block = wid.x + wid.y * 65535u;
    let n = entries(i);
    let blocks = (n + BLOCK - 1u) / BLOCK;
    if (block >= blocks) { return; }
    let base = block * BLOCK;
    let m = min(BLOCK, n - base);
    let row = sg * RADIX;
    global_off[i] = digit_totals[i] + hist[i * blocks + block];
    clear_row(row, lane);
    var keys: array<u32, 8>;
    var vals: array<u32, 8>;
    var ranks: array<u32, 8>;
    for (var r = 0u; r < 8u; r++) {
        let j = row + r * 32u + lane;
        if (j < m) {
            keys[r] = keys_in[base + j];
            vals[r] = values_in[base + j];
        }
        let d = (keys[r] >> info.shift) & 255u;
        let mask = peers(d, j < m);
        let leader = select(0u, firstTrailingBit(mask), j < m);
        var prior = 0u;
        if (j < m && lane == leader) {
            prior = rows[row + d];
            rows[row + d] = prior + countOneBits(mask);
        }
        ranks[r] = subgroupShuffle(prior, leader) + countOneBits(mask & ((1u << lane) - 1u));
        subgroupBarrier();
    }
    workgroupBarrier();

    // Exclusive prefixes over groups for each digit, then across digits.
    var sum = 0u;
    for (var w = 0u; w < 8u; w++) {
        let j = w * RADIX + i;
        let v = rows[j];
        rows[j] = sum;
        sum += v;
    }
    digit_off[i] = scan(sum, sg, lane).x;
    workgroupBarrier();
    for (var r = 0u; r < 8u; r++) {
        if (row + r * 32u + lane < m) {
            let d = (keys[r] >> info.shift) & 255u;
            let dst = (digit_off[d] + rows[row + d] + ranks[r]) & (BLOCK - 1u);
            block_keys[dst] = keys[r];
            block_values[dst] = vals[r];
        }
    }
    workgroupBarrier();
    for (var j = i; j < m; j += 256u) {
        let k = block_keys[j];
        let d = (k >> info.shift) & 255u;
        let dst = min(global_off[d] + j - digit_off[d], n - 1u);
        keys_out[dst] = k;
        values_out[dst] = block_values[j];
    }
}
