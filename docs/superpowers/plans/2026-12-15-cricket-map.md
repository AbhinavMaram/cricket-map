# CricketMap implementation plan

**Spec:** ../specs/2026-12-15-cricket-map-design.md

| # | File | Does | Proved by |
| --- | --- | --- | --- |
| 1 | `src/cricsheet.rs` | Parse Cricsheet JSON and the zip into `Match` | unit tests; `cricket-map check` recomputes every result |
| 2 | `src/state.rs` | Score state before and after each ball, par score | unit tests for extras, wickets, short overs, targets |
| 3 | `src/logistic.rs`, `src/trees.rs`, `src/metrics.rs` | Models and scores | recover known patterns on made-up data |
| 4 | `src/train.rs`, `src/model.rs` | Season split, selection, saved model | printed report; terminal states are certain |
| 5 | `src/replay.rs` | Per-ball view: win chance, impact, running player figures | no-look-ahead test: cutting the match short changes nothing earlier |
| 6 | `src/server.rs`, `web/` | Page and JSON on 127.0.0.1 | browser run |

**Review focus:** retired hurt, tie + super over, no-result, D/L target, unknown match id.
