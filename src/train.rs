//! Season split, model choice and scores.

use crate::{
    cricsheet::{Match, Outcome},
    logistic::{sigmoid, Logistic},
    metrics::{auc, brier, log_loss, loss_difference},
    model::{plain_features, smooth_features, WinModel},
    state::{innings_states, State},
    trees::Trees,
    Result,
};
use std::ops::RangeInclusive;

pub const TRAIN: RangeInclusive<u16> = 2008..=2021;
pub const TUNE: RangeInclusive<u16> = 2022..=2023;
pub const TEST: RangeInclusive<u16> = 2024..=2026;

const RIDGES: [f64; 4] = [1.0, 10.0, 100.0, 1000.0];
const MAX_ROUNDS: usize = 600;
const PATIENCE: usize = 40;

#[derive(Default)]
struct Samples {
    states: Vec<State>,
    won: Vec<f64>,
    game: Vec<usize>,
}

impl Samples {
    /// The situation before every ball, labelled with whether the side batting went on to win.
    fn collect(
        matches: &[Match],
        pars: &[f64],
        seasons: &RangeInclusive<u16>,
        innings: usize,
    ) -> Self {
        let mut out = Samples::default();
        for (game, (m, par)) in matches.iter().zip(pars).enumerate() {
            let Outcome::Won { by, .. } = m.outcome else { continue };
            if m.rain_adjusted || !seasons.contains(&m.season) || m.innings.len() < 2 {
                continue;
            }
            let states = innings_states(m, innings, *par);
            for s in &states[..states.len() - 1] {
                out.states.push(*s);
                out.won.push((by == innings) as u8 as f64);
                out.game.push(game);
            }
        }
        out
    }

    fn games(&self) -> usize {
        let mut games = self.game.clone();
        games.dedup();
        games.len()
    }

    fn smooth(&self) -> Vec<Vec<f64>> {
        self.states.iter().map(smooth_features).collect()
    }

    fn plain(&self) -> Vec<Vec<f64>> {
        self.states.iter().map(plain_features).collect()
    }
}

pub struct Trained {
    /// Has not seen the test seasons. Used for replays.
    pub replay: WinModel,
    /// Fitted on every season, for matches that are still to come.
    pub live: WinModel,
}

/// Trains both halves of both models. Prints the tuning scores, and the test scores if asked.
pub fn run(matches: &[Match], pars: &[f64], score_test: bool) -> Result<Trained> {
    let (setting, ridge_setting) = train_innings(matches, pars, 0, score_test)?;
    let (chasing, ridge_chasing) = train_innings(matches, pars, 1, score_test)?;
    let ridges = [ridge_setting, ridge_chasing];
    if score_test {
        walk_forward(matches, pars, ridges);
    }
    let last = matches.iter().map(|m| m.season).max().unwrap_or(*TEST.end());
    let fit = |innings: usize| fit_until(matches, pars, innings, ridges[innings], last);
    Ok(Trained {
        replay: WinModel { setting, chasing },
        live: WinModel { setting: fit(0), chasing: fit(1) },
    })
}

fn fit_until(matches: &[Match], pars: &[f64], innings: usize, ridge: f64, last: u16) -> Logistic {
    let s = Samples::collect(matches, pars, &(*TRAIN.start()..=last), innings);
    Logistic::fit(&s.smooth(), &s.won, ridge)
}

/// What refitting before each season is worth: every test season is scored by a model
/// that has seen all the seasons before it, and by the one that stopped in 2023.
fn walk_forward(matches: &[Match], pars: &[f64], ridges: [f64; 2]) {
    for (innings, ridge) in ridges.into_iter().enumerate() {
        println!("\n{} innings, refitted before each test season", ["First", "Second"][innings]);
        let (mut refitted, mut frozen, mut all) = (vec![], vec![], Samples::default());
        let stopped = fit_until(matches, pars, innings, ridge, *TUNE.end());
        for season in TEST {
            let model = fit_until(matches, pars, innings, ridge, season - 1);
            let test = Samples::collect(matches, pars, &(season..=season), innings);
            refitted.extend(predict_all(&model, &test.smooth()));
            frozen.extend(predict_all(&stopped, &test.smooth()));
            all.won.extend(test.won);
            all.game.extend(test.game);
        }
        print_row("stopped in 2023", &frozen, &all.won);
        print_row("refitted", &refitted, &all.won);
        let d = loss_difference(&refitted, &frozen, &all.won, &all.game);
        println!("  refitted - stopped log loss {:+.4} (95 % {:+.4} to {:+.4})", d.0, d.1, d.2);
        print_calibration(&refitted, &all.won);
    }
}

