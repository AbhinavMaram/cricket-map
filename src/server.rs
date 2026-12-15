//! Serves the page and its data on this computer only.

use crate::{cricsheet::Match, live::Live, model::WinModel, replay, Result};
use serde_json::json;
use std::{collections::BTreeMap, path::Path, sync::Arc};
use tiny_http::{Header, Method, Request, Response, Server};

type Page = (u16, &'static str, Vec<u8>);

const HTML: &str = "text/html; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const JSON: &str = "application/json";
const FONT: &str = "font/ttf";

pub struct App {
    /// Oldest first, with one par score each.
    pub matches: Vec<Match>,
    pub pars: Vec<f64>,
    pub model: WinModel,
    pub live: Option<Arc<Live>>,
}

impl App {
    pub fn respond(&self, url: &str) -> Page {
        let file = |kind, body: &[u8]| (200, kind, body.to_vec());
        let (path, query) = url.split_once('?').unwrap_or((url, ""));
        match path {
            "/" => file(HTML, include_bytes!("../web/index.html")),
            "/app.js" => file(JS, include_bytes!("../web/app.js")),
            "/teams.js" => file(JS, include_bytes!("../web/teams.js")),
            "/style.css" => file(CSS, include_bytes!("../web/style.css")),
            "/medium.ttf" => file(FONT, include_bytes!("../web/fonts/BarlowCondensed-Medium.ttf")),
            "/semibold.ttf" => {
                file(FONT, include_bytes!("../web/fonts/BarlowCondensed-SemiBold.ttf"))
            }
            "/bold.ttf" => file(FONT, include_bytes!("../web/fonts/BarlowCondensed-Bold.ttf")),
            "/api/matches.json" => (200, JSON, self.list()),
            "/api/logos.json" => (200, JSON, json!(logos()).to_string().into_bytes()),
            "/api/live.json" => (200, JSON, self.follow(query)),
            path => logo(path).or_else(|| self.replay(path)).unwrap_or((
                404,
                JSON,
                br#"{"error":"not found"}"#.to_vec(),
            )),
        }
    }

    /// Saves every answer as a file, for a web host that cannot run this program.
    /// Returns the number of matches.
    pub fn save(&self, folder: &Path) -> Result<usize> {
        let pages = ["app.js", "teams.js", "style.css", "medium.ttf", "semibold.ttf", "bold.ttf"];
        let data = ["api/matches.json", "api/logos.json", "api/live.json"];
        let logos = logos().into_values().map(|name| format!("logos/{name}"));
        let matches = self.matches.iter().map(|m| format!("api/match/{}.json", m.id));
        let files = pages.into_iter().chain(data).map(String::from).chain(logos).chain(matches);

        std::fs::create_dir_all(folder)?;
        std::fs::write(folder.join("index.html"), self.respond("/").2)?;
        for file in files {
            let (status, _, body) = self.respond(&format!("/{file}"));
            if status != 200 {
                return Err(format!("could not make {file}").into());
            }
            let path = folder.join(file);
            std::fs::create_dir_all(path.parent().expect("inside the folder"))?;
            std::fs::write(path, body)?;
        }
        Ok(self.matches.len())
    }

    /// `v` is the version the page already has.
    fn follow(&self, query: &str) -> Vec<u8> {
        let known = query.strip_prefix("v=").and_then(|v| v.parse().ok());
        match &self.live {
            Some(live) => live.respond(known).to_string().into_bytes(),
            None => br#"{"on":false}"#.to_vec(),
        }
    }

    fn replay(&self, path: &str) -> Option<Page> {
        let id = path.strip_prefix("/api/match/")?.strip_suffix(".json")?;
        let i = self.matches.iter().position(|m| m.id == id)?;
        let replay = replay::build(&self.matches[i], self.pars[i], &self.model);
        Some((200, JSON, serde_json::to_vec(&replay).expect("a replay is plain data")))
    }

    /// Newest first. Results are left out, so the list does not spoil a replay.
    fn list(&self) -> Vec<u8> {
        let played = |m: &&Match| m.innings.iter().any(|i| !i.balls.is_empty());
        let rows: Vec<_> = self
            .matches
            .iter()
            .rev()
            .filter(played)
            .map(|m| json!({ "id": m.id, "date": m.date, "stage": m.stage, "teams": m.codes }))
            .collect();
        serde_json::to_vec(&rows).expect("the list is plain data")
    }
}

/// The user's own logo files, by team code: logos/SRH.png and so on.
fn logos() -> BTreeMap<String, String> {
    let files = std::fs::read_dir("logos").into_iter().flatten().flatten();
    let names = files.filter_map(|f| f.file_name().into_string().ok());
    names
        .filter_map(|name| {
            let (code, kind) = name.rsplit_once('.')?;
            let fits = code.len() <= 5 && code.chars().all(|c| c.is_ascii_alphanumeric());
            (fits && image_type(kind).is_some()).then(|| (code.to_uppercase(), name.clone()))
        })
        .collect()
}

fn image_type(extension: &str) -> Option<&'static str> {
    match extension.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "svg" => Some("image/svg+xml"),
        "webp" => Some("image/webp"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        _ => None,
    }
}

/// Only names that `logos` lists are opened, so no other file can be asked for.
fn logo(path: &str) -> Option<Page> {
    let wanted = path.strip_prefix("/logos/")?;
    let name = logos().into_values().find(|name| name == wanted)?;
    let kind = image_type(name.rsplit_once('.')?.1)?;
    Some((200, kind, std::fs::read(Path::new("logos").join(name)).ok()?))
}

pub fn serve(app: App, port: u16) -> Result<()> {
    let server = Server::http(("127.0.0.1", port)).map_err(|e| format!("port {port}: {e}"))?;
    println!("CricketMap is at http://localhost:{port}  (Ctrl+C to stop)");
    for request in server.incoming_requests() {
        // A browser that hangs up early is not our problem.
        let _ = answer(&app, request);
    }
    Ok(())
}

fn answer(app: &App, request: Request) -> std::io::Result<()> {
    if !matches!(request.method(), Method::Get | Method::Head) {
        return request.respond(Response::empty(405));
    }
    let (status, kind, body) = app.respond(request.url());
    let header = Header::from_bytes("Content-Type", kind).expect("a fixed header");
    request.respond(Response::from_data(body).with_status_code(status).with_header(header))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cricsheet::Outcome,
        state::tests::{ball, game},
    };

    #[test]
    fn finds_matches_and_refuses_the_rest() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("model/win.json");
        let app = App {
            matches: vec![game(vec![ball(0, 4)], vec![], Outcome::NoResult)],
            pars: vec![160.0],
            model: WinModel::load(&path).unwrap(),
            live: None,
        };
        assert_eq!(app.respond("/?x=1").0, 200);
        assert_eq!(app.respond("/api/match/1.json").0, 200);
        assert_eq!(app.respond("/api/match/nope.json").0, 404);
        assert_eq!(app.respond("/api/live.json?v=junk").2, br#"{"on":false}"#);
        assert_eq!(app.respond("/../Cargo.toml").0, 404);
        assert_eq!(app.respond("/logos/../Cargo.toml").0, 404);

        let folder = std::env::temp_dir().join(format!("cricket-map-{}", std::process::id()));
        assert_eq!(app.save(&folder).unwrap(), 1);
        let saved = std::fs::read(folder.join("api/match/1.json")).unwrap();
        assert_eq!(saved, app.respond("/api/match/1.json").2);
        assert!(folder.join("index.html").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
