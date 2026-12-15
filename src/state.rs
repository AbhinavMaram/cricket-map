//! The match situation around each ball. This is all the win-chance model sees.

use crate::cricsheet::{Ball, Match};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    pub runs: u16,
    pub wickets: u16,
    pub balls_left: u16,
    pub balls_total: u16,
    /// Only set for the side chasing.
    pub target: Option<u16>,
    /// Average recent first-innings score, known before the match.
    pub par: f64,
}

impl State {
    pub fn start(m: &Match, innings: usize, par: f64) -> State {
        let full = m.overs * 6;
        let (target, balls) = if innings == 0 {
            (None, full)
        } else {
            let first: u16 = m.innings.iter().take(1).flat_map(|i| &i.balls).map(|b| b.total).sum();
            match m.innings.get(1).and_then(|i| i.target) {
                Some(t) => (Some(t.runs), t.balls),
                None => (Some(first + 1), full),
            }
        };
        State { runs: 0, wickets: 0, balls_left: balls, balls_total: balls, target, par }
    }

    /// `legal_in_over` counts this ball too, if it was legal.
    pub fn after(self, ball: &Ball, legal_in_over: u16) -> State {
        // Counting within the over copes with umpires who allowed five or seven balls.
        let used = ball.over * 6 + legal_in_over.min(6);
        State {
            runs: self.runs + ball.total,
            wickets: self.wickets + ball.wickets.iter().filter(|w| w.counts()).count() as u16,
            balls_left: self.balls_total.saturating_sub(used),
            ..self
        }
    }

    pub fn need(&self) -> Option<u16> {
        self.target.map(|t| t.saturating_sub(self.runs))
    }
}

/// `n + 1` states for an innings of `n` balls: before the first, then after each.
pub fn innings_states(m: &Match, innings: usize, par: f64) -> Vec<State> {
    let mut states = vec![State::start(m, innings, par)];
    let (mut over, mut legal) = (u16::MAX, 0);
    for ball in &m.innings[innings].balls {
        if ball.over != over {
            (over, legal) = (ball.over, 0);
        }
        legal += ball.is_legal() as u16;
        states.push(states[states.len() - 1].after(ball, legal));
    }
    states
}

const PAR_MATCHES: usize = 60;
const PAR_AT_START: f64 = 160.0;

/// First-innings totals by date, to work out what a normal score is on any day.
pub struct Pars(Vec<(String, f64)>);

impl Pars {
    /// `matches` must be sorted by date.
    pub fn new(matches: &[Match]) -> Pars {
        let whole = matches.iter().filter(|m| !m.rain_adjusted && m.innings.len() == 2);
        let total = |m: &Match| m.innings[0].balls.iter().map(|b| b.total).sum::<u16>() as f64;
        Pars(whole.map(|m| (m.date.clone(), total(m))).collect())
    }

    /// The average of the last 60 first innings before `date`.
    pub fn before(&self, date: &str) -> f64 {
        let earlier = self.0.partition_point(|(d, _)| d.as_str() < date);
        let recent = &self.0[earlier.saturating_sub(PAR_MATCHES)..earlier];
        if recent.len() < 10 {
            PAR_AT_START
        } else {
            recent.iter().map(|t| t.1).sum::<f64>() / recent.len() as f64
        }
    }
}

/// The par score for each match. `matches` must be sorted by date.
pub fn par_scores(matches: &[Match]) -> Vec<f64> {
    let pars = Pars::new(matches);
    matches.iter().map(|m| pars.before(&m.date)).collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::cricsheet::*;

    pub fn ball(over: u16, runs: u16) -> Ball {
        Ball {
            over,
            batter: "A".into(),
            non_striker: "B".into(),
            bowler: "X".into(),
            off_bat: runs,
            total: runs,
            extras: Extras::default(),
            wickets: vec![],
        }
    }

    pub fn wicket(kind: &str) -> Wicket {
        Wicket { kind: kind.into(), player_out: "A".into(), fielders: vec![] }
    }

    pub fn game(first: Vec<Ball>, second: Vec<Ball>, outcome: Outcome) -> Match {
        Match {
            id: "1".into(),
            date: "2024-04-15".into(),
            season: 2024,
            venue: String::new(),
            stage: String::new(),
            teams: ["One".into(), "Two".into()],
            codes: ["ONE".into(), "TWO".into()],
            toss: String::new(),
            outcome,
            rain_adjusted: false,
            overs: 20,
            innings: vec![
                Innings { balls: first, target: None },
                Innings { balls: second, target: None },
            ],
        }
    }

    #[test]
    fn extras_do_not_use_up_balls() {
        let mut wide = ball(0, 0);
        wide.extras.wides = 1;
        wide.total = 1;
        let m = game(vec![wide, ball(0, 4)], vec![], Outcome::NoResult);
        let s = innings_states(&m, 0, 160.0);
        assert_eq!((s[1].runs, s[1].balls_left), (1, 120));
        assert_eq!((s[2].runs, s[2].balls_left), (5, 119));
    }

    #[test]
    fn retired_hurt_is_not_a_wicket() {
        let mut hurt = ball(0, 0);
        hurt.wickets.push(wicket("retired hurt"));
        let mut out = ball(0, 0);
        out.wickets.push(wicket("run out"));
        let m = game(vec![hurt, out], vec![], Outcome::NoResult);
        let s = innings_states(&m, 0, 160.0);
        assert_eq!((s[1].wickets, s[2].wickets), (0, 1));
    }

    #[test]
    fn miscounted_overs_do_not_drift() {
        // Five balls in the first over, seven in the second.
        let mut balls = vec![ball(0, 0); 5];
        balls.extend(vec![ball(1, 0); 7]);
        balls.push(ball(2, 0));
        let m = game(balls, vec![], Outcome::NoResult);
        let s = innings_states(&m, 0, 160.0);
        assert_eq!(s[6].balls_left, 113);
        assert_eq!(s[12].balls_left, 108);
        assert_eq!(s[13].balls_left, 107);
    }

    #[test]
    fn chase_uses_the_given_target_or_first_innings_plus_one() {
        let mut m = game(vec![ball(0, 6)], vec![ball(0, 4)], Outcome::NoResult);
        assert_eq!(innings_states(&m, 1, 160.0)[1].need(), Some(3));
        m.innings[1].target = Some(Target { runs: 5, balls: 30 });
        let s = innings_states(&m, 1, 160.0)[1];
        assert_eq!((s.need(), s.balls_left), (Some(1), 29));
    }

    #[test]
    fn par_ignores_matches_on_the_same_day() {
        let mut matches = Vec::new();
        for day in 1..=12 {
            let mut m = game(vec![ball(0, 6)], vec![ball(0, 0)], Outcome::NoResult);
            m.date = format!("2024-04-{day:02}");
            matches.push(m);
        }
        matches[11].date = matches[10].date.clone();
        let pars = par_scores(&matches);
        assert_eq!(pars[9], 160.0);
        assert_eq!((pars[10], pars[11]), (6.0, 6.0));
    }
}
