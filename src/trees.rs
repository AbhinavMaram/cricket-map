//! Gradient-boosted trees on binned features, for log loss.

use crate::logistic::sigmoid;

const BINS: usize = 64;
const DEPTH: usize = 4;
const MIN_LEAF: usize = 400;
const L2: f64 = 20.0;
const RATE: f64 = 0.05;

pub struct Trees {
    base: f64,
    trees: Vec<Node>,
}

enum Node {
    Leaf(f64),
    Split { feature: usize, at: f64, left: Box<Node>, right: Box<Node> },
}

impl Node {
    fn value(&self, row: &[f64]) -> f64 {
        match self {
            Node::Leaf(v) => *v,
            Node::Split { feature, at, left, right } => {
                if row[*feature] <= *at {
                    left.value(row)
                } else {
                    right.value(row)
                }
            }
        }
    }
}

struct Fit<'a> {
    edges: &'a [Vec<f64>],
    /// One column of bin numbers per feature.
    bins: &'a [Vec<u8>],
    gradient: &'a [f64],
    hessian: &'a [f64],
}

impl Trees {
    /// `progress` sees the model after every round; returning false stops the fit.
    pub fn fit(
        rows: &[Vec<f64>],
        labels: &[f64],
        rounds: usize,
        mut progress: impl FnMut(&Trees) -> bool,
    ) -> Trees {
        let edges: Vec<Vec<f64>> = (0..rows[0].len()).map(|j| bin_edges(rows, j)).collect();
        let bins: Vec<Vec<u8>> = edges
            .iter()
            .enumerate()
            .map(|(j, e)| rows.iter().map(|r| e.partition_point(|x| *x < r[j]) as u8).collect())
            .collect();
        let mean = labels.iter().sum::<f64>() / labels.len() as f64;
        let mut model = Trees { base: (mean / (1.0 - mean)).ln(), trees: vec![] };
        let mut score = vec![model.base; rows.len()];
        for _ in 0..rounds {
            let p: Vec<f64> = score.iter().map(|s| sigmoid(*s)).collect();
            let gradient: Vec<f64> = p.iter().zip(labels).map(|(p, y)| y - p).collect();
            let hessian: Vec<f64> = p.iter().map(|p| p * (1.0 - p)).collect();
            let fit = Fit { edges: &edges, bins: &bins, gradient: &gradient, hessian: &hessian };
            let tree = fit.grow((0..rows.len() as u32).collect(), DEPTH);
            for (s, row) in score.iter_mut().zip(rows) {
                *s += tree.value(row);
            }
            model.trees.push(tree);
            if !progress(&model) {
                break;
            }
        }
        model
    }

    pub fn last_tree(&self, row: &[f64]) -> f64 {
        self.trees.last().map_or(0.0, |t| t.value(row))
    }

    pub fn base(&self) -> f64 {
        self.base
    }

    pub fn predict(&self, row: &[f64]) -> f64 {
        sigmoid(self.base + self.trees.iter().map(|t| t.value(row)).sum::<f64>())
    }
}

/// Up to 63 cut points at even quantiles. A value equal to an edge falls left of it.
fn bin_edges(rows: &[Vec<f64>], feature: usize) -> Vec<f64> {
    let mut values: Vec<f64> = rows.iter().map(|r| r[feature]).collect();
    values.sort_by(f64::total_cmp);
    let mut edges: Vec<f64> = (1..BINS).map(|b| values[b * (values.len() - 1) / BINS]).collect();
    edges.dedup();
    edges
}

impl Fit<'_> {
    fn grow(&self, rows: Vec<u32>, depth: usize) -> Node {
        let g: f64 = rows.iter().map(|&i| self.gradient[i as usize]).sum();
        let h: f64 = rows.iter().map(|&i| self.hessian[i as usize]).sum();
        let gain = |g: f64, h: f64| g * g / (h + L2);
        let mut best = (1e-6, None);
        if depth > 0 {
            for (feature, bins) in self.bins.iter().enumerate() {
                let mut histogram = [(0.0, 0.0, 0usize); BINS];
                for &i in &rows {
                    let cell = &mut histogram[bins[i as usize] as usize];
                    cell.0 += self.gradient[i as usize];
                    cell.1 += self.hessian[i as usize];
                    cell.2 += 1;
                }
                let (mut lg, mut lh, mut ln) = (0.0, 0.0, 0);
                for (bin, cell) in histogram.iter().enumerate().take(self.edges[feature].len()) {
                    lg += cell.0;
                    lh += cell.1;
                    ln += cell.2;
                    if ln < MIN_LEAF || rows.len() - ln < MIN_LEAF {
                        continue;
                    }
                    let better = gain(lg, lh) + gain(g - lg, h - lh) - gain(g, h);
                    if better > best.0 {
                        best = (better, Some((feature, bin)));
                    }
                }
            }
        }
        let Some((feature, bin)) = best.1 else {
            return Node::Leaf(RATE * g / (h + L2));
        };
        let (left, right) =
            rows.into_iter().partition(|&i| self.bins[feature][i as usize] as usize <= bin);
        Node::Split {
            feature,
            at: self.edges[feature][bin],
            left: Box::new(self.grow(left, depth - 1)),
            right: Box::new(self.grow(right, depth - 1)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learns_an_interaction_a_straight_line_cannot() {
        let mut rows: Vec<Vec<f64>> =
            (0..8000).map(|i| vec![(i % 2) as f64, (i / 2 % 2) as f64]).collect();
        // Perfect symmetry would give the first split nothing to gain.
        rows.extend(vec![vec![1.0, 0.0]; 500]);
        let labels: Vec<f64> = rows.iter().map(|r| (r[0] != r[1]) as u8 as f64).collect();
        let m = Trees::fit(&rows, &labels, 200, |_| true);
        assert!(m.predict(&[1.0, 0.0]) > 0.9 && m.predict(&[0.0, 1.0]) > 0.9);
        assert!(m.predict(&[1.0, 1.0]) < 0.1 && m.predict(&[0.0, 0.0]) < 0.1);
    }
}
