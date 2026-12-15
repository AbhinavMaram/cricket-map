//! Follows a match that is still being played.
//!
//! A thread asks a `Feed` for the match every few seconds and rebuilds the whole replay each time,
//! because scorers correct balls after the fact. The page polls `Live::respond`.

use crate::{
    cricsheet::{team_code, Match, Outcome},
    model::WinModel,
    replay, Result,
};
use serde_json::{json, Value};
use std::{
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Where a live match comes from. A data provider plugs in here.
pub trait Feed: Send {
    /// The match so far, or `None` if it has not been listed yet.
    /// `Match::outcome` must be `InProgress` until there is a result.
    /// Errors are printed, so they must not contain an API key.
    fn poll(&mut self) -> Result<Option<Match>>;
}

/// A finished match, let out one ball at a time.
pub struct Simulation {
    full: Match,
    every: Duration,
    started: Instant,
}

impl Simulation {
    pub fn new(full: Match, every: Duration) -> Simulation {
        Simulation { full, every, started: Instant::now() }
    }

    /// The match as a feed would give it after `n` deliveries.
    pub fn after(&self, n: usize) -> Match {
        let mut m = self.full.clone();
        if n >= m.innings.iter().map(|i| i.balls.len()).sum() {
            return m;
        }
        m.outcome = Outcome::InProgress;
        let first = m.innings[0].balls.len();
        if n <= first {
            m.innings.truncate(1);
            m.innings[0].balls.truncate(n);
        } else {
            m.innings[1].balls.truncate(n - first);
        }
        m
    }
}

impl Feed for Simulation {
    fn poll(&mut self) -> Result<Option<Match>> {
        let n = self.started.elapsed().as_secs_f64() / self.every.as_secs_f64();
        Ok(Some(self.after(n as usize)))
    }
}

pub struct Live {
    simulated: bool,
    state: Mutex<State>,
}

struct State {
    /// Goes up when the match changes. Starts at the clock, so a restarted server is never
    /// mistaken for the old one.
    version: u64,
    replay: Option<Value>,
    finished: bool,
    failing: bool,
    /// Not a match between IPL sides, so the model is out of its depth.
    unfamiliar: bool,
    /// When the feed last answered.
    answered: Option<Instant>,
}

impl Live {
    pub fn new(simulated: bool) -> Live {
        let clock =
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_millis() as u64);
        let state = State {
            version: clock,
            replay: None,
            finished: false,
            failing: false,
            unfamiliar: false,
            answered: None,
        };
        Live { simulated, state: Mutex::new(state) }
    }

    /// Polls until the match has a result. Failures keep the last good score and slow the polling.
    /// `par` gives the normal first-innings score for a match.
    pub fn follow(
        self: Arc<Live>,
        mut feed: impl Feed + 'static,
        every: Duration,
        par: impl Fn(&Match) -> f64 + Send + 'static,
        model: WinModel,
    ) {
        thread::spawn(move || {
            let mut wait = every;
            loop {
                let answer = feed.poll();
                wait = if answer.is_ok() { every } else { (wait * 2).min(Duration::from_secs(60)) };
                self.update(answer, &par, &model);
                if self.lock().finished {
                    break;
                }
                thread::sleep(wait);
            }
        });
    }

    pub fn update(
        &self,
        answer: Result<Option<Match>>,
        par: &dyn Fn(&Match) -> f64,
        model: &WinModel,
    ) {
        // Build before taking the lock, so the page never waits for it.
        let built = answer.map(|m| {
            m.map(|m| {
                let replay = serde_json::to_value(replay::build(&m, par(&m), model));
                (
                    replay.expect("a replay is plain data"),
                    m.outcome != Outcome::InProgress,
                    !is_ipl(&m),
                )
            })
        });
        let mut state = self.lock();
        match built {
            Ok(found) => {
                state.failing = false;
                state.answered = Some(Instant::now());
                if let Some((replay, finished, unfamiliar)) = found {
                    state.finished = finished;
                    state.unfamiliar = unfamiliar;
                    if state.replay.as_ref() != Some(&replay) {
                        state.replay = Some(replay);
                        state.version += 1;
                    }
                }
            }
            Err(e) => {
                if !state.failing {
                    eprintln!("The live feed failed, still trying: {e}");
                }
                state.failing = true;
            }
        }
    }

    /// The state for the page. The match itself is left out if the page already has `known`.
    pub fn respond(&self, known: Option<u64>) -> Value {
        let state = self.lock();
        let fresh = state.replay.as_ref().filter(|_| known != Some(state.version));
        json!({
            "on": true,
            "simulated": self.simulated,
            "version": state.version,
            "finished": state.finished,
            "failing": state.failing,
            "unfamiliar": state.unfamiliar,
            "age": state.answered.map(|t| t.elapsed().as_secs()),
            "replay": fresh,
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Whether both sides are ones the model has learned from.
pub fn is_ipl(m: &Match) -> bool {
    m.teams.iter().all(|name| team_code(name) != name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cricsheet::{Ball, Margin},
        state::tests::{ball, game},
    };
    use std::path::Path;

    fn model() -> WinModel {
        WinModel::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("model/win.json")).unwrap()
    }

    fn par(_: &Match) -> f64 {
        160.0
    }

    fn full() -> Match {
        let first: Vec<Ball> = (0..120).map(|n| ball(n / 6, 1)).collect();
        let second: Vec<Ball> = (0..120).map(|n| ball(n / 6, 0)).collect();
        game(first, second, Outcome::Won { by: 0, margin: Margin::Runs(120) })
    }

    fn balls(v: &Value) -> usize {
        v["replay"]["balls"].as_array().unwrap().len()
    }

    #[test]
    fn simulation_lets_out_one_ball_at_a_time() {
        let sim = Simulation::new(full(), Duration::from_secs(1));
        let sizes = |n| sim.after(n).innings.iter().map(|i| i.balls.len()).collect::<Vec<_>>();
        assert_eq!(sizes(0), [0]);
        assert_eq!(sizes(120), [120]);
        assert_eq!(sizes(121), [120, 1]);
        assert_eq!(sim.after(239).outcome, Outcome::InProgress);
        assert_eq!(sim.after(240).outcome, full().outcome);
    }

    #[test]
    fn live_rows_match_the_finished_replay() {
        let sim = Simulation::new(full(), Duration::from_secs(1));
        let whole = replay::build(&full(), 160.0, &model());
        for n in [0, 1, 60, 119, 120, 121, 200, 239] {
            let part = replay::build(&sim.after(n), 160.0, &model());
            assert_eq!(part.balls[..], whole.balls[..n], "after {n} balls");
            assert!(part.live && part.result.is_empty());
            // The target is only known once the first innings is over.
            assert_eq!(part.innings[1].target, (n >= 120).then_some(121));
        }
    }

    #[test]
    fn only_changes_are_sent_again() {
        let live = Live::new(true);
        let sim = Simulation::new(full(), Duration::from_secs(1));
        live.update(Ok(Some(sim.after(5))), &par, &model());
        let first = live.respond(None);
        assert_eq!(balls(&first), 5);
        let version = first["version"].as_u64();
        live.update(Ok(Some(sim.after(5))), &par, &model());
        assert!(live.respond(version)["replay"].is_null());

        // A corrected ball is a change even though the count is the same.
        let mut corrected = sim.after(5);
        corrected.innings[0].balls[2] = ball(0, 4);
        live.update(Ok(Some(corrected)), &par, &model());
        assert_eq!(live.respond(version)["replay"]["balls"][4]["runs"], 8);
    }

    #[test]
    fn a_failing_feed_keeps_the_last_score() {
        let live = Live::new(false);
        assert!(live.respond(None)["age"].is_null());
        let sim = Simulation::new(full(), Duration::from_secs(1));
        live.update(Ok(Some(sim.after(5))), &par, &model());
        live.update(Err("https://feed/?key=secret".into()), &par, &model());
        let shown = live.respond(None);
        assert_eq!((balls(&shown), &shown["failing"]), (5, &json!(true)));
        assert!(!shown.to_string().contains("secret"));
        live.update(Ok(Some(sim.after(240))), &par, &model());
        let shown = live.respond(None);
        assert_eq!((&shown["failing"], &shown["finished"]), (&json!(false), &json!(true)));
    }
}
