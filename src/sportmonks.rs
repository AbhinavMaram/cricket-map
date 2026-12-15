//! Live T20 matches from the Sportmonks Cricket API v2.0.
//!
//! Written against their documentation and the full match they publish as a demo:
//! <https://docs.sportmonks.com/v2/cricket-api/demo-response-files>.

use crate::{
    cricsheet::{team_code, Ball, Extras, Innings, Margin, Match, Outcome, Target, Wicket},
    live::Feed,
    Result,
};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

const BASE: &str = "https://cricket.sportmonks.com/api/v2.0";
const INCLUDE: &str =
    "localteam,visitorteam,venue,lineup,runs,balls.score,balls.batsman,balls.bowler";

// ---------- what they send: only the fields used here ----------

#[derive(Deserialize)]
struct Reply<T> {
    data: T,
}

#[derive(Deserialize)]
struct Fixture {
    id: u64,
    #[serde(rename = "type", default, deserialize_with = "or_default")]
    kind: String,
    #[serde(default, deserialize_with = "or_default")]
    status: String,
    #[serde(default, deserialize_with = "or_default")]
    round: String,
    #[serde(default, deserialize_with = "or_default")]
    note: String,
    starting_at: String,
    localteam_id: u64,
    visitorteam_id: u64,
    toss_won_team_id: Option<u64>,
    elected: Option<String>,
    winner_team_id: Option<u64>,
    draw_noresult: Option<String>,
    #[serde(default, deserialize_with = "or_default")]
    super_over: bool,
    /// The revised target after rain. Seen both as numbers and as text.
    #[serde(default)]
    rpc_overs: Value,
    #[serde(default)]
    rpc_target: Value,
    localteam: Option<Team>,
    visitorteam: Option<Team>,
    venue: Option<Venue>,
    #[serde(default, deserialize_with = "or_default")]
    lineup: Vec<Player>,
    #[serde(default, deserialize_with = "or_default")]
    runs: Vec<Total>,
    #[serde(default, deserialize_with = "or_default")]
    balls: Vec<Delivery>,
}

#[derive(Deserialize)]
struct Team {
    name: String,
    code: Option<String>,
}

#[derive(Deserialize)]
struct Venue {
    name: String,
}

#[derive(Deserialize)]
struct Player {
    id: u64,
    fullname: String,
}

/// Their own total for an innings.
#[derive(Deserialize)]
struct Total {
    inning: usize,
    score: u16,
    wickets: u16,
}

#[derive(Deserialize)]
struct Delivery {
    id: u64,
    team_id: u64,
    /// 12.3 is the third ball of the thirteenth over. A wide or no-ball has the number of the
    /// legal ball that follows it.
    ball: f64,
    scoreboard: String,
    batsman_one_on_creeze_id: Option<u64>,
    batsman_two_on_creeze_id: Option<u64>,
    batsman_id: u64,
    bowler_id: u64,
    batsmanout_id: Option<u64>,
    catchstump_id: Option<u64>,
    runout_by_id: Option<u64>,
    batsman: Option<Player>,
    bowler: Option<Player>,
    score: Score,
}

#[derive(Deserialize)]
struct Score {
    name: String,
    /// Includes wides and no-balls, but not byes and leg byes.
    #[serde(default, deserialize_with = "or_default")]
    runs: u16,
    #[serde(default, deserialize_with = "or_default")]
    bye: u16,
    #[serde(default, deserialize_with = "or_default")]
    leg_bye: u16,
    #[serde(default, deserialize_with = "or_default")]
    noball_runs: u16,
    #[serde(default, deserialize_with = "or_default")]
    is_wicket: bool,
    /// False for wides and for events that are not a delivery. No-balls say true.
    ball: bool,
}

/// Their fields can be null as well as missing.
fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(
    d: D,
) -> std::result::Result<T, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or_default())
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| *n > 0.0 && *n < 1000.0)
}

