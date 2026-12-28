//! Blocks of BC7, the way Unity keeps its best small pictures: 16 bytes for 4 by 4 pixels, in one of eight layouts. A block has up
//! to three pairs of colours, each pixel belongs to one pair and says how far it lies between the two.

/// How a layout spends its bits: pairs of colours, then bits for the split, the turn of channels, the choice of steps, a colour,
/// an alpha, a last bit of each end (1) or of each pair (2), the steps, and the second steps.
const MODES: [[u32; 9]; 8] = [
    [3, 4, 0, 0, 4, 0, 1, 3, 0],
    [2, 6, 0, 0, 6, 0, 2, 3, 0],
    [3, 6, 0, 0, 5, 0, 0, 2, 0],
    [2, 6, 0, 0, 7, 0, 1, 2, 0],
    [1, 0, 2, 1, 5, 6, 0, 2, 3],
    [1, 0, 2, 0, 7, 8, 0, 2, 2],
    [1, 0, 0, 0, 7, 7, 1, 4, 0],
    [2, 6, 0, 0, 5, 5, 1, 2, 0],
];
/// Which pixels are of the second pair, one bit each.
#[rustfmt::skip]
const TWO: [u16; 64] = [
    0xcccc, 0x8888, 0xeeee, 0xecc8, 0xc880, 0xfeec, 0xfec8, 0xec80, 0xc800, 0xffec, 0xfe80, 0xe800, 0xffe8, 0xff00, 0xfff0, 0xf000,
    0xf710, 0x008e, 0x7100, 0x08ce, 0x008c, 0x7310, 0x3100, 0x8cce, 0x088c, 0x3110, 0x6666, 0x366c, 0x17e8, 0x0ff0, 0x718e, 0x399c,
    0xaaaa, 0xf0f0, 0x5a5a, 0x33cc, 0x3c3c, 0x55aa, 0x9696, 0xa55a, 0x73ce, 0x13c8, 0x324c, 0x3bdc, 0x6996, 0xc33c, 0x9966, 0x0660,
    0x0272, 0x04e4, 0x4e40, 0x2720, 0xc936, 0x936c, 0x39c6, 0x639c, 0x9336, 0x9cc6, 0x817e, 0xe718, 0xccf0, 0x0fcc, 0x7744, 0xee22,
];
/// Which of three pairs each pixel is of, two bits each.
#[rustfmt::skip]
const THREE: [u32; 64] = [
    0xaa685050, 0x6a5a5040, 0x5a5a4200, 0x5450a0a8, 0xa5a50000, 0xa0a05050, 0x5555a0a0, 0x5a5a5050,
    0xaa550000, 0xaa555500, 0xaaaa5500, 0x90909090, 0x94949494, 0xa4a4a4a4, 0xa9a59450, 0x2a0a4250,
    0xa5945040, 0x0a425054, 0xa5a5a500, 0x55a0a0a0, 0xa8a85454, 0x6a6a4040, 0xa4a45000, 0x1a1a0500,
    0x0050a4a4, 0xaaa59090, 0x14696914, 0x69691400, 0xa08585a0, 0xaa821414, 0x50a4a450, 0x6a5a0200,
    0xa9a58000, 0x5090a0a8, 0xa8a09050, 0x24242424, 0x00aa5500, 0x24924924, 0x24499224, 0x50a50a50,
    0x500aa550, 0xaaaa4444, 0x66660000, 0xa5a0a5a0, 0x50a050a0, 0x69286928, 0x44aaaa44, 0x66666600,
    0xaa444444, 0x54a854a8, 0x95809580, 0x96969600, 0xa85454a8, 0x80959580, 0xaa141414, 0x96960000,
    0xaaaa1414, 0xa05050a0, 0xa0a5a5a0, 0x96000000, 0x40804080, 0xa9a8a9a8, 0xaaaaaa44, 0x2a4a5254,
];
/// The pixel of each further pair whose step is a bit shorter: of the second of two, the second of three and the third.
#[rustfmt::skip]
const SHORT: [[u8; 64]; 3] = [
    [15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 2, 8, 2, 2, 8, 8, 15, 2, 8, 2, 2, 8, 8, 2, 2,
     15, 15, 6, 8, 2, 8, 15, 15, 2, 8, 2, 2, 2, 15, 15, 6, 6, 2, 6, 8, 15, 15, 2, 2, 15, 15, 15, 15, 15, 2, 2, 15],
    [3, 3, 15, 15, 8, 3, 15, 15, 8, 8, 6, 6, 6, 5, 3, 3, 3, 3, 8, 15, 3, 3, 6, 10, 5, 8, 8, 6, 8, 5, 15, 15,
     8, 15, 3, 5, 6, 10, 8, 15, 15, 3, 15, 5, 15, 15, 15, 15, 3, 15, 5, 5, 5, 8, 5, 10, 5, 10, 8, 13, 15, 12, 3, 3],
    [15, 8, 8, 3, 15, 15, 3, 8, 15, 15, 15, 15, 15, 15, 15, 8, 15, 8, 15, 3, 15, 8, 15, 8, 3, 15, 6, 10, 15, 15, 10, 8,
     15, 3, 15, 10, 10, 8, 9, 10, 6, 15, 8, 15, 3, 6, 6, 8, 15, 3, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 3, 15, 15, 8],
];

