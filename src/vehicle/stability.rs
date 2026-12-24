//! What an explicit step can carry: a node whose springs (or dampers) are too stiff for its mass at the step
//! rate blows up. Each node has a budget of stiffness; when its members ask for more, the stiffest are capped
//! until the sum fits. The soft ones (suspension springs, dampers, anti-roll bars) keep exactly what the mod
//! gave them: a strut bolted to a light, stiffly braced hub node must not go soft because of the bracing.

/// The cap `c` of every node so that the sum of `min(k, c)` over its members stays inside `budget[i]`
/// (infinite where they fit as they are). `members`: (node, stiffness).
pub fn caps(n: usize, members: &[(usize, f64)], budget: impl Fn(usize) -> f64) -> Vec<f64> {
    let mut by: Vec<Vec<f64>> = vec![vec![]; n];
    for &(i, k) in members {
        if k > 0.0 {
            by[i].push(k);
        }
    }
    by.into_iter()
        .enumerate()
        .map(|(i, mut ks)| {
            let b = budget(i);
            if ks.iter().sum::<f64>() <= b {
                return f64::INFINITY;
            }
            // from the softest up: each takes what it asks or an even share of what is left
            ks.sort_by(f64::total_cmp);
            let (mut left, n) = (b, ks.len());
            for (j, k) in ks.iter().enumerate() {
                let share = left / (n - j) as f64;
                if *k > share {
                    return share;
                }
                left -= k;
            }
            f64::INFINITY
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_members_keep_their_stiffness() {
        // a suspension spring and four braces of 5 MN/m on a node that can carry 2 MN/m
        let m: Vec<(usize, f64)> = [40_000.0, 5.0e6, 5.0e6, 5.0e6, 5.0e6].iter().map(|k| (0, *k)).chain([(1, 9.0e5)]).collect();
        let c = caps(2, &m, |_| 2.0e6);
        assert!(c[0] > 40_000.0 && (40_000.0 + 4.0 * c[0] - 2.0e6).abs() < 1.0, "{c:?}");
        assert!(c[1].is_infinite());
        // equal members share alike
        let c = caps(1, &[(0, 3.0), (0, 3.0), (0, 3.0)], |_| 3.0);
        assert!((c[0] - 1.0).abs() < 1e-12);
    }
}