// ---------- turning it into a `Match` ----------

impl Score {
    fn is_wide(&self) -> bool {
        self.name.to_lowercase().contains("wide")
    }

    fn extras(&self) -> Extras {
        if self.is_wide() {
            return Extras {
                wides: (self.runs + self.bye + self.leg_bye).max(1),
                ..Default::default()
            };
        }
        if !self.ball && !self.is_wicket {
            return Extras { penalty: self.runs, ..Default::default() };
        }
        Extras {
            noballs: self.noball_runs,
            byes: self.bye,
            legbyes: self.leg_bye,
            ..Default::default()
        }
    }

    fn off_bat(&self) -> u16 {
        let e = self.extras();
        // "1 Leg Bye + 4 Runs" comes with runs 4 and leg_bye 5: the bat made none of them.
        if e.wides + e.penalty + e.byes + e.legbyes > 0 {
            0
        } else {
            self.runs.saturating_sub(e.noballs)
        }
    }

    /// The Cricsheet word for how someone got out.
    fn dismissal(&self) -> Option<&'static str> {
        let name = self.name.to_lowercase();
        let kinds = [
            ("run out", "run out"),
            ("catch", "caught"),
            ("lbw", "lbw"),
            ("stump", "stumped"),
            ("hit wicket", "hit wicket"),
            ("bowled", "bowled"),
            ("retired hurt", "retired hurt"),
            ("absent hurt", "retired hurt"),
            ("retired out", "retired out"),
            ("obstruct", "obstructing the field"),
        ];
        let known = kinds.iter().find(|(theirs, _)| name.contains(theirs)).map(|k| k.1);
        known.or(self.is_wicket.then_some("out"))
    }
}

impl Fixture {
    fn team(&self, id: u64) -> (String, String) {
        let team = if id == self.localteam_id { &self.localteam } else { &self.visitorteam };
        let Some(team) = team else { return (format!("Team {id}"), format!("T{id}")) };
        let code = team_code(&team.name);
        let code = if code == team.name { team.code.as_deref().unwrap_or(code) } else { code };
        (team.name.clone(), code.to_string())
    }

    /// The side batting first: from the balls if there are any, else from the toss.
    fn batting_first(&self) -> u64 {
        let other =
            |id| if id == self.localteam_id { self.visitorteam_id } else { self.localteam_id };
        if let Some(b) = self.balls.iter().find(|b| b.scoreboard == "S1") {
            return b.team_id;
        }
        match (self.toss_won_team_id, self.elected.as_deref()) {
            (Some(id), Some("batting")) => id,
            (Some(id), Some("bowling")) => other(id),
            _ => self.localteam_id,
        }
    }

    fn target(&self) -> Option<Target> {
        let overs = number(&self.rpc_overs)?;
        let balls = overs.trunc() * 6.0 + (overs.fract() * 10.0).round();
        Some(Target { runs: number(&self.rpc_target)? as u16, balls: balls as u16 })
    }

    fn into_match(self) -> Result<Match> {
        if !matches!(self.kind.as_str(), "T20" | "T20I") {
            return Err(
                format!("this is a {} match, and CricketMap only knows T20", self.kind).into()
            );
        }
        let first = self.batting_first();
        let second =
            if first == self.localteam_id { self.visitorteam_id } else { self.localteam_id };
        let (one, two) = (self.team(first), self.team(second));

        let mut innings = vec![Innings { balls: self.innings("S1"), target: None }];
        let chase = self.innings("S2");
        if !chase.is_empty() || matches!(self.status.as_str(), "Innings Break" | "2nd Innings") {
            innings.push(Innings { balls: chase, target: self.target() });
        }
        let toss = match (self.toss_won_team_id, self.elected.as_deref()) {
            (Some(id), Some(chose)) => {
                let chose = if chose == "batting" { "bat" } else { "field" };
                format!("{} won the toss and chose to {chose}", self.team(id).1)
            }
            _ => String::new(),
        };
        let date = self.starting_at.get(..10).ok_or("bad date")?.to_string();
        Ok(Match {
            id: self.id.to_string(),
            season: date[..4].parse()?,
            date,
            outcome: self.outcome(first, &innings),
            rain_adjusted: self.target().is_some() || self.note.contains("D/L"),
            venue: self.venue.map(|v| v.name).unwrap_or_default(),
            stage: self.round,
            teams: [one.0, two.0],
            codes: [one.1, two.1],
            toss,
            overs: 20,
            innings,
        })
    }

