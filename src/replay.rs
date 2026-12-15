//! Everything the page shows, one row per ball. A row never depends on a later ball.

use crate::{
    cricsheet::{Ball, Margin, Match, Outcome, Wicket},
    model::WinModel,
    state::{innings_states, State},
};
use serde::Serialize;
use std::collections::HashMap;

/// Deliveries that momentum looks back over: three overs.
pub const MOMENTUM_BALLS: usize = 18;

#[derive(Debug, Serialize)]
pub struct Replay {
    pub id: String,
    pub date: String,
    pub venue: String,
    pub stage: String,
    pub toss: String,
    /// The side batting first, then the side chasing.
    pub teams: [Team; 2],
    /// The page shows this only once the last ball is reached.
    pub result: String,
    pub rain_adjusted: bool,
    /// Still being played.
    pub live: bool,
    /// Win chance of the side batting first, before a ball is bowled.
    pub start: f64,
    pub innings: Vec<InningsInfo>,
    pub balls: Vec<Row>,
}

#[derive(Debug, Serialize)]
pub struct Team {
    pub name: String,
    pub code: String,
}

#[derive(Debug, Serialize)]
pub struct InningsInfo {
    pub target: Option<u16>,
    pub balls: u16,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Row {
    pub innings: usize,
    pub over: u16,
    /// What the ball map prints: "4", "W", "wd".
    pub mark: String,
    pub text: String,
    pub batter: String,
    pub non_striker: String,
    pub bowler: String,
    pub total: u16,
    pub wicket: bool,
    /// 4 or 6 off the bat, else 0.
    pub boundary: u16,
    pub runs: u16,
    pub wickets: u16,
    pub balls_left: u16,
    /// Win chance of the side batting first.
    pub chance: f64,
    /// Change in the batting side's win chance.
    pub impact: f64,
    /// Net change over the last three overs, for the side batting first.
    pub momentum: f64,
    pub striker_line: Batting,
    pub partner_line: Batting,
    pub bowler_line: Bowling,
    /// This batter against this bowler.
    pub matchup: Batting,
    pub stand: Stand,
    /// Set when someone is out (or retires): their name and final line.
    pub out: Vec<(String, Batting)>,
}

/// Running figures after this ball.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Batting {
    pub runs: u16,
    pub balls: u16,
    pub fours: u16,
    pub sixes: u16,
    pub out: Option<String>,
    pub impact: f64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Bowling {
    pub runs: u16,
    pub balls: u16,
    pub wickets: u16,
    pub dots: u16,
    pub impact: f64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Stand {
    pub runs: u16,
    pub balls: u16,
}

impl Batting {
    fn add(&mut self, b: &Ball, impact: f64) {
        self.runs += b.off_bat;
        self.balls += b.is_faced() as u16;
        self.fours += (b.off_bat == 4) as u16;
        self.sixes += (b.off_bat == 6) as u16;
        self.impact += impact;
    }
}

impl Bowling {
    fn add(&mut self, b: &Ball, impact: f64) {
        self.runs += b.charged_to_bowler();
        self.balls += b.is_legal() as u16;
        self.dots += (b.is_legal() && b.charged_to_bowler() == 0) as u16;
        self.impact -= impact;
    }
}

/// Win chance of the side batting first: before the innings, then after each ball.
fn chances(m: &Match, innings: usize, states: &[State], par: f64, model: &WinModel) -> Vec<f64> {
    let mut chances: Vec<f64> = states
        .iter()
        .map(|s| if innings == 0 { model.chance(s) } else { 1.0 - model.chance(s) })
        .collect();
    let last = chances.len() - 1;
    if last == 0 {
        return chances;
    }
    if innings == 0 && chase_is_set(m, &states[last]) {
        // The first innings ends where the chase begins.
        chances[last] = 1.0 - model.chance(&State::start(m, 1, par));
    }
    if innings == 1 {
        // Rain can end a chase early, so the result settles the last ball.
        match m.outcome {
            Outcome::Won { by, .. } => chances[last] = (by == 0) as u8 as f64,
            Outcome::Tie { .. } => chances[last] = 0.5,
            Outcome::NoResult | Outcome::InProgress => {}
        }
    }
    chances
}

/// Whether the first innings is over, so that there is a target.
fn chase_is_set(m: &Match, last: &State) -> bool {
    let closed = last.balls_left == 0 || last.wickets >= 10;
    m.innings.len() == 2 || (m.outcome == Outcome::InProgress && closed)
}

pub fn build(m: &Match, par: f64, model: &WinModel) -> Replay {
    let mut rows: Vec<Row> = Vec::new();
    let start = model.chance(&State::start(m, 0, par));
    let live = m.outcome == Outcome::InProgress;
    let mut target_known = m.innings.len() == 2;
    for (i, innings) in m.innings.iter().enumerate() {
        let states = innings_states(m, i, par);
        let chances = chances(m, i, &states, par, model);
        target_known |= chase_is_set(m, &states[states.len() - 1]);
        let mut batting: HashMap<&str, Batting> = HashMap::new();
        let mut bowling: HashMap<&str, Bowling> = HashMap::new();
        let mut matchups: HashMap<(&str, &str), Batting> = HashMap::new();
        let mut stand = Stand::default();
        for (n, b) in innings.balls.iter().enumerate() {
            let (state, chance) = (states[n + 1], chances[n + 1]);
            let change = chance - chances[n];
            let impact = if i == 0 { change } else { -change };

            // Whoever is in the middle is not out, even if they retired hurt earlier.
            batting.entry(b.non_striker.as_str()).or_default().out = None;
            let striker = batting.entry(b.batter.as_str()).or_default();
            striker.out = None;
            striker.add(b, impact);
            let matchup = matchups.entry((b.batter.as_str(), b.bowler.as_str())).or_default();
            matchup.add(b, impact);
            let bowler = bowling.entry(b.bowler.as_str()).or_default();
            bowler.add(b, impact);
            stand.runs += b.total;
            stand.balls += b.is_legal() as u16;

            let mut out = Vec::new();
            for w in &b.wickets {
                let how = how_out(w, &b.bowler);
                if w.credited_to_bowler() {
                    bowler.wickets += 1;
                    matchup.out = Some(how.clone());
                }
                let line = batting.entry(w.player_out.as_str()).or_default();
                line.out = Some(how);
                out.push((w.player_out.clone(), line.clone()));
            }

            let wicket = b.wickets.iter().any(Wicket::counts);
            let before = match (rows.len() + 1).checked_sub(MOMENTUM_BALLS) {
                None | Some(0) => start,
                Some(back) => rows[back - 1].chance,
            };
            rows.push(Row {
                innings: i,
                over: b.over,
                mark: mark(b),
                text: describe(b),
                batter: b.batter.clone(),
                non_striker: b.non_striker.clone(),
                bowler: b.bowler.clone(),
                total: b.total,
                wicket,
                boundary: if matches!(b.off_bat, 4 | 6) { b.off_bat } else { 0 },
                runs: state.runs,
                wickets: state.wickets,
                balls_left: state.balls_left,
                chance,
                impact,
                momentum: chance - before,
                striker_line: batting[b.batter.as_str()].clone(),
                partner_line: batting[b.non_striker.as_str()].clone(),
                bowler_line: bowler.clone(),
                matchup: matchup.clone(),
                stand: stand.clone(),
                out,
            });
            if !b.wickets.is_empty() {
                stand = Stand::default();
            }
        }
    }
    Replay {
        id: m.id.clone(),
        date: m.date.clone(),
        venue: m.venue.clone(),
        stage: m.stage.clone(),
        toss: m.toss.clone(),
        teams: [0, 1].map(|i| Team { name: m.teams[i].clone(), code: m.codes[i].clone() }),
        result: result_text(m),
        rain_adjusted: m.rain_adjusted,
        live,
        start,
        // A live match always has a chase to come, even before its target is known.
        innings: (0..if live { 2 } else { m.innings.len() })
            .map(|i| State::start(m, i, par))
            .map(|s| InningsInfo {
                target: s.target.filter(|_| target_known),
                balls: s.balls_total,
            })
            .collect(),
        balls: rows,
    }
}

pub fn result_text(m: &Match) -> String {
    let code = |i: usize| &m.codes[i];
    let plural = |n: u16, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    let text = match &m.outcome {
        Outcome::Won { by, margin } => match margin {
            Margin::Runs(n) => format!("{} won by {}", code(*by), plural(*n, "run")),
            Margin::Wickets(n) => format!("{} won by {}", code(*by), plural(*n, "wicket")),
            Margin::Unknown => format!("{} won", code(*by)),
        },
        Outcome::Tie { super_over: Some(i) } => format!("Tied. {} won the super over", code(*i)),
        Outcome::Tie { super_over: None } => "Tied".to_string(),
        Outcome::NoResult => "No result".to_string(),
        Outcome::InProgress => return String::new(),
    };
    if m.rain_adjusted {
        format!("{text} (D/L)")
    } else {
        text
    }
}

fn mark(b: &Ball) -> String {
    if b.wickets.iter().any(Wicket::counts) {
        "W".into()
    } else if b.extras.wides > 0 {
        "wd".into()
    } else if b.extras.noballs > 0 {
        "nb".into()
    } else if b.total == 0 {
        "•".into()
    } else {
        b.total.to_string()
    }
}

fn how_out(w: &Wicket, bowler: &str) -> String {
    let fielder = w.fielders.first().map_or("", String::as_str);
    match w.kind.as_str() {
        "bowled" => format!("b {bowler}"),
        "lbw" => format!("lbw b {bowler}"),
        "caught" => format!("c {fielder} b {bowler}"),
        "caught and bowled" => format!("c & b {bowler}"),
        "stumped" => format!("st {fielder} b {bowler}"),
        "hit wicket" => format!("hit wicket b {bowler}"),
        "run out" if !fielder.is_empty() => format!("run out ({fielder})"),
        other => other.to_string(),
    }
}

fn describe(b: &Ball) -> String {
    if let Some(w) = b.wickets.first() {
        return format!("{} {}", w.player_out, how_out(w, &b.bowler));
    }
    let e = &b.extras;
    let count = |n: u16, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    if e.wides > 0 {
        count(e.wides, "wide")
    } else if e.noballs > 0 {
        format!("No-ball, {} off the bat", b.off_bat)
    } else if e.legbyes > 0 {
        count(e.legbyes, "leg bye")
    } else if e.byes > 0 {
        count(e.byes, "bye")
    } else {
        match b.off_bat {
            0 => "Dot ball".into(),
            4 => "Four".into(),
            6 => "Six".into(),
            n => count(n, "run"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::{ball, game, wicket};
    use std::path::Path;

    fn model() -> WinModel {
        WinModel::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("model/win.json"))
            .expect("run `cargo run --release -- train` first")
    }

    fn sample() -> Match {
        let mut first: Vec<Ball> =
            (0..120).map(|n| ball(n / 6, [0, 1, 4, 2, 6, 1][n as usize % 6])).collect();
        first[30].wickets.push(wicket("caught"));
        let second = (0..60).map(|n| ball(n / 6, n % 3)).collect();
        game(first, second, Outcome::Won { by: 0, margin: Margin::Runs(1) })
    }

    #[test]
    fn rows_never_look_ahead() {
        let whole = build(&sample(), 160.0, &model());
        let mut cut = sample();
        cut.innings[1].balls.truncate(20);
        let part = build(&cut, 160.0, &model());
        // The final row carries the result, so it is allowed to differ.
        assert_eq!(part.balls[..139], whole.balls[..139]);

        let mut first_only = sample();
        first_only.innings.truncate(1);
        first_only.innings[0].balls.truncate(50);
        assert_eq!(build(&first_only, 160.0, &model()).balls[..], whole.balls[..50]);
    }

    #[test]
    fn impacts_add_up_to_the_change_in_win_chance() {
        let r = build(&sample(), 160.0, &model());
        let total: f64 =
            r.balls.iter().map(|b| if b.innings == 0 { b.impact } else { -b.impact }).sum();
        assert!((r.start + total - 1.0).abs() < 1e-9);
        assert_eq!(r.balls.last().unwrap().chance, 1.0);
    }

    #[test]
    fn extras_are_charged_to_the_right_people() {
        let mut bye = ball(0, 0);
        bye.extras.byes = 4;
        bye.total = 4;
        let mut wide = ball(0, 0);
        wide.extras.wides = 1;
        wide.total = 1;
        let r = build(&game(vec![bye, wide], vec![], Outcome::NoResult), 160.0, &model());
        let last = &r.balls[1];
        assert_eq!((last.striker_line.runs, last.striker_line.balls), (0, 1));
        assert_eq!(
            (last.bowler_line.runs, last.bowler_line.balls, last.bowler_line.dots),
            (1, 1, 1)
        );
        assert_eq!((last.stand.runs, last.runs), (5, 5));
    }

    #[test]
    fn run_outs_are_not_the_bowlers() {
        let mut b = ball(0, 1);
        b.wickets.push(Wicket {
            kind: "run out".into(),
            player_out: "B".into(),
            fielders: vec!["F".into()],
        });
        let r = build(&game(vec![b], vec![], Outcome::NoResult), 160.0, &model());
        let row = &r.balls[0];
        assert_eq!(row.bowler_line.wickets, 0);
        assert_eq!(row.partner_line.out.as_deref(), Some("run out (F)"));
        assert_eq!(row.striker_line.out, None);
        assert_eq!((row.mark.as_str(), row.out[0].0.as_str()), ("W", "B"));
    }

    #[test]
    fn retired_hurt_ends_the_stand_but_is_no_wicket() {
        let mut b = ball(0, 1);
        b.wickets.push(wicket("retired hurt"));
        let r = build(&game(vec![b, ball(0, 2)], vec![], Outcome::NoResult), 160.0, &model());
        assert_eq!((r.balls[0].wickets, r.balls[0].wicket), (0, false));
        assert_eq!(r.balls[1].stand.runs, 2);
        // The same batter is back for the second ball.
        assert_eq!(r.balls[0].striker_line.out.as_deref(), Some("retired hurt"));
        assert_eq!(r.balls[1].striker_line.out, None);
    }
}
