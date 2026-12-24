//! Shrinks a failing sequence by replacing whole units with `NOP`s.

use crate::structured::Unit;

const NOP: u32 = 0xd503_201f;

/// `units` with as many as possible turned into `NOP`s while `fails` stays
/// true. Lengths do not change, so every branch keeps its target.
///
/// `fails(units)` must be true on entry.
pub fn minimise(units: &[Unit], mut fails: impl FnMut(&[Unit]) -> bool) -> Vec<Unit> {
    let mut best = units.to_vec();
    let mut changed = true;
    // Again after any change: one unit can stop mattering once another is gone.
    while changed {
        changed = false;
        for i in 0..best.len() {
            if best[i].iter().all(|&w| w == NOP) {
                continue;
            }
            let mut candidate = best.clone();
            candidate[i].fill(NOP);
            if fails(&candidate) {
                best = candidate;
                changed = true;
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimise_keeps_only_the_culprit() {
        let units = vec![vec![1, 2], vec![3], vec![4, 0xdead, 5], vec![6], vec![7, 8]];
        let out = minimise(&units, |u| u.concat().contains(&0xdead));
        let nop = 0xd503_201f;
        assert_eq!(
            out,
            [vec![nop, nop], vec![nop], vec![4, 0xdead, 5], vec![nop], vec![nop, nop]]
        );
    }

    #[test]
    fn minimise_repeats_until_no_unit_can_go() {
        // Unit 0 is needed only while unit 1 is there.
        let units = vec![vec![1], vec![2], vec![3]];
        let out = minimise(&units, |u| {
            let w = u.concat();
            w.contains(&3) && (w.contains(&1) || !w.contains(&2))
        });
        let nop = 0xd503_201f;
        assert_eq!(out, [vec![nop], vec![nop], vec![3]]);
    }
}