    fn outcome(&self, first: u64, innings: &[Innings]) -> Outcome {
        let total = |i: usize| innings.get(i).map(|i| i.balls.iter().map(|b| b.total).sum::<u16>());
        let winner = self.winner_team_id.map(|id| (id != first) as usize);
        match self.status.as_str() {
            "Aban." | "Cancl." | "Postp." => Outcome::NoResult,
            "Finished" => match winner {
                Some(_) if self.super_over => Outcome::Tie { super_over: winner },
                Some(by) => Outcome::Won { by, margin: margin(&self.note) },
                None if self.draw_noresult.is_some() => {
                    if innings.len() == 2 && total(0) == total(1) {
                        Outcome::Tie { super_over: None }
                    } else {
                        Outcome::NoResult
                    }
                }
                // Finished, but the result has not been filled in yet.
                None => Outcome::InProgress,
            },
            _ => Outcome::InProgress,
        }
    }

    fn innings(&self, scoreboard: &str) -> Vec<Ball> {
        let mut rows: Vec<&Delivery> =
            self.balls.iter().filter(|b| b.scoreboard == scoreboard).collect();
        // A missed ball can be typed in late, so the ball number decides and not the id. Extras
        // come before the legal ball they share a number with.
        rows.sort_by_key(|b| {
            let legal = b.score.ball && b.score.noball_runs == 0;
            ((b.ball * 10.0).round() as u32, legal, b.id)
        });

        let mut names: HashMap<u64, &str> = HashMap::new();
        let seen = self.balls.iter().flat_map(|b| b.batsman.iter().chain(&b.bowler));
        for p in self.lineup.iter().chain(seen) {
            names.insert(p.id, p.fullname.trim());
        }
        let name = |id: u64| names.get(&id).map_or(format!("Player {id}"), |n| n.to_string());

        let mut balls: Vec<Ball> = Vec::new();
        // Penalty runs and the like that came before the first delivery.
        let mut early = (0, Vec::new());
        for b in rows {
            let extras = b.score.extras();
            let off_bat = b.score.off_bat();
            let wicket = b.score.dismissal().map(|kind| {
                let caught = kind == "caught" && b.catchstump_id == Some(b.bowler_id);
                let fielder = if kind == "run out" {
                    b.runout_by_id.or(b.catchstump_id)
                } else {
                    b.catchstump_id
                };
                // Nobody in the line-up by that number means a substitute.
                let fielder =
                    fielder.map(|id| names.get(&id).map_or("sub".to_string(), |n| n.to_string()));
                Wicket {
                    kind: if caught { "caught and bowled" } else { kind }.to_string(),
                    // Only some dismissals say who; otherwise it is the batter who faced.
                    player_out: name(b.batsmanout_id.unwrap_or(b.batsman_id)),
                    fielders: fielder.into_iter().collect(),
                }
            });
            let total = off_bat
                + extras.wides
                + extras.noballs
                + extras.byes
                + extras.legbyes
                + extras.penalty;

            // Not a delivery: add it to the one before, so that it uses up no ball.
            if !b.score.ball && extras.wides == 0 {
                match balls.last_mut() {
                    Some(last) => {
                        last.total += total;
                        last.extras.penalty += total;
                        last.wickets.extend(wicket);
                    }
                    None => {
                        early.0 += total;
                        early.1.extend(wicket);
                    }
                }
                continue;
            }
            let (penalty, mut wickets) = std::mem::take(&mut early);
            wickets.extend(wicket);
            let other = [b.batsman_one_on_creeze_id, b.batsman_two_on_creeze_id];
            let other = other.into_iter().flatten().find(|id| *id != b.batsman_id);
            balls.push(Ball {
                over: b.ball.max(0.0) as u16,
                batter: name(b.batsman_id),
                non_striker: other.map_or("Not given".to_string(), name),
                bowler: name(b.bowler_id),
                off_bat,
                total: total + penalty,
                extras: Extras { penalty: extras.penalty + penalty, ..extras },
                wickets,
            });
        }
        balls
    }

