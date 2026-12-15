use cricket_map::{
    cricsheet,
    live::{is_ipl, Feed, Live, Simulation},
    model::WinModel,
    server,
    sportmonks::{self, Key, Sportmonks},
    state::{self, Pars},
    train, Result,
};
use std::{path::Path, process::Command, sync::Arc, time::Duration};

const DATA_URL: &str = "https://cricsheet.org/downloads/ipl_json.zip";
const DATA: &str = "data/ipl_json.zip";
const MODEL: &str = "model/win.json";
/// Fitted on every season, for a real feed. A simulation uses `MODEL`, which has not seen its result.
const LIVE_MODEL: &str = "model/live.json";
/// SRH v RCB, 15 April 2024.
const FEATURED: &str = "1426268";
const PORT: u16 = 8017;
/// A par score for matches outside the IPL, which the archive says nothing about.
const PAR_ELSEWHERE: f64 = 160.0;
const POLL: Duration = Duration::from_secs(10);
const USAGE: &str = "cricket-map [command]

  serve [--port N]   open the replay on localhost (the default; port 8017)
  live               list the matches Sportmonks has on now (needs SPORTMONKS_TOKEN)
  live ID [--port N] follow one of them; --file PATH reads a saved answer instead
  simulate [ID] [--every SECONDS] [--port N]
                     show a past match as if it were live (default: SRH v RCB, a ball every 5 s)
  site [FOLDER]      save the replays as a website that needs no server (default: site)
  fetch              download the latest IPL data from Cricsheet
  train [--test]     fit the win-chance models; --test also scores the held-out seasons
  check              replay every match and compare with the recorded result";

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        [] => serve(PORT, Follow::Nothing),
        ["serve", ref rest @ ..] => {
            let options = Options::read(rest, &["--port"])?;
            serve(options.port, Follow::Nothing)
        }
        ["live"] => list_live(),
        ["live", "--file", path, ref rest @ ..] => {
            let options = Options::read(rest, &["--port"])?;
            serve(options.port, Follow::Feed(Sportmonks::file(path.into())))
        }
        ["live", ref rest @ ..] => {
            let options = Options::read(rest, &["--port", "ID"])?;
            let id = options.id.parse().map_err(|_| "a Sportmonks match id is a number")?;
            serve(options.port, Follow::Feed(Sportmonks::fixture(Key::from_env()?, id)))
        }
        ["simulate", ref rest @ ..] => {
            let options = Options::read(rest, &["--port", "--every", "ID"])?;
            serve(options.port, Follow::Simulation { id: options.id, every: options.every })
        }
        ["site"] => save_site("site"),
        ["site", folder] if !folder.starts_with('-') => save_site(folder),
        ["fetch"] => fetch(),
        ["train"] => train_model(false),
        ["train", "--test"] => train_model(true),
        ["check"] => check(),
        ["help" | "--help" | "-h"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(format!("unknown command\n\n{USAGE}").into()),
    }
}

struct Options {
    port: u16,
    every: Duration,
    id: String,
}

impl Options {
    fn read(args: &[&str], allowed: &[&str]) -> Result<Options> {
        let mut options =
            Options { port: PORT, every: Duration::from_secs(5), id: FEATURED.to_string() };
        let mut args = args.iter();
        while let Some(&arg) = args.next() {
            let name = if arg.starts_with("--") { arg } else { "ID" };
            if !allowed.contains(&name) {
                return Err(format!("unexpected {arg}\n\n{USAGE}").into());
            }
            let mut value = || args.next().ok_or(format!("{arg} needs a value"));
            match name {
                "--port" => options.port = value()?.parse().map_err(|_| "bad port")?,
                "--every" => {
                    let seconds: f64 = value()?.parse().map_err(|_| "bad number of seconds")?;
                    if !(0.1..=3600.0).contains(&seconds) {
                        return Err("--every takes 0.1 to 3600 seconds".into());
                    }
                    options.every = Duration::from_secs_f64(seconds);
                }
                _ => options.id = arg.to_string(),
            }
        }
        Ok(options)
    }
}

