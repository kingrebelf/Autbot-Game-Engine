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

/// The same for springs, but a strong member keeps more than a weak one: each gets at most `g * sqrt(k)`, and this is
/// every node's `g`. An axle hangs on its hub carrier by a few very stiff links and on its rim by dozens of spokes:
/// with even shares the links that hold the wheel straight would be no stiffer than a spoke.
pub fn spring_caps(n: usize, members: &[(usize, f64)], budget: impl Fn(usize) -> f64) -> Vec<f64> {
    let mut by: Vec<Vec<f64>> = vec![vec![]; n];
    for &(i, k) in members {
        if k > 0.0 {
            by[i].push(k);
        }
    }
    by.into_iter()
        .enumerate()
        .map(|(i, mut ks)| {
            let (mut left, mut roots) = (budget(i), ks.iter().map(|k| k.sqrt()).sum::<f64>());
            ks.sort_by(f64::total_cmp);
            for k in ks {
                let g = left / roots;
                if k.sqrt() > g {
                    return g;
                }
                left -= k;
                roots -= k.sqrt();
            }
            f64::INFINITY
        })
        .collect()
}

/// What a spring of `k` keeps under a node's `g` from `spring_caps`.
#[inline]
pub fn kept(k: f64, g: f64) -> f64 {
    if k > 0.0 { k.min(g * k.sqrt()) } else { k }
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
    #[test]
    fn strong_links_keep_more_than_spokes() {
        // an axle end: 32 spokes of 1 MN/m, six links of 8.5 MN/m to the hub carrier, a soft spring
        let ks: Vec<f64> = std::iter::repeat_n(1.0e6, 32).chain(std::iter::repeat_n(8.5e6, 6)).chain([4.0e4]).collect();
        let m: Vec<(usize, f64)> = ks.iter().map(|k| (0, *k)).collect();
        let g = spring_caps(1, &m, |_| 28.0e6)[0];
        let sum: f64 = ks.iter().map(|k| kept(*k, g)).sum();
        assert!((sum / 28.0e6 - 1.0).abs() < 1e-9, "it uses the whole budget: {sum}");
        assert!(kept(8.5e6, g) > 2.5 * kept(1.0e6, g) && kept(4.0e4, g) == 4.0e4);
        assert!(spring_caps(1, &m, |_| 1.0e9)[0].is_infinite());
    }
}