    /// Where the balls do not add up to the totals Sportmonks gives.
    fn disagreements(&self) -> Vec<String> {
        let check = |t: &Total| {
            let balls = self.innings(&format!("S{}", t.inning));
            let runs: u16 = balls.iter().map(|b| b.total).sum();
            let out = balls.iter().flat_map(|b| &b.wickets).filter(|w| w.counts()).count();
            let (score, wickets) = (t.score, t.wickets);
            (runs != score || out != wickets as usize).then(|| {
                format!(
                    "Innings {}: the balls add up to {runs}/{out}, Sportmonks says {score}/{wickets}",
                    t.inning
                )
            })
        };
        self.runs.iter().filter(|t| t.inning <= 2).filter_map(check).collect()
    }
}

/// From text like "Australia won by 64 runs".
fn margin(note: &str) -> Margin {
    let mut words = note.split("won by ").nth(1).unwrap_or("").split_whitespace();
    let n = words.next().and_then(|n| n.parse().ok());
    match (n, words.next()) {
        (Some(n), Some(what)) if what.starts_with("run") => Margin::Runs(n),
        (Some(n), Some(what)) if what.starts_with("w") => Margin::Wickets(n),
        _ => Margin::Unknown,
    }
}

// ---------- fetching ----------

/// The API key. It is sent to Sportmonks and goes nowhere else: not to the page, the log or
/// the command line of another program.
#[derive(Clone)]
pub struct Key(String);

impl Key {
    pub const VARIABLE: &'static str = "SPORTMONKS_TOKEN";

    pub fn from_env() -> Result<Key> {
        let key = std::env::var(Key::VARIABLE).unwrap_or_default().trim().to_string();
        if key.is_empty() {
            return Err(format!("set {} to your Sportmonks API token first", Key::VARIABLE).into());
        }
        Key::new(key)
    }

    fn new(key: String) -> Result<Key> {
        // Anything else could change the request it is put into.
        if key.chars().all(|c| c.is_ascii_alphanumeric() || "-_|.".contains(c)) {
            Ok(Key(key))
        } else {
            Err(format!("{} does not look like an API token", Key::VARIABLE).into())
        }
    }