fn load() -> Result<Vec<cricsheet::Match>> {
    if !Path::new(DATA).exists() {
        fetch()?;
    }
    cricsheet::load_archive(Path::new(DATA))
}

/// Uses the system's curl, which ships with Windows, macOS and most Linux systems.
fn fetch() -> Result<()> {
    std::fs::create_dir_all("data")?;
    let partial = format!("{DATA}.part");
    println!("Downloading {DATA_URL}");
    let status = Command::new("curl").args(["-fSL", "-o", &partial, DATA_URL]).status()?;
    if !status.success() {
        return Err("download failed".into());
    }
    std::fs::rename(partial, DATA)?;
    Ok(())
}

fn train_model(score_test: bool) -> Result<()> {
    let matches = load()?;
    let models = train::run(&matches, &state::par_scores(&matches), score_test)?;
    std::fs::create_dir_all("model")?;
    std::fs::write(MODEL, serde_json::to_vec_pretty(&models.replay)?)?;
    std::fs::write(LIVE_MODEL, serde_json::to_vec_pretty(&models.live)?)?;
    println!("\nSaved {MODEL} and {LIVE_MODEL}");
    Ok(())
}

fn check() -> Result<()> {
    let (compared, wrong) = cricsheet::check_results(&load()?);
    wrong.iter().for_each(|line| println!("{line}"));
    println!("{} of {compared} results match", compared - wrong.len());
    if wrong.is_empty() {
        Ok(())
    } else {
        Err("some results differ".into())
    }
}

fn list_live() -> Result<()> {
    let lines = sportmonks::list(&Key::from_env()?)?;
    if lines.is_empty() {
        println!("Sportmonks has no match on now in your plan.");
    } else {
        println!("{}\n\nFollow one with: cricket-map live ID", lines.join("\n"));
    }
    Ok(())
}

fn save_site(folder: &str) -> Result<()> {
    if !Path::new(MODEL).exists() {
        train_model(false)?;
    }
    let matches = load()?;
    let pars = state::par_scores(&matches);
    let model = WinModel::load(Path::new(MODEL))?;
    let saved = server::App { matches, pars, model, live: None }.save(Path::new(folder))?;
    println!("Saved {saved} matches in {folder}");
    Ok(())
}

enum Follow {
    Nothing,
    Simulation { id: String, every: Duration },
    Feed(Sportmonks),
}

fn serve(port: u16, follow: Follow) -> Result<()> {
    if !Path::new(MODEL).exists() || !Path::new(LIVE_MODEL).exists() {
        train_model(false)?;
    }
    let matches = load()?;
    let pars = state::par_scores(&matches);
    let model = WinModel::load(Path::new(MODEL))?;
    let live = match follow {
        Follow::Nothing => None,
        Follow::Simulation { id, every } => {
            let i = matches.iter().position(|m| m.id == id).ok_or(format!("no match {id}"))?;
            let live = Arc::new(Live::new(true));
            let feed = Simulation::new(matches[i].clone(), every);
            let par = pars[i];
            live.clone().follow(feed, Duration::from_millis(500), move |_| par, model.clone());
            println!("Simulating match {id} as if it were live");
            Some(live)
        }
        Follow::Feed(mut feed) => {
            // Ask once before starting, so that a wrong key or id is reported right away.
            let first = feed.poll()?;
            let known = Pars::new(&matches);
            let par = move |m: &cricsheet::Match| {
                if is_ipl(m) {
                    known.before(&m.date)
                } else {
                    PAR_ELSEWHERE
                }
            };
            let live_model = WinModel::load(Path::new(LIVE_MODEL))?;
            let live = Arc::new(Live::new(false));
            live.update(Ok(first), &par, &live_model);
            live.clone().follow(feed, POLL, par, live_model);
            Some(live)
        }
    };
    server::serve(server::App { matches, pars, model, live }, port)
}
