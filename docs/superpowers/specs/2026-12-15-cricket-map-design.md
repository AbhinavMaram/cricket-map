# CricketMap design

**Intent.** Live cricket analytics you can play through and click, in Rust, on real matches.

**Goals**
- Replay any IPL match ball by ball. Opens on SRH v RCB, 15 April 2024 (287 v 262).
- Every panel uses only what was known at that ball.
- A win-chance model trained in Rust, with honest held-out scores.
- One program: `cargo run --release` serves the page on localhost.

**Non-goals.** Video, wagon wheels, pitch maps, fielding positions (Cricsheet has none), super-over replay.

**Approaches.** (1) Real ball-by-ball data, no positions: picked. (2) Simulated match with moving fielders: livelier to look at, but its analytics would mean nothing.

**Decisions**
- Centre of the page is the *ball map*: every ball of both innings, in over columns, clickable.
- Sides wear team colours (changed on request; they were a fixed pair at first). Every pairing was measured, and where two first colours are too alike one side wears its second. SRH orange and RCB red turned out to be far enough apart.
- Badges are original drawings. Official logos are not shipped; the user can add files in `logos/`.
- Split by season: train 2008-2021, tune 2022-2023, test 2024-2026. Matches are never split.
- Candidates: logistic regression and gradient-boosted trees. Trees are used only if their tuning log loss is better with a 95 % match-bootstrap interval that excludes zero; otherwise the smoother logistic model wins.
- The chosen model is refitted on 2008-2023. The featured match is therefore unseen.
- Ties, no-results and D/L matches are left out of training. They can still be replayed.
- Ball impact = change in the batting side's win chance. Momentum = net change over the last 18 deliveries.

**Edge cases.** Wides/no-balls are not legal balls; retired hurt is not a wicket; byes are not charged to the bowler; miscounted overs; reduced targets; renamed teams; one-innings matches.

## Live mode (added later the same day)

- **Approved:** build live mode against a simulated feed first; connect a real provider once there is an account.
- A server thread polls a `Feed` and rebuilds the whole replay each time, so scorer corrections need no special case. Adding only new balls was rejected for that reason.
- The page polls `/api/live.json`; the replay is sent only when its version changes.
- The API key belongs on the server. Feed errors are never shown or logged in full, because an address can contain the key.
- A simulation uses the model that has not seen its result. A real feed should use `model/live.json`.
- **Provider:** Sportmonks, chosen by the user. Ball order comes from their ball number, not their id: their demo match lists the two innings interleaved. Only T20s are accepted.

## Website (added later)

- GitHub Pages cannot run the server, so `site` saves every answer the server would give as a file. The page is the same in both places; addresses are relative, and data files end in `.json` so that the host compresses them.
