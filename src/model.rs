//! The win chance of the side batting, from a `State`.

use crate::{logistic::Logistic, state::State, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// One logistic model for setting a total and one for chasing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WinModel {
    pub setting: Logistic,
    pub chasing: Logistic,
}

impl WinModel {
    pub fn load(path: &Path) -> Result<WinModel> {
        Ok(serde_json::from_slice(&std::fs::read(path)?)?)
    }

    pub fn chance(&self, s: &State) -> f64 {
        if let Some(certain) = settled(s) {
            return certain;
        }
        match s.target {
            None => self.setting.predict(&smooth_features(s)),
            Some(_) => self.chasing.predict(&smooth_features(s)),
        }
    }
}

/// A chase that is already over needs no model.
fn settled(s: &State) -> Option<f64> {
    let need = s.need()?;
    if need == 0 {
        Some(1.0)
    } else if s.balls_left == 0 || s.wickets >= 10 {
        Some(if need == 1 { 0.5 } else { 0.0 })
    } else {
        None
    }
}

/// Features for the logistic models, shaped so the effect of each is close to a line.
pub fn smooth_features(s: &State) -> Vec<f64> {
    let left = s.balls_left as f64 / 120.0;
    let done = 1.0 - s.balls_left as f64 / s.balls_total.max(1) as f64;
    let lost = s.wickets as f64 / 10.0;
    match s.need() {
        None => {
            let ahead = (s.runs as f64 - s.par * done) / 20.0;
            vec![
                done,
                done * done,
                ahead,
                ahead * done,
                lost,
                lost * left,
                lost * lost,
                lost * lost * left,
                (s.par - 160.0) / 20.0,
            ]
        }
        Some(need) => {
            let (need, balls) = (need as f64, s.balls_left as f64);
            // Runs short of a par chasing rate, in units of how much luck is left.
            let short = (need - s.par / 120.0 * balls) / (balls + 1.0).sqrt();
            vec![
                short,
                short * left,
                (need / (balls + 1.0)).min(6.0),
                need / 100.0,
                left.sqrt(),
                left,
                lost,
                lost * left.sqrt(),
                lost * lost,
                lost * short,
            ]
        }
    }
}

/// Plain features for the trees, which find their own shapes.
pub fn plain_features(s: &State) -> Vec<f64> {
    let (balls, lost) = (s.balls_left as f64, s.wickets as f64);
    let done = 1.0 - balls / s.balls_total.max(1) as f64;
    match s.need() {
        None => vec![s.runs as f64, lost, balls, s.par, s.runs as f64 - s.par * done],
        Some(need) => {
            let need = need as f64;
            let rate = (need / (balls + 1.0)).min(6.0);
            vec![need, lost, balls, s.par, rate, need - s.par / 120.0 * balls]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chase(runs: u16, wickets: u16, balls_left: u16) -> State {
        State { runs, wickets, balls_left, balls_total: 120, target: Some(100), par: 160.0 }
    }

    #[test]
    fn finished_chases_are_certain() {
        assert_eq!(settled(&chase(100, 9, 0)), Some(1.0));
        assert_eq!(settled(&chase(90, 10, 40)), Some(0.0));
        assert_eq!(settled(&chase(90, 5, 0)), Some(0.0));
        assert_eq!(settled(&chase(99, 5, 0)), Some(0.5));
        assert_eq!(settled(&chase(90, 5, 3)), None);
    }

    /// The model file that ships with the project should behave like cricket.
    #[test]
    fn shipped_model_is_sensible() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("model/win.json");
        let m = WinModel::load(&path).expect("run `cargo run --release -- train` first");
        assert!(m.chance(&chase(60, 2, 60)) > m.chance(&chase(40, 2, 60)), "more runs help");
        assert!(m.chance(&chase(60, 2, 40)) > m.chance(&chase(60, 7, 40)), "wickets hurt");
        assert!(m.chance(&chase(60, 2, 40)) > m.chance(&chase(60, 2, 25)), "time helps");
        assert!(m.chance(&chase(96, 2, 12)) > 0.95);
        assert!(m.chance(&chase(50, 7, 12)) < 0.05);
    }
}