fn train_innings(
    matches: &[Match],
    pars: &[f64],
    innings: usize,
    score_test: bool,
) -> Result<(Logistic, f64)> {
    let train = Samples::collect(matches, pars, &TRAIN, innings);
    let tune = Samples::collect(matches, pars, &TUNE, innings);
    if train.won.is_empty() || tune.won.is_empty() {
        return Err("no training matches found".into());
    }
    println!("\n{} innings", ["First", "Second"][innings]);
    println!(
        "  train {} matches, {} balls; tune {} matches, {} balls",
        train.games(),
        train.won.len(),
        tune.games(),
        tune.won.len()
    );

    let (rows, tune_rows) = (train.smooth(), tune.smooth());
    let mut best = (f64::INFINITY, 0.0, Vec::new());
    for ridge in RIDGES {
        let p = predict_all(&Logistic::fit(&rows, &train.won, ridge), &tune_rows);
        let loss = log_loss(&p, &tune.won);
        if loss < best.0 {
            best = (loss, ridge, p);
        }
    }
    let (_, ridge, smooth) = best;
    let (rounds, trees) = tune_trees(&train, &tune);
    print_row("logistic", &smooth, &tune.won);
    print_row("boosted trees", &trees, &tune.won);
    println!("  ridge {ridge}, {rounds} rounds of trees");
    let (_, _, high) = print_difference(&trees, &smooth, &tune);
    if high < 0.0 {
        // The design calls for the trees here. Say so instead of shipping the weaker model.
        return Err("trees clearly beat the logistic model on the tuning seasons".into());
    }

    let both = Samples::collect(matches, pars, &(*TRAIN.start()..=*TUNE.end()), innings);
    let model = Logistic::fit(&both.smooth(), &both.won, ridge);
    if score_test {
        let test = Samples::collect(matches, pars, &TEST, innings);
        println!("  TEST {} matches, {} balls", test.games(), test.won.len());
        let p = predict_all(&model, &test.smooth());
        let boosted = Trees::fit(&both.plain(), &both.won, rounds, |_| true);
        let t: Vec<f64> = test.plain().iter().map(|r| boosted.predict(r)).collect();
        let average = both.won.iter().sum::<f64>() / both.won.len() as f64;
        print_row("logistic (used)", &p, &test.won);
        print_row("boosted trees", &t, &test.won);
        print_row("training average", &vec![average; p.len()], &test.won);
        print_difference(&t, &p, &test);
        print_calibration(&p, &test.won);
    }
    Ok((model, ridge))
}

/// Adds trees until the tuning loss stops improving. Returns the best count and its predictions.
fn tune_trees(train: &Samples, tune: &Samples) -> (usize, Vec<f64>) {
    let rows = tune.plain();
    let mut score = vec![0.0; rows.len()];
    let mut best = (f64::INFINITY, 0, Vec::new());
    let mut round = 0;
    Trees::fit(&train.plain(), &train.won, MAX_ROUNDS, |model| {
        round += 1;
        for (s, r) in score.iter_mut().zip(&rows) {
            *s += model.last_tree(r);
        }
        let p: Vec<f64> = score.iter().map(|s| sigmoid(model.base() + s)).collect();
        let loss = log_loss(&p, &tune.won);
        if loss < best.0 {
            best = (loss, round, p);
        }
        round - best.1 < PATIENCE
    });
    (best.1, best.2)
}

fn predict_all(m: &Logistic, rows: &[Vec<f64>]) -> Vec<f64> {
    rows.iter().map(|r| m.predict(r)).collect()
}

fn print_row(name: &str, p: &[f64], y: &[f64]) {
    println!(
        "  {name:<17} AUC {:.3}  log loss {:.3}  Brier {:.4}",
        auc(p, y),
        log_loss(p, y),
        brier(p, y)
    );
}

fn print_difference(trees: &[f64], logistic: &[f64], s: &Samples) -> (f64, f64, f64) {
    let d = loss_difference(trees, logistic, &s.won, &s.game);
    println!("  trees - logistic log loss {:+.4} (95 % {:+.4} to {:+.4})", d.0, d.1, d.2);
    d
}

fn print_calibration(p: &[f64], y: &[f64]) {
    println!("  predicted -> won (balls)");
    for bin in 0..10 {
        let inside: Vec<usize> =
            (0..p.len()).filter(|&i| ((p[i] * 10.0) as usize).min(9) == bin).collect();
        if inside.is_empty() {
            continue;
        }
        let mean =
            |v: &[f64]| 100.0 * inside.iter().map(|&i| v[i]).sum::<f64>() / inside.len() as f64;
        println!("    {:>5.1} % -> {:>5.1} % ({})", mean(p), mean(y), inside.len());
    }
}
