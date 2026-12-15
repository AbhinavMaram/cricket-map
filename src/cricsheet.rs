//! Reads Cricsheet JSON into the small set of types the rest of the program uses.

use crate::Result;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs::File, io::Read, path::Path};

#[derive(Debug, Clone)]
pub struct Match {
    pub id: String,
    pub date: String,
    pub season: u16,
    pub venue: String,
    /// "Final", "Match 30", ...
    pub stage: String,
    /// The side batting first, then the side chasing.
    pub teams: [String; 2],
    /// Short names for the same two sides.
    pub codes: [String; 2],
    pub toss: String,
    pub outcome: Outcome,
    pub rain_adjusted: bool,
    pub overs: u16,
    /// One or two innings. Super overs are not kept.
    pub innings: Vec<Innings>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Index into `Match::teams`.
    Won {
        by: usize,
        margin: Margin,
    },
    Tie {
        super_over: Option<usize>,
    },
    NoResult,
    /// Only live matches.
    InProgress,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Margin {
    Runs(u16),
    Wickets(u16),
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Innings {
    pub balls: Vec<Ball>,
    pub target: Option<Target>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    pub runs: u16,
    pub balls: u16,
}

#[derive(Debug, Clone)]
pub struct Ball {
    /// Counted from zero.
    pub over: u16,
    pub batter: String,
    pub non_striker: String,
    pub bowler: String,
    pub off_bat: u16,
    pub total: u16,
    pub extras: Extras,
    pub wickets: Vec<Wicket>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Extras {
    pub wides: u16,
    pub noballs: u16,
    pub byes: u16,
    pub legbyes: u16,
    pub penalty: u16,
}

#[derive(Debug, Clone)]
pub struct Wicket {
    pub kind: String,
    pub player_out: String,
    pub fielders: Vec<String>,
}

impl Ball {
    pub fn is_legal(&self) -> bool {
        self.extras.wides == 0 && self.extras.noballs == 0
    }
    /// A no-ball counts as a ball faced; a wide does not.
    pub fn is_faced(&self) -> bool {
        self.extras.wides == 0
    }
    pub fn charged_to_bowler(&self) -> u16 {
        self.off_bat + self.extras.wides + self.extras.noballs
    }
}

impl Wicket {
    /// Retiring hurt ends nobody's innings.
    pub fn counts(&self) -> bool {
        self.kind != "retired hurt" && self.kind != "retired not out"
    }
    pub fn credited_to_bowler(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "bowled" | "caught" | "lbw" | "stumped" | "caught and bowled" | "hit wicket"
        )
    }
}

/// Short code for a team. Renamed sides share one code.
pub fn team_code(name: &str) -> &str {
    match name {
        "Sunrisers Hyderabad" => "SRH",
        "Royal Challengers Bangalore" | "Royal Challengers Bengaluru" => "RCB",
        "Chennai Super Kings" => "CSK",
        "Mumbai Indians" => "MI",
        "Kolkata Knight Riders" => "KKR",
        "Rajasthan Royals" => "RR",
        "Delhi Daredevils" | "Delhi Capitals" => "DC",
        "Kings XI Punjab" | "Punjab Kings" => "PBKS",
        "Gujarat Titans" => "GT",
        "Lucknow Super Giants" => "LSG",
        "Deccan Chargers" => "DEC",
        "Gujarat Lions" => "GL",
        "Rising Pune Supergiant" | "Rising Pune Supergiants" => "RPS",
        "Pune Warriors" => "PWI",
        "Kochi Tuskers Kerala" => "KTK",
        other => other,
    }
}

// The file format, https://cricsheet.org/format/json/

#[derive(Deserialize)]
struct RawMatch {
    info: RawInfo,
    innings: Vec<RawInnings>,
}

#[derive(Deserialize)]
struct RawInfo {
    dates: Vec<String>,
    venue: Option<String>,
    event: Option<RawEvent>,
    teams: Vec<String>,
    toss: RawToss,
    outcome: RawOutcome,
    overs: Option<u16>,
}

#[derive(Deserialize)]
struct RawEvent {
    match_number: Option<u32>,
    stage: Option<String>,
}

#[derive(Deserialize)]
struct RawToss {
    winner: Option<String>,
    decision: Option<String>,
}

#[derive(Deserialize)]
struct RawOutcome {
    winner: Option<String>,
    #[serde(default)]
    by: HashMap<String, u16>,
    method: Option<String>,
    result: Option<String>,
    eliminator: Option<String>,
}

#[derive(Deserialize)]
struct RawInnings {
    team: String,
    #[serde(default)]
    overs: Vec<RawOver>,
    target: Option<RawTarget>,
    #[serde(default)]
    super_over: bool,
}

#[derive(Deserialize)]
struct RawTarget {
    runs: Option<u16>,
    overs: Option<f64>,
}

#[derive(Deserialize)]
struct RawOver {
    over: u16,
    deliveries: Vec<RawBall>,
}

#[derive(Deserialize)]
struct RawBall {
    batter: String,
    non_striker: String,
    bowler: String,
    runs: RawRuns,
    #[serde(default)]
    extras: Extras,
    #[serde(default)]
    wickets: Vec<RawWicket>,
}

#[derive(Deserialize)]
struct RawRuns {
    batter: u16,
    total: u16,
}

#[derive(Deserialize)]
struct RawWicket {
    kind: String,
    player_out: String,
    #[serde(default)]
    fielders: Vec<RawFielder>,
}

#[derive(Deserialize)]
struct RawFielder {
    name: Option<String>,
}

/// 17.4 overs means 17 overs and 4 balls.
fn overs_to_balls(overs: f64) -> u16 {
    let whole = overs.trunc();
    (whole * 6.0 + ((overs - whole) * 10.0).round()) as u16
}

pub fn parse(id: &str, json: &[u8]) -> Result<Match> {
    let raw: RawMatch = serde_json::from_slice(json)?;
    let info = raw.info;
    let overs = info.overs.unwrap_or(20);
    let first = raw.innings.first().map(|i| i.team.clone());
    let first = first.or(info.teams.first().cloned()).ok_or("no teams")?;
    let second = info.teams.iter().find(|t| **t != first).ok_or("only one team")?.clone();
    let teams = [first, second];
    let index = |name: &str| teams.iter().position(|t| t == name);

    let outcome = match (&info.outcome.winner, info.outcome.result.as_deref()) {
        (Some(winner), _) => Outcome::Won {
            by: index(winner).ok_or("winner did not play")?,
            margin: match (info.outcome.by.get("runs"), info.outcome.by.get("wickets")) {
                (Some(&n), _) => Margin::Runs(n),
                (_, Some(&n)) => Margin::Wickets(n),
                _ => Margin::Unknown,
            },
        },
        (None, Some("tie")) => {
            Outcome::Tie { super_over: info.outcome.eliminator.as_deref().and_then(index) }
        }
        _ => Outcome::NoResult,
    };

    let innings = raw
        .innings
        .into_iter()
        .filter(|i| !i.super_over)
        .take(2)
        .map(|i| Innings {
            target: i.target.and_then(|t| {
                Some(Target { runs: t.runs?, balls: t.overs.map_or(overs * 6, overs_to_balls) })
            }),
            balls: i.overs.into_iter().flat_map(balls_of).collect(),
        })
        .collect();

    let date = info.dates.first().ok_or("no date")?.clone();
    let stage = match info.event {
        Some(RawEvent { stage: Some(s), .. }) => s,
        Some(RawEvent { match_number: Some(n), .. }) => format!("Match {n}"),
        _ => String::new(),
    };
    let toss = match (info.toss.winner, info.toss.decision) {
        (Some(w), Some(d)) => format!("{} won the toss and chose to {d}", team_code(&w)),
        _ => String::new(),
    };
    Ok(Match {
        id: id.to_string(),
        season: date.get(..4).ok_or("bad date")?.parse()?,
        date,
        venue: info.venue.unwrap_or_default(),
        stage,
        codes: teams.each_ref().map(|t| team_code(t).to_string()),
        teams,
        toss,
        outcome,
        rain_adjusted: info.outcome.method.is_some(),
        overs,
        innings,
    })
}

fn balls_of(over: RawOver) -> impl Iterator<Item = Ball> {
    let number = over.over;
    over.deliveries.into_iter().map(move |b| Ball {
        over: number,
        batter: b.batter,
        non_striker: b.non_striker,
        bowler: b.bowler,
        off_bat: b.runs.batter,
        total: b.runs.total,
        extras: b.extras,
        wickets: b
            .wickets
            .into_iter()
            .map(|w| Wicket {
                kind: w.kind,
                player_out: w.player_out,
                fielders: w.fielders.into_iter().filter_map(|f| f.name).collect(),
            })
            .collect(),
    })
}

/// Every match in the archive, oldest first.
pub fn load_archive(path: &Path) -> Result<Vec<Match>> {
    let mut archive = zip::ZipArchive::new(File::open(path)?)?;
    let mut matches = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let Some(id) = file.name().strip_suffix(".json").map(str::to_string) else {
            continue;
        };
        let mut json = Vec::with_capacity(file.size() as usize);
        file.read_to_end(&mut json)?;
        matches.push(parse(&id, &json).map_err(|e| format!("match {id}: {e}"))?);
    }
    matches.sort_by(|a, b| (&a.date, &a.id).cmp(&(&b.date, &b.id)));
    Ok(matches)
}

/// Replays every match and compares the result with the recorded one.
/// Returns the number compared and a line for each disagreement.
pub fn check_results(matches: &[Match]) -> (usize, Vec<String>) {
    let mut compared = 0;
    let mut wrong = Vec::new();
    for m in matches.iter().filter(|m| !m.rain_adjusted && m.innings.len() == 2) {
        let sum = |i: usize| m.innings[i].balls.iter().map(|b| b.total).sum::<u16>();
        let lost =
            m.innings[1].balls.iter().flat_map(|b| &b.wickets).filter(|w| w.counts()).count();
        let (a, b) = (sum(0), sum(1));
        let replayed = match a.cmp(&b) {
            std::cmp::Ordering::Greater => Outcome::Won { by: 0, margin: Margin::Runs(a - b) },
            std::cmp::Ordering::Less => {
                Outcome::Won { by: 1, margin: Margin::Wickets(10 - lost as u16) }
            }
            std::cmp::Ordering::Equal => match m.outcome {
                Outcome::Tie { .. } => m.outcome.clone(),
                _ => Outcome::Tie { super_over: None },
            },
        };
        if matches!(m.outcome, Outcome::NoResult | Outcome::InProgress) {
            continue;
        }
        compared += 1;
        if replayed != m.outcome {
            wrong.push(format!(
                "{} {}: recorded {:?}, replayed {:?}",
                m.id, m.date, m.outcome, replayed
            ));
        }
    }
    (compared, wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overs_with_balls() {
        assert_eq!(overs_to_balls(20.0), 120);
        assert_eq!(overs_to_balls(17.4), 106);
    }

    #[test]
    fn renamed_teams_share_a_code() {
        assert_eq!(
            team_code("Royal Challengers Bangalore"),
            team_code("Royal Challengers Bengaluru")
        );
        assert_eq!(team_code("Kings XI Punjab"), "PBKS");
    }

    #[test]
    fn rejects_broken_json() {
        assert!(parse("x", b"{").is_err());
    }

    #[test]
    fn first_team_is_the_one_that_batted_first() {
        let json = br#"{"info":{"dates":["2024-04-15"],"teams":["Bowls","Bats"],
          "toss":{"winner":"Bowls","decision":"field"},"outcome":{"result":"tie","eliminator":"Bowls"}},
          "innings":[{"team":"Bats","overs":[]},{"team":"Bowls","overs":[]},
                     {"team":"Bowls","super_over":true,"overs":[]}]}"#;
        let m = parse("1", json).unwrap();
        assert_eq!(m.teams, ["Bats".to_string(), "Bowls".to_string()]);
        assert_eq!(m.outcome, Outcome::Tie { super_over: Some(1) });
        assert_eq!(m.innings.len(), 2);
    }
}