/// How far step `i` of `bits` bits lies between the two ends, of 64.
fn step(bits: u32, i: u32) -> u32 {
    let last = (1 << bits) - 1;
    (i * 64 + last / 2) / last
}

/// The 16 pixels of a block, row by row.
pub(super) fn block(b: &[u8; 16]) -> [[u8; 4]; 16] {
    let mut bits = u128::from_le_bytes(*b);
    let mode = bits.trailing_zeros() as usize;
    let Some(&[pairs, split, turn, choice, colour, alpha, last, steps, second]) = MODES.get(mode) else { return [[0; 4]; 16] };
    let mut take = |n: u32| {
        let v = (bits & ((1 << n) - 1)) as u32;
        bits >>= n;
        v
    };
    take(mode as u32 + 1);
    let (split, turn, choice) = (take(split) as usize, take(turn) as usize, take(choice) == 1);
    let ends = pairs as usize * 2;
    let mut end = [[255u32; 4]; 6];
    for channel in 0..4 {
        for e in end[..ends].iter_mut().filter(|_| channel < 3 || alpha > 0) {
            e[channel] = take(if channel < 3 { colour } else { alpha });
        }
    }
    let mut low = [0; 6];
    for i in 0..ends {
        low[i] = match last {
            1 => take(1),
            2 if i % 2 == 0 => take(1),
            2 => low[i - 1],
            _ => 0,
        };
    }
    for (e, low) in end[..ends].iter_mut().zip(low) {
        for (channel, v) in e.iter_mut().enumerate() {
            let n = if channel < 3 { colour } else { alpha };
            if n == 0 {
                continue;
            }
            let (whole, n) = if last > 0 { (*v << 1 | low, n + 1) } else { (*v, n) };
            let whole = whole << (8 - n);
            *v = whole | whole >> n;
        }
    }
    let pair = |i: usize| match pairs {
        2 => usize::from(TWO[split] >> i & 1),
        3 => (THREE[split] >> (2 * i) & 3) as usize,
        _ => 0,
    };
    let also = match pairs {
        2 => [SHORT[0][split]; 2],
        3 => [SHORT[1][split], SHORT[2][split]],
        _ => [0; 2],
    };
    let short = |i: usize| i == 0 || also.contains(&(i as u8));
    let first: [u32; 16] = std::array::from_fn(|i| step(steps, take(steps - u32::from(short(i)))));
    let other = if second > 0 { std::array::from_fn(|i| step(second, take(second - u32::from(i == 0)))) } else { first };
    let (colours, alphas) = if choice { (other, first) } else { (first, other) };
    std::array::from_fn(|i| {
        let (a, b) = (end[pair(i) * 2], end[pair(i) * 2 + 1]);
        let mut p: [u8; 4] = std::array::from_fn(|channel| {
            let w = if channel < 3 { colours[i] } else { alphas[i] };
            (((64 - w) * a[channel] + w * b[channel] + 32) >> 6) as u8
        });
        if turn > 0 {
            p.swap(turn - 1, 3);
        }
        p
    })
}

#[cfg(test)]
mod tests {
    /// One block of each layout with three of its pixels, as another program (Pillow 13) reads them; it agreed on 65,536 more.
    #[test]
    fn each_layout_of_a_block_is_read() {
        for (block, pixels) in [
            (0xb5769fa0f1483f95a90d9df2f130d60f_u128, [0x7cb39bff_u32, 0xd46292ff, 0x42a5d6ff]),
            (0xce04bd93f50ae69514da8c659ce2b10c, [0x61c44fff, 0x61c44fff, 0x10d554ff]),
            (0xccdaebf990d19838b0d7ec0b3e97818e, [0x7033d9ff, 0xd92beaff, 0x31525dff]),
            (0xc896c4dbadbe172296d5234a42b24c6b, [0x4bf5cbff, 0xc47ad4ff, 0x73cdceff]),
            (0xb0e6ed24ec636a8ac0a1271e58662792, [0x3ca05650, 0x3c5f9e71, 0x9a886f5c]),
            (0x20aaf84e58056d8f2fa8edd094ba97ae, [0x837b88db, 0x837b88e3, 0x837b88e0]),
            (0xc015442ee2db611a91bfe39469733a92, [0x56e4f860, 0x48baf555, 0x3786f146]),
            (0x80d58fa3c55018300372555fd235f118, [0xff8e04e7, 0xd96212b6, 0xff8e04e7]),
        ] {
            let read = super::block(&block.to_be_bytes());
            assert_eq!([0, 6, 15].map(|i| u32::from_be_bytes(read[i])), pixels, "{block:032x}");
        }
        assert_eq!(super::block(&[0; 16]), [[0; 4]; 16]);
    }
}
