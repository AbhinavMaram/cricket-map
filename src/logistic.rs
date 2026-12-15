//! Ridge logistic regression, fitted with Newton's method.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Logistic {
    mean: Vec<f64>,
    scale: Vec<f64>,
    /// Intercept first.
    weights: Vec<f64>,
}

pub fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z).exp())
}

impl Logistic {
    pub fn fit(rows: &[Vec<f64>], labels: &[f64], ridge: f64) -> Logistic {
        let (n, k) = (rows.len() as f64, rows[0].len());
        let mean: Vec<f64> = (0..k).map(|j| rows.iter().map(|r| r[j]).sum::<f64>() / n).collect();
        let scale: Vec<f64> = (0..k)
            .map(|j| {
                let var = rows.iter().map(|r| (r[j] - mean[j]).powi(2)).sum::<f64>() / n;
                var.sqrt().max(1e-9)
            })
            .collect();
        let mut model = Logistic { mean, scale, weights: vec![0.0; k + 1] };
        let x: Vec<Vec<f64>> = rows.iter().map(|r| model.standardise(r)).collect();

        for _ in 0..50 {
            let mut gradient = vec![0.0; k + 1];
            let mut hessian = vec![vec![0.0; k + 1]; k + 1];
            for (row, y) in x.iter().zip(labels) {
                let p = sigmoid(dot(&model.weights, row));
                let w = p * (1.0 - p);
                for a in 0..=k {
                    gradient[a] += (y - p) * row[a];
                    for b in 0..=a {
                        hessian[a][b] += w * row[a] * row[b];
                    }
                }
            }
            for a in 0..=k {
                for b in 0..a {
                    hessian[b][a] = hessian[a][b];
                }
                // The intercept is not penalised.
                let penalty = if a == 0 { 1e-9 } else { ridge };
                gradient[a] -= penalty * model.weights[a];
                hessian[a][a] += penalty;
            }
            let step = solve(hessian, gradient);
            for (w, s) in model.weights.iter_mut().zip(&step) {
                *w += s;
            }
            if step.iter().all(|s| s.abs() < 1e-8) {
                break;
            }
        }
        model
    }

    pub fn predict(&self, row: &[f64]) -> f64 {
        sigmoid(dot(&self.weights, &self.standardise(row)))
    }

    fn standardise(&self, row: &[f64]) -> Vec<f64> {
        let scaled = row.iter().zip(&self.mean).zip(&self.scale).map(|((x, m), s)| (x - m) / s);
        std::iter::once(1.0).chain(scaled).collect()
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Gaussian elimination with partial pivoting.
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for col in 0..n {
        let pivot = (col..n).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs())).unwrap();
        a.swap(col, pivot);
        b.swap(col, pivot);
        let (upper, lower) = a.split_at_mut(col + 1);
        let pivot_row = &upper[col];
        for (offset, row) in lower.iter_mut().enumerate() {
            let factor = row[col] / pivot_row[col];
            for (x, p) in row[col..].iter_mut().zip(&pivot_row[col..]) {
                *x -= factor * p;
            }
            b[col + 1 + offset] -= factor * b[col];
        }
    }
    for row in (0..n).rev() {
        let known: f64 = (row + 1..n).map(|j| a[row][j] * b[j]).sum();
        b[row] = (b[row] - known) / a[row][row];
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_a_system_that_needs_pivoting() {
        let x = solve(vec![vec![0.0, 2.0], vec![3.0, 1.0]], vec![4.0, 5.0]);
        assert!((x[0] - 1.0).abs() < 1e-12 && (x[1] - 2.0).abs() < 1e-12);
    }

    #[test]
    fn recovers_group_rates() {
        // x = 1 wins 80 % of the time, x = 0 wins 20 %.
        let rows: Vec<Vec<f64>> = (0..1000).map(|i| vec![(i % 2) as f64]).collect();
        let wins = |i: usize| if i % 2 == 1 { i / 2 % 5 < 4 } else { i / 2 % 5 < 1 };
        let labels: Vec<f64> = (0..1000).map(|i| wins(i) as u8 as f64).collect();
        let m = Logistic::fit(&rows, &labels, 1e-6);
        assert!((m.predict(&[1.0]) - 0.8).abs() < 1e-6);
        assert!((m.predict(&[0.0]) - 0.2).abs() < 1e-6);
    }
}