    /// Errors here never include the address, because the key is in it.
    fn get(&self, path: &str, include: &str) -> Result<Vec<u8>> {
        let key = self.0.replace('|', "%7C");
        let config = format!("url = \"{BASE}/{path}?include={include}&api_token={key}\"\n");
        // The address goes in through stdin: other programs can read command lines.
        let mut curl = Command::new("curl")
            .args(["--silent", "--max-time", "20", "--write-out", "%{http_code}", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not run curl: {e}"))?;
        curl.stdin.take().ok_or("curl has no stdin")?.write_all(config.as_bytes())?;
        let mut body = curl.wait_with_output()?.stdout;
        let status = body.split_off(body.len().saturating_sub(3));
        match status.as_slice() {
            b"200" => Ok(body),
            b"401" => Err("Sportmonks did not accept the API token".into()),
            b"403" => Err("your Sportmonks plan does not include this match".into()),
            b"404" => Err("Sportmonks has no match with that id".into()),
            b"429" => Err("the hourly Sportmonks limit is used up".into()),
            b"000" | b"" => Err("Sportmonks could not be reached".into()),
            code => Err(format!("Sportmonks answered {}", String::from_utf8_lossy(code)).into()),
        }
    }
}

/// One line for each match that is on now.
pub fn list(key: &Key) -> Result<Vec<String>> {
    let reply: Reply<Vec<Fixture>> =
        serde_json::from_slice(&key.get("livescores", "localteam,visitorteam")?)?;
    Ok(reply.data.iter().map(line).collect())
}

fn line(f: &Fixture) -> String {
    let (a, b) = (f.team(f.localteam_id).0, f.team(f.visitorteam_id).0);
    let note = if matches!(f.kind.as_str(), "T20" | "T20I") { "" } else { "  (not a T20)" };
    format!("{:<8} {a} v {b}, {} {}{note}", f.id, f.kind, f.status)
}

pub struct Sportmonks {
    source: Source,
    /// Already reported, so that each problem is printed once.
    reported: Vec<String>,
}

enum Source {
    Api { key: Key, id: u64 },
    File(PathBuf),
}

impl Sportmonks {
    pub fn fixture(key: Key, id: u64) -> Sportmonks {
        Sportmonks { source: Source::Api { key, id }, reported: vec![] }
    }

    /// A saved answer, read again on every poll.
    pub fn file(path: PathBuf) -> Sportmonks {
        Sportmonks { source: Source::File(path), reported: vec![] }
    }

    fn read(&self) -> Result<Vec<u8>> {
        match &self.source {
            Source::File(path) => Ok(std::fs::read(path)?),
            Source::Api { key, id } => {
                let body = key.get(&format!("fixtures/{id}"), INCLUDE)?;
                // Kept so that a problem can be looked into later. The answer holds no key.
                std::fs::create_dir_all("data/live")?;
                std::fs::write(format!("data/live/{id}.json"), &body)?;
                Ok(body)
            }
        }
    }
}

impl Feed for Sportmonks {
    fn poll(&mut self) -> Result<Option<Match>> {
        let reply: Reply<Fixture> = serde_json::from_slice(&self.read()?)
            .map_err(|e| format!("Sportmonks sent something unexpected: {e}"))?;
        let found = reply.data.disagreements();
        for text in found.iter().filter(|t| !self.reported.contains(t)) {
            eprintln!("{text}");
        }
        self.reported = found;
        reply.data.into_match().map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A score in their format. `runs` includes wides and no-balls.
    fn score(name: &str, runs: u16, ball: bool) -> Value {
        json!({ "name": name, "runs": runs, "bye": 0, "leg_bye": 0, "noball": 0,
                "noball_runs": 0, "is_wicket": false, "ball": ball, "out": false })
    }

    fn with(mut base: Value, changes: Value) -> Value {
        for (k, v) in changes.as_object().unwrap() {
            base[k] = v.clone();
        }
        base
    }

    fn out(name: &str) -> Value {
        with(score(name, 0, true), json!({ "is_wicket": true, "out": true }))
    }

    fn delivery(id: u64, board: &str, number: f64, score: Value) -> Value {
        json!({ "id": id, "team_id": if board == "S1" { 2 } else { 1 }, "ball": number,
                "scoreboard": board, "batsman_one_on_creeze_id": 20, "batsman_two_on_creeze_id": 21,
                "batsman_id": 21, "bowler_id": 10, "batsmanout_id": null, "catchstump_id": null,
                "runout_by_id": null, "score": score })
    }

    fn fixture(balls: Vec<Value>, changes: Value) -> Fixture {
        let lineup: Vec<Value> = [(10, "Bo"), (11, "Cy"), (20, "Di"), (21, "Ed")]
            .map(|(id, n)| json!({ "id": id, "fullname": n }))
            .into();
        let base = json!({
            "id": 7, "type": "T20", "status": "1st Innings", "round": "1st Match", "note": "",
            "starting_at": "2027-03-10T14:00:00.000000Z", "localteam_id": 1, "visitorteam_id": 2,
            "toss_won_team_id": 1, "elected": "bowling", "winner_team_id": null,
            "draw_noresult": null, "super_over": false, "rpc_overs": null, "rpc_target": null,
            "localteam": { "name": "Sunrisers Hyderabad", "code": "HYD" },
            "visitorteam": { "name": "Australia", "code": "AUS" },
            "venue": null, "lineup": lineup, "balls": balls,
        });
        serde_json::from_value(with(base, changes)).unwrap()
    }

    fn play(balls: Vec<Value>) -> Vec<Ball> {
        fixture(balls, json!({})).into_match().unwrap().innings.remove(0).balls
    }

    #[test]
    fn extras_go_to_the_right_place() {
        let balls = play(vec![
            delivery(1, "S1", 0.1, score("1 Wide", 1, false)),
            delivery(
                2,
                "S1",
                0.1,
                with(score("1 No Ball + 1 Run", 2, true), json!({ "noball": 1, "noball_runs": 1 })),
            ),
            delivery(
                3,
                "S1",
                0.1,
                with(score("1 Leg Bye + 4 Runs", 4, true), json!({ "leg_bye": 5 })),
            ),
            delivery(4, "S1", 0.2, with(score("1 Bye", 0, true), json!({ "bye": 1 }))),
            delivery(5, "S1", 0.3, score("FOUR", 4, true)),
        ]);
        let seen: Vec<_> = balls
            .iter()
            .map(|b| (b.total, b.off_bat, b.charged_to_bowler(), b.is_legal()))
            .collect();
        assert_eq!(
            seen,
            [(1, 0, 1, false), (2, 1, 2, false), (5, 0, 0, true), (1, 0, 0, true), (4, 4, 4, true)]
        );
        assert_eq!((balls[0].batter.as_str(), balls[0].non_striker.as_str()), ("Ed", "Di"));
    }

    #[test]
    fn penalty_runs_use_up_no_ball() {
        let balls = play(vec![
            delivery(1, "S1", 0.1, score("5 Penalty", 5, false)),
            delivery(2, "S1", 0.1, score("1 Run", 1, true)),
            delivery(3, "S1", 0.1, score("5 Penalty", 5, false)),
        ]);
        // Sorting puts both penalties before the legal ball with the same number.
        assert_eq!(balls.len(), 1);
        assert_eq!((balls[0].total, balls[0].off_bat, balls[0].charged_to_bowler()), (11, 1, 1));
    }

    #[test]
    fn a_ball_typed_in_late_goes_where_it_belongs() {
        let balls = play(vec![
            delivery(1, "S1", 0.1, score("1 Run", 1, true)),
            delivery(3, "S1", 0.3, score("3 Runs", 3, true)),
            delivery(9, "S1", 0.2, score("2 Runs", 2, true)),
            delivery(10, "S1", 9.6, score("SIX", 6, true)),
        ]);
        assert_eq!(balls.iter().map(|b| b.total).collect::<Vec<_>>(), [1, 2, 3, 6]);
        assert_eq!(balls[3].over, 9);
    }

    #[test]
    fn dismissals_are_translated() {
        let who = json!({ "batsmanout_id": 20, "catchstump_id": 11 });
        let balls = play(vec![
            delivery(1, "S1", 0.1, out("LBW OUT")),
            delivery(2, "S1", 0.2, out("Clean Bowled")),
            with(delivery(3, "S1", 0.3, out("Run Out + 1")), who),
            with(delivery(4, "S1", 0.4, out("Catch Out")), json!({ "catchstump_id": 10 })),
            with(delivery(5, "S1", 0.5, out("Catch Out (Sub)")), json!({ "catchstump_id": 99 })),
            delivery(6, "S1", 0.6, score("Retired Hurt", 0, true)),
        ]);
        let seen: Vec<_> = balls
            .iter()
            .map(|b| &b.wickets[0])
            .map(|w| (w.kind.as_str(), w.player_out.as_str(), w.fielders.join(",")))
            .collect();
        assert_eq!(seen[0], ("lbw", "Ed", String::new()));
        assert_eq!(seen[1].0, "bowled");
        assert_eq!(seen[2], ("run out", "Di", "Cy".to_string()));
        assert_eq!(seen[3], ("caught and bowled", "Ed", "Bo".to_string()));
        assert_eq!(seen[4].2, "sub");
        assert!(!balls[5].wickets[0].counts());
    }

    #[test]
    fn teams_come_from_the_toss_until_a_ball_is_bowled() {
        let m = fixture(vec![], json!({ "status": "NS" })).into_match().unwrap();
        assert_eq!(m.codes, ["AUS", "SRH"]);
        assert_eq!(m.toss, "SRH won the toss and chose to field");
        assert_eq!((m.outcome, m.innings.len()), (Outcome::InProgress, 1));
    }

    #[test]
    fn results_wait_until_they_are_filled_in() {
        let balls = || {
            vec![
                delivery(1, "S1", 0.1, score("FOUR", 4, true)),
                delivery(2, "S2", 0.1, score("FOUR", 4, true)),
                delivery(3, "S3", 0.1, score("SIX", 6, true)), // not part of the match proper
            ]
        };
        let outcome = |changes| fixture(balls(), changes).into_match().unwrap().outcome;
        let done = |c| outcome(with(json!({ "status": "Finished" }), c));
        assert_eq!(outcome(json!({ "status": "Int." })), Outcome::InProgress);
        assert_eq!(done(json!({})), Outcome::InProgress);
        assert_eq!(
            done(
                json!({ "winner_team_id": 1, "note": "Hyderabad won by 6 wickets (with 3 balls remaining)" })
            ),
            Outcome::Won { by: 1, margin: Margin::Wickets(6) }
        );
        assert_eq!(
            done(json!({ "winner_team_id": 2, "super_over": true })),
            Outcome::Tie { super_over: Some(0) }
        );
        assert_eq!(outcome(json!({ "status": "Aban." })), Outcome::NoResult);
    }

    #[test]
    fn rain_gives_a_new_target_as_text_or_number() {
        for (overs, target) in [(json!("10.3"), json!("99")), (json!(10.3), json!(99))] {
            let f = fixture(
                vec![],
                json!({ "status": "Innings Break", "rpc_overs": overs, "rpc_target": target }),
            );
            let m = f.into_match().unwrap();
            assert_eq!(m.innings[1].target, Some(Target { runs: 99, balls: 63 }));
            assert!(m.rain_adjusted);
        }
    }

    #[test]
    fn other_formats_are_refused() {
        assert!(fixture(vec![], json!({ "type": "ODI" })).into_match().is_err());
    }

    #[test]
    fn keys_cannot_rewrite_the_request() {
        assert!(Key::new("abc123XYZ".into()).is_ok());
        assert!(Key::new("abc\"\noutput = \"x".into()).is_err());
        assert!(Key::new("abc&x=1".into()).is_err());
    }

    /// Their demo file is theirs to hand out, so it is not in this project. Save it as
    /// data/sportmonks_demo.json and run `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs the Sportmonks demo file"]
    fn demo_match_adds_up() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/sportmonks_demo.json");
        let reply: Reply<Fixture> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(reply.data.runs.len(), 2);
        assert_eq!(reply.data.disagreements(), Vec::<String>::new());
        let m = reply.data.into_match().unwrap();
        assert_eq!(m.codes, ["AUS", "NZL"]);
        assert_eq!(m.outcome, Outcome::Won { by: 0, margin: Margin::Runs(64) });
        let legal = |i: usize| m.innings[i].balls.iter().filter(|b| b.is_legal()).count();
        assert_eq!((legal(0), legal(1)), (120, 103)); // 20 overs and 17.1 overs
    }
}
