# CricketMap

[![Built with Rust](https://img.shields.io/badge/built_with-Rust-b7410e?logo=rust&logoColor=white)](https://www.rust-lang.org) [![1,243 IPL matches](https://img.shields.io/badge/IPL_matches-1%2C243-ff8a1f)](https://cricsheet.org/downloads/) [![Data from Cricsheet](https://img.shields.io/badge/data-Cricsheet-2f7fd6)](https://cricsheet.org) [![Live scores from Sportmonks](https://img.shields.io/badge/live_scores-Sportmonks-27b3d6)](#live-matches)

Replay any IPL match ball by ball, with live analytics, in one Rust program. It opens on Sunrisers Hyderabad v Royal Challengers Bengaluru, 15 April 2024: 287 plays 262.

![SRH defend 118 against MI, replayed ball by ball](docs/srh-vs-mi.gif)

*SRH defend 118 against Mumbai Indians. Also: [SRH v RCB, 287 plays 262](docs/srh-vs-rcb.gif).*

**[Open CricketMap](https://abhinavmaram.github.io/cricket-map/)** in your browser, with nothing to install. To follow live matches, run it yourself.

## Run it

You need a current [Rust](https://rustup.rs) (built with 1.100), and `curl` for the first download.

```
cargo run --release
```

Open <http://localhost:8017>. The first run downloads about 5 MB of match data. The page is served to your own computer only.

| Command | Does |
| --- | --- |
| `cargo run --release -- serve --port 9000` | use another port |
| `cargo run --release -- site` | save the replays as a website that needs no server |
| `cargo run --release -- live` | list or follow live matches (needs a Sportmonks token) |
| `cargo run --release -- simulate` | follow a past match as if it were live |
| `cargo run --release -- fetch` | get the latest matches |
| `cargo run --release -- check` | replay every match and compare with the recorded result |
| `cargo run --release -- train --test` | refit the models and print their scores |
| `cargo test` | run the tests; no match data needed |

Space plays and pauses, the arrow keys step one ball, and a ball's place is kept in the address, so a moment can be bookmarked.

## What it shows

- **Ball map.** Every ball by over, both innings. Click one to go there.
- **Win chance**, from a model trained on earlier seasons.
- **Impact.** How much a ball moved the batting side's win chance, in percentage points. Batters and bowlers collect the impact of the balls they were part of.
- **Momentum.** The net change in win chance over the last 18 deliveries.
- **Player card.** Click a name for their figures, every ball, and each batter-bowler contest, up to the current ball.

Nothing on screen uses a later ball. A test cuts a match short and checks that the earlier rows stay identical. The exception is a reduced target, described below.

## Team colours and logos

Each IPL side has its own colours. Where two sides look too alike, in normal or colour-blind vision, one of them wears its second colour: Punjab turn silver against Bengaluru, for example. Other teams get a neutral amber and blue.

The badges are drawn for this project. They are not the official logos, which belong to the franchises. To use your own files, make a `logos` folder here and name each file by team code, such as `logos/SRH.png` or `logos/RCB.svg`, then reload. Git ignores the folder.

## Website

Every push to `main` runs the tests, downloads the latest Cricsheet data, and publishes the replays on GitHub Pages (`.github/workflows/deploy.yml`). To pick up new matches without a push, run **Deploy** from the Actions tab. The website has past matches only: live matches need the program running, and a private token.

## Live matches

Live scores come from [Sportmonks](https://www.sportmonks.com/cricket-api/), with your own API token. Their free plan covers T20 internationals, the Big Bash League and the CSA T20 Challenge; the IPL needs a paid plan.

Save the token once in PowerShell, then open a new terminal:

```
[Environment]::SetEnvironmentVariable('SPORTMONKS_TOKEN', (Read-Host 'Sportmonks token'), 'User')
```

```
cargo run --release -- live          # what is on now, with ids
cargo run --release -- live 12345    # follow one
```

**Not yet tried on a match in progress.** The adapter was checked against the one full match Sportmonks publishes ([demo files](https://docs.sportmonks.com/v2/cricket-api/demo-response-files)): it gives the same totals, wickets and overs as they do. If the balls of a live match ever disagree with their total, the terminal says so. The last answer is kept in `data/live/`, and `live --file PATH` opens it again.

To see live mode without a token, `simulate` plays a past match through the same path:

```
cargo run --release -- simulate
cargo run --release -- simulate 981019 --every 2
```

- The server asks for the score every 10 seconds, about 360 requests an hour of the 2,000 allowed.
- At the newest ball, the page follows the match. Scroll back and it stays where you are and counts how far behind you are. **Live** takes you back.
- The whole match is rebuilt on every update, so a ball the scorer corrects later is corrected here too.
- If the feed stops answering, the last score stays up with its age, and the server keeps trying, more slowly.
- The token is sent only to Sportmonks. It never reaches the page, the terminal output or another program's command line.
- Only T20 matches. Outside the IPL the win chance is a rough guide, and the page says so.

Another provider can be added by implementing `Feed` in `src/live.rs`.

## The win-chance model

Two ridge logistic regressions, one for setting a total and one for chasing, written from scratch in Rust. They see runs, wickets, balls left, the target, and the average of the last 60 first-innings totals before that day.

Seasons are split, never matches: 2008-2021 to train, 2022-2023 to tune, 2024-2026 to test. The shipped model is refitted on 2008-2023, so it has not seen the featured match.

| Test seasons, 211 matches | AUC | Log loss | Brier |
| --- | --- | --- | --- |
| **First innings** (26,303 balls) | | | |
| Logistic, used | 0.723 | 0.629 | 0.2198 |
| Boosted trees | 0.560 | 0.724 | 0.2622 |
| Always guess the training average | 0.500 | 0.688 | 0.2475 |
| **Second innings** (24,271 balls) | | | |
| Logistic, used | 0.920 | 0.384 | 0.1228 |
| Boosted trees | 0.862 | 0.471 | 0.1586 |
| Always guess the training average | 0.500 | 0.691 | 0.2491 |

- **The simpler model was chosen before the test.** On the tuning seasons the two were level (first innings +0.0000, 95 % -0.0266 to +0.0273; second +0.0116, -0.0064 to +0.0305), and the rule was to keep the logistic model unless the trees were clearly better. Intervals resample whole matches.
- **The trees fell apart on the test seasons.** A likely reason is that scoring has risen past anything in training, and trees cannot extend a trend.
- **Refitting before each season helps a little.** `model/live.json` is for real live matches and is fitted on every season. It has no untouched season to be tested on, so the same approach was scored by refitting before each of 2024, 2025 and 2026. Log loss fell from 0.629 to 0.620 in the first innings (95 % of the difference: -0.0148 to -0.0042) and from 0.384 to 0.370 in the second (-0.0207 to -0.0080).
- **It underrates chasing sides in recent seasons.** Chases given 65 % were won 83 % of the time, and first-innings chances run high to match. This was found on the test seasons, so it is reported and not tuned away. Refitting barely changes it: those chases were still won 82 % of the time.

## Limitations

- The model knows the score, not the players, pitch, dew or who is still to bat.
- Balls from one match share a result, so 24,271 balls are closer to 211 independent samples than they look.
- Impact gives the whole change to both the batter and the bowler, including byes and run-outs. Once a match is nearly decided, even good batting earns little.
- In a rain-adjusted match the chase uses the final revised target from its first ball, and the first innings is treated as a full 20 overs. These matches are not used for training.
- Super overs are named in the result but not replayed.
- Checked against the recorded result: 1,211 of 1,211 matches. Rain-adjusted matches, no-results and one-innings matches are not in that count.

## How it works

`cricsheet.rs` reads the data, `state.rs` tracks the score, `logistic.rs` and `trees.rs` are the models, `train.rs` splits and scores, `replay.rs` builds one row per ball, `live.rs` follows a match in progress, `sportmonks.rs` reads the live feed, and `server.rs` serves it to the plain JavaScript page in `web/`.

## Credit

Match data: [Cricsheet](https://cricsheet.org/), under the [Open Data Commons Attribution License 1.0](https://opendatacommons.org/licenses/by/1-0/). Font: Barlow Condensed, under the SIL Open Font License (`web/fonts`).
