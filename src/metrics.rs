//! Scores for predicted chances, and intervals that respect matches.

pub fn log_loss_one(p: f64, y: f64) -> f64 {
    let p = p.clamp(1e-6, 1.0 - 1e-6);
    -(y * p.ln() + (1.0 - y) * (1.0 - p).ln())
}

pub fn log_loss(p: &[f64], y: &[f64]) -> f64 {
    p.iter().zip(y).map(|(p, y)| log_loss_one(*p, *y)).sum::<f64>() / p.len() as f64
}

pub fn brier(p: &[f64], y: &[f64]) -> f64 {
    p.iter().zip(y).map(|(p, y)| (p - y).powi(2)).sum::<f64>() / p.len() as f64
}

/// Chance that a random winner is ranked above a random loser. Ties count half.
pub fn auc(p: &[f64], y: &[f64]) -> f64 {
    let mut order: Vec<usize> = (0..p.len()).collect();
    order.sort_by(|&a, &b| p[a].total_cmp(&p[b]));
    let positives = y.iter().sum::<f64>();
    let negatives = y.len() as f64 - positives;
    let (mut rank_sum, mut i) = (0.0, 0);
    while i < order.len() {
        let mut j = i;
        while j < order.len() && p[order[j]] == p[order[i]] {
            j += 1;
        }
        let rank = (i + j + 1) as f64 / 2.0;
        rank_sum += order[i..j].iter().map(|&k| y[k] * rank).sum::<f64>();
        i = j;
    }
    (rank_sum - positives * (positives + 1.0) / 2.0) / (positives * negatives)
}

/// Difference in log loss, `a - b`, with a 95 % interval.
/// Whole matches are resampled, because balls from one match share a result.
pub fn loss_difference(a: &[f64], b: &[f64], y: &[f64], game: &[usize]) -> (f64, f64, f64) {
    let mut per_match: Vec<(f64, f64)> = Vec::new();
    for i in 0..y.len() {
        if i == 0 || game[i] != game[i - 1] {
            per_match.push((0.0, 0.0));
        }
        let cell = per_match.last_mut().unwrap();
        cell.0 += log_loss_one(a[i], y[i]) - log_loss_one(b[i], y[i]);
        cell.1 += 1.0;
    }
    let mean = |pick: &mut dyn FnMut(usize) -> usize| {
        let (mut sum, mut n) = (0.0, 0.0);
        for i in 0..per_match.len() {
            let (s, c) = per_match[pick(i)];
            sum += s;
            n += c;
        }
        sum / n
    };
    // xorshift: a fixed seed keeps the report repeatable.
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = |_: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % per_match.len() as u64) as usize
    };
    let mut draws: Vec<f64> = (0..2000).map(|_| mean(&mut random)).collect();
    draws.sort_by(f64::total_cmp);
    (mean(&mut |i| i), draws[50], draws[1949])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auc_by_hand() {
        assert_eq!(auc(&[0.1, 0.4, 0.35, 0.8], &[0.0, 0.0, 1.0, 1.0]), 0.75);
        assert_eq!(auc(&[0.5; 4], &[0.0, 1.0, 0.0, 1.0]), 0.5);
    }

    #[test]
    fn a_coin_flip_costs_ln_2() {
        assert!((log_loss(&[0.5, 0.5], &[0.0, 1.0]) - 2f64.ln()).abs() < 1e-12);
        assert_eq!(brier(&[0.5, 0.5], &[0.0, 1.0]), 0.25);
    }

    #[test]
    fn identical_models_do_not_differ() {
        let p = [0.2, 0.7, 0.6];
        assert_eq!(loss_difference(&p, &p, &[0.0, 1.0, 1.0], &[0, 0, 1]), (0.0, 0.0, 0.0));
    }
}
