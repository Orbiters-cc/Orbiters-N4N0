//! The comparison before an approval: a commit-reveal between the approving device A and the pending device N, relayed by the
//! server, whose 6-digit code the person compares on both screens.
//!
//! 1. A picks a random `rA` (32 bytes) and sends `commit = SHA-256("orbiters-device-commit/2\0" ‖ A ‖ N ‖ rA)`.
//! 2. N, once it sees the commitment, picks a random `rN` and sends it.
//! 3. A, once it sees `rN`, sends `rA`; N checks that it opens the commitment.
//!
//! `code = SHA-256("orbiters-device-code/2\0" ‖ A ‖ N ‖ rA ‖ rN)[0..4]` (big-endian u32) mod 1 000 000.
//!
//! Why nobody can force a match: A is bound to `rA` before it sees `rN`; N chooses `rN` before it learns `rA` (the commitment
//! hides it). A server in the middle runs two comparisons, one with A (as a fake N) and one with N (as a fake A); in the one with
//! A it must send its `rN'` before A reveals `rA`, so the code A shows is uniform to it, whatever it does in the other: one chance
//! in a million per attempt, and a failed attempt is a mismatch the person sees. Both public keys are inside the code, so a key
//! substituted for either device changes it.

use crate::ids::DeviceId;
use sha2::{Digest, Sha256};

/// A's commitment to `reveal` for the pending device.
pub fn commitment(approver: &DeviceId, pending: &DeviceId, reveal: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"orbiters-device-commit/2\0");
    h.update(approver.as_bytes());
    h.update(pending.as_bytes());
    h.update(reveal);
    h.finalize().into()
}

/// The six digits both devices show.
pub fn code(approver: &DeviceId, pending: &DeviceId, reveal: &[u8; 32], nonce: &[u8; 32]) -> String {
    let mut h = Sha256::new();
    h.update(b"orbiters-device-code/2\0");
    h.update(approver.as_bytes());
    h.update(pending.as_bytes());
    h.update(reveal);
    h.update(nonce);
    let d = h.finalize();
    format!("{:06}", u32::from_be_bytes([d[0], d[1], d[2], d[3]]) % 1_000_000)
}

/// Where a comparison stands, as one of its two devices sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub pending: DeviceId,
    pub approver: DeviceId,
    /// The code to compare, once both values are known (and, on the pending side, the reveal opened the commitment).
    pub code: Option<String>,
    /// The approver's reveal did not open its commitment: do not approve.
    pub broken: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_depends_on_both_keys_and_both_values() {
        let (a, n, x) = (DeviceId::from_bytes([1; 32]), DeviceId::from_bytes([2; 32]), DeviceId::from_bytes([3; 32]));
        let (ra, rn) = ([5u8; 32], [6u8; 32]);
        let c = code(&a, &n, &ra, &rn);
        assert_eq!(c.len(), 6);
        assert_eq!(c, code(&a, &n, &ra, &rn));
        for other in [code(&x, &n, &ra, &rn), code(&a, &x, &ra, &rn), code(&a, &n, &[7; 32], &rn), code(&a, &n, &ra, &[7; 32])] {
            assert_ne!(other, c);
        }
        assert_ne!(commitment(&a, &n, &ra), commitment(&a, &n, &rn));
        assert_ne!(commitment(&a, &n, &ra), commitment(&a, &x, &ra));
    }
}
