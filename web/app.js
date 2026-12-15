'use strict';
// Draws one replay. Every number comes from the server; `shown` is how many balls are on screen,
// and nothing here reads a ball past it.

const FEATURED = '1426268'; // SRH v RCB, 15 April 2024
const BALL_MS = 800;
const LIVE_MS = 2000;
const $ = id => document.getElementById(id);

let logos = {};     // the user's own logo files, by team code
let list = [];      // every match, newest first
let replay = null;
let shown = 0;
let timer = null;
let player = null;  // { innings, name } of the open card
let tab = null;     // innings on the scorecard, or null to follow play
let loading = 0;
let live = null;       // the last answer from api/live, if this server follows a match
let watching = false;  // the match on screen is the live one

const escapes = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' };
const esc = text => String(text).replace(/[&<>"]/g, c => escapes[c]);
const percent = p => p > 0 && p < .01 ? '<1%' : p < 1 && p > .99 ? '>99%' : Math.round(p * 100) + '%';
const points = x => { const n = (x * 100).toFixed(1); return n === '0.0' || n === '-0.0' ? '0.0' : n > 0 ? '+' + n : n.replace('-', '−') };
const overs = balls => Math.floor(balls / 6) + '.' + balls % 6;
const rate = (runs, balls, per) => balls ? (runs / balls * per).toFixed(per === 6 ? 2 : 0) : '–';
const day = iso => new Date(iso + 'T00:00').toLocaleDateString('en-GB', { day: 'numeric', month: 'short', year: 'numeric' });
const used = b => replay.innings[b.innings].balls - b.balls_left;
const ballClass = b => 'ball ' + (b.wicket ? 'out' : b.boundary === 6 ? 'six' : b.boundary === 4 ? 'four' : b.total ? 'low' : '');

// ---------- the state of play after `shown` balls ----------

function soFar() {
  const state = [0, 1].map(() => ({ bat: new Map(), bowl: new Map(), pairs: new Map(), last: null }));
  for (const b of replay.balls.slice(0, shown)) {
    const s = state[b.innings];
    s.last = b;
    s.bat.set(b.batter, b.striker_line);
    s.bat.set(b.non_striker, b.partner_line);
    for (const [name, line] of b.out) s.bat.set(name, line);
    s.bowl.set(b.bowler, b.bowler_line);
    s.pairs.set(b.batter + '|' + b.bowler, { batter: b.batter, bowler: b.bowler, line: b.matchup });
  }
  return state;
}

// ---------- panels ----------

const plates = text => [...text].map(c => `<i${/\d/.test(c) ? '' : ' class="gap"'}>${c}</i>`).join('');

function drawBoard(state, now) {
  replay.teams.forEach((team, i) => {
    const last = state[i].last;
    const side = $('side-' + i);
    side.children[1].textContent = team.code;
    side.children[1].title = team.name;
    side.children[2].innerHTML = last ? plates(`${last.runs}/${last.wickets}`) : '';
    side.children[3].textContent = last ? `${overs(used(last))} overs` : now && now.innings === 0 || !now ? (i ? 'to bat' : '') : 'to bat';
  });
  $('situation').textContent = situation(now);
}

function situation(now) {
  const chasing = replay.teams[1].code;
  if (!now) return replay.toss;
  const next = replay.balls[shown], chase = replay.innings[1];
  if (!next && !replay.live) return replay.result;
  if (now.innings === 1) {
    return `${chasing} need ${Math.max(0, chase.target - now.runs)} from ${now.balls_left} balls`;
  }
  if (next ? next.innings === 1 : chase.target) return `${chasing} need ${chase.target} to win`;
  return `${rate(now.runs, used(now), 6)} an over`;
}

function drawLatest(now) {
  const mark = $('latest-mark');
  mark.className = now ? `${ballClass(now)} s${now.innings}` : 'ball empty';
  mark.textContent = now ? now.mark : '';
  $('latest-text').textContent = now ? now.text : replay.live ? 'Waiting for the first ball' : 'Press play to start';
  $('latest-who').textContent = now ? `${now.bowler} to ${now.batter}` : '';
  $('latest-impact').textContent = now ? `${replay.teams[now.innings].code} win chance ${points(now.impact)} pts` : '';
}

function drawMap(i) {
  const innings = replay.innings[i];
  const map = $('map-' + i);
  map.hidden = !innings;
  if (!innings) return;
  const count = Math.ceil(innings.balls / 6);
  const columns = Array.from({ length: count }, () => []);
  replay.balls.slice(0, shown).forEach((b, n) => { if (b.innings === i) columns[b.over]?.push([b, n]) });
  map.style.setProperty('--overs', count);
  map.innerHTML = columns.map(balls => {
    const cells = balls.map(([b, n]) => `<span class="${ballClass(b)}${n === shown - 1 ? ' now' : ''}" data-n="${n}">${b.mark}</span>`);
    while (cells.length < 6) cells.push('<span class="ball empty"></span>');
    return `<div class="over">${cells.join('')}</div>`;
  }).join('') + columns.map((balls, n) => {
    const runs = balls.length ? balls.reduce((sum, [b]) => sum + b.total, 0) : ' ';
    return `<div class="foot"><b>${runs}</b>${n + 1}</div>`;
  }).join('');
}

const nameButton = (innings, name) => `<button type="button" class="name" data-innings="${innings}" data-name="${esc(name)}">${esc(name)}</button>`;

function drawMiddle(state, now) {
  $('stand').textContent = now ? `Stand ${now.stand.runs} (${now.stand.balls})` : '';
  if (!now) { $('crease').innerHTML = '<tbody><tr><td>Nobody yet.</td></tr></tbody>'; return }
  const i = now.innings, { bat, bowl } = state[i];
  const batter = (name, note) => {
    const l = bat.get(name);
    return `<tr><td>${nameButton(i, name)}<small>${l.out ? esc(l.out) : note}</small></td><td><span class="score">${l.runs}</span> (${l.balls})</td><td>${rate(l.runs, l.balls, 100)}</td><td>${points(l.impact)}</td></tr>`;
  };
  const b = bowl.get(now.bowler);
  $('crease').innerHTML = `<thead><tr><th>Batting</th><th>Runs</th><th>Strike rate</th><th>Impact</th></tr></thead>
    <tbody>${batter(now.batter, 'faced the last ball')}${batter(now.non_striker, 'at the other end')}</tbody>
    <thead><tr><th>Bowling</th><th>Figures</th><th>Economy</th><th>Impact</th></tr></thead>
    <tbody><tr><td>${nameButton(i, now.bowler)}</td><td><span class="score">${b.wickets}/${b.runs}</span> (${overs(b.balls)})</td><td>${rate(b.runs, b.balls, 6)}</td><td>${points(b.impact)}</td></tr></tbody>`;
}

function drawScorecard(state, now) {
  const i = tab ?? (now ? now.innings : 0);
  $('tabs').innerHTML = replay.innings.map((_, n) =>
    `<button type="button" data-tab="${n}" aria-pressed="${n === i}">${replay.teams[n].code} batting</button>`).join('');
  const { bat, bowl } = state[i];
  if (!bat.size) { $('scorecard').innerHTML = '<tbody><tr><td>Yet to bat.</td></tr></tbody>'; return }
  $('scorecard').innerHTML = `<thead><tr><th>Batter</th><th>R</th><th>B</th><th>4s</th><th>6s</th></tr></thead><tbody>` +
    [...bat].map(([name, l]) => `<tr><td>${nameButton(i, name)}<small>${esc(l.out ?? 'not out')}</small></td><td><span class="score">${l.runs}</span></td><td>${l.balls}</td><td>${l.fours}</td><td>${l.sixes}</td></tr>`).join('') +
    `</tbody><thead><tr><th>Bowler</th><th>O</th><th>Dots</th><th>R</th><th>W</th></tr></thead><tbody>` +
    [...bowl].map(([name, l]) => `<tr><td>${nameButton(i, name)}</td><td>${overs(l.balls)}</td><td>${l.dots}</td><td>${l.runs}</td><td><span class="score">${l.wickets}</span></td></tr>`).join('') + '</tbody>';
}

/** A ball on a player's own strip. A partner's run-out is shown as the runs scored, not as their wicket. */
function ownBall(b, theirs) {
  const own = b.wicket && !theirs ? { ...b, wicket: false, mark: b.total || '•' } : b;
  return `<span class="${ballClass(own)}">${own.mark}</span>`;
}

/** Batting and bowling live in different innings, so the card looks in both. */
function drawCard(state) {
  $('card').hidden = !player;
  if (!player) return;
  $('card-name').textContent = player.name;
  const fact = (label, value) => `<div><b>${value}</b>${label}</div>`;
  const pairs = (rows, title, who) => `<table><thead><tr><th>${title}</th><th>Runs</th><th>Balls</th><th></th></tr></thead><tbody>${
    rows.map(p => `<tr><td>${esc(p[who])}</td><td>${p.line.runs}</td><td>${p.line.balls}</td><td>${p.line.out ? 'out' : ''}</td></tr>`).join('')}</tbody></table>`;
  let html = '';
  state.forEach((s, i) => {
    const bat = s.bat.get(player.name), bowl = s.bowl.get(player.name);
    const mine = [...s.pairs.values()];
    const strip = key => `<div class="strip s${i}">${replay.balls.slice(0, shown)
      .filter(b => b.innings === i && b[key] === player.name).map(b => key === 'batter' ? ownBall(b, b.out.some(([name]) => name === player.name)) : ownBall(b, b.matchup.out)).join('')}</div>`;
    if (bat) {
      html += `<div class="facts">${fact('runs', bat.runs)}${fact('balls', bat.balls)}${fact('strike rate', rate(bat.runs, bat.balls, 100))}${fact('fours', bat.fours)}${fact('sixes', bat.sixes)}${fact('impact, pts', points(bat.impact))}</div>`;
      html += strip('batter') + pairs(mine.filter(p => p.batter === player.name), 'Against', 'bowler');
    }
    if (bowl) {
      html += `<div class="facts">${fact('figures', `${bowl.wickets}/${bowl.runs}`)}${fact('overs', overs(bowl.balls))}${fact('economy', rate(bowl.runs, bowl.balls, 6))}${fact('dots', bowl.dots)}${fact('impact, pts', points(bowl.impact))}</div>`;
      html += strip('bowler') + pairs(mine.filter(p => p.bowler === player.name), 'Bowling to', 'batter');
    }
  });
  $('card-body').innerHTML = html || '<p>Nothing yet at this point in the match.</p>';
}

// ---------- charts ----------
// Both time charts share one axis: balls used in the first innings, then in the second.

const inningsStart = i => i ? replay.innings[0].balls : 0;
const matchBalls = () => replay.innings.reduce((sum, i) => sum + i.balls, 0);
const moment = b => inningsStart(b.innings) + used(b);
const LEFT = 40, RIGHT = 8;

function frame(svg, top, bottom) {
  const w = svg.clientWidth, h = svg.clientHeight;
  svg.setAttribute('viewBox', `0 0 ${w} ${h}`);
  return { w, h, y0: top, y1: h - bottom };
}

function timeScale(w) {
  const total = matchBalls();
  return t => LEFT + t / total * (w - LEFT - RIGHT);
}

function inningsLabels(x, h) {
  return replay.innings.map((inn, i) => {
    const a = inningsStart(i);
    const rule = i ? `<line class="grid" x1="${x(a)}" x2="${x(a)}" y1="0" y2="${h - 20}"/>` : '';
    return rule + `<text x="${(x(a) + x(a + inn.balls)) / 2}" y="${h - 3}" text-anchor="middle">${replay.teams[i].code} innings</text>`;
  }).join('');
}

function drawChance(balls) {
  const svg = $('chance'), { w, h, y0, y1 } = frame(svg, 8, 24);
  const x = timeScale(w), y = p => y1 - p * (y1 - y0);
  const trail = [[x(0), y(replay.start)], ...balls.map(b => [x(moment(b)), y(b.chance)])];
  const path = trail.map(p => p.map(v => v.toFixed(1)).join(' ')).join('L');
  const end = trail[trail.length - 1], half = y(.5);
  const area = `M${trail[0][0]} ${half}L${path}L${end[0]} ${half}Z`;
  const grid = [[1, replay.teams[0].code], [.5, '50%'], [0, replay.teams[1].code]].map(([p, label]) =>
    `<line class="grid" x1="${LEFT}" x2="${w - RIGHT}" y1="${y(p)}" y2="${y(p)}"/><text x="${LEFT - 7}" y="${y(p) + 5}" text-anchor="end">${label}</text>`).join('');
  const wickets = balls.filter(b => b.wicket).map(b => `<circle class="wicket" r="4.5" cx="${x(moment(b))}" cy="${y(b.chance)}"/>`).join('');
  svg.innerHTML = `<defs><clipPath id="above"><rect width="${w}" height="${half}"/></clipPath><clipPath id="below"><rect y="${half}" width="${w}" height="${h}"/></clipPath></defs>
    ${grid}${inningsLabels(x, h)}
    <path class="wash fill-0" clip-path="url(#above)" d="${area}"/><path class="wash fill-1" clip-path="url(#below)" d="${area}"/>
    <path class="trace" d="M${path}"/>${wickets}<line class="cross" y1="${y0}" y2="${y1}" visibility="hidden"/>`;
  const p = balls.length ? balls[balls.length - 1].chance : replay.start;
  $('chance-now').innerHTML = [p, 1 - p].map((v, i) => `<span class="key s${i}">${replay.teams[i].code} ${percent(v)}</span>`).join('');
  svg.setAttribute('aria-label', `Win chance: ${$('chance-now').textContent}`);
}

function drawMomentum(balls) {
  const svg = $('momentum'), { w, h, y0, y1 } = frame(svg, 4, 22);
  const x = timeScale(w), middle = (y0 + y1) / 2;
  // The scale is fixed so that bars do not shrink later and give away a big swing to come.
  const y = v => middle - Math.max(-1, Math.min(1, v / .5)) * (middle - y0);
  const wide = Math.max(1, x(1) - x(0) - (w > 700 ? 1 : 0));
  svg.innerHTML = `<line class="grid" x1="${LEFT}" x2="${w - RIGHT}" y1="${middle}" y2="${middle}"/>
    <text x="${LEFT - 7}" y="${y0 + 12}" text-anchor="end">+50</text><text x="${LEFT - 7}" y="${y1}" text-anchor="end">−50</text>${inningsLabels(x, h)}` +
    balls.map(b => {
      const a = y(b.momentum);
      return `<rect class="fill-${b.momentum >= 0 ? 0 : 1}" x="${(x(moment(b)) - wide).toFixed(1)}" width="${wide.toFixed(1)}" y="${Math.min(a, middle).toFixed(1)}" height="${Math.abs(a - middle).toFixed(1)}"/>`;
    }).join('') + `<line class="cross" y1="${y0}" y2="${y1}" visibility="hidden"/>`;
  const v = balls.length ? balls[balls.length - 1].momentum : 0;
  svg.setAttribute('aria-label', `Momentum: ${points(v)} points to ${replay.teams[0].code} over the last three overs`);
}

function drawRuns(balls) {
  const svg = $('runs'), { w, h, y0, y1 } = frame(svg, 10, 24);
  const most = Math.max(200, ...balls.map(b => b.runs), balls.some(b => b.innings) ? replay.innings[1].target : 0);
  const top = Math.ceil(most / 50) * 50;
  const longest = Math.max(...replay.innings.map(i => i.balls));
  const x = n => LEFT + n / longest * (w - LEFT - 34), y = r => y1 - r / top * (y1 - y0);
  const step = top > 200 ? 100 : 50;
  let html = '';
  for (let r = 0; r <= top; r += step) html += `<line class="grid" x1="${LEFT}" x2="${w}" y1="${y(r)}" y2="${y(r)}"/><text x="${LEFT - 7}" y="${y(r) + 5}" text-anchor="end">${r}</text>`;
  for (let o = 5; o * 6 <= longest; o += 5) html += `<text x="${x(o * 6)}" y="${h - 4}" text-anchor="middle">${o}${o === 5 ? ' overs' : ''}</text>`;
  replay.innings.forEach((_, i) => {
    const mine = balls.filter(b => b.innings === i);
    if (!mine.length) return;
    const last = mine[mine.length - 1];
    html += `<path class="trace stroke-${i}" d="M${[`${x(0)} ${y(0)}`, ...mine.map(b => `${x(used(b)).toFixed(1)} ${y(b.runs).toFixed(1)}`)].join('L')}"/>` +
      mine.filter(b => b.wicket).map(b => `<circle class="dot fill-${i}" r="4.5" cx="${x(used(b))}" cy="${y(b.runs)}"/>`).join('');
    // The final totals can sit close together, so only the innings in play is labelled.
    if (last === balls[balls.length - 1]) html += `<text x="${x(used(last)) + 7}" y="${y(last.runs) + 5}">${last.runs}</text>`;
  });
  svg.innerHTML = html;
  $('runs-key').innerHTML = replay.innings.map((_, i) => `<span class="key s${i}">${replay.teams[i].code}</span>`).join('') + '<small>dots are wickets</small>';
  svg.setAttribute('aria-label', 'Running total by over for each side. The scorecard has the same figures.');
}

// ---------- everything ----------

function draw() {
  const balls = replay.balls.slice(0, shown), now = balls[balls.length - 1], state = soFar();
  drawBoard(state, now);
  drawLatest(now);
  drawMap(0);
  drawMap(1);
  drawMiddle(state, now);
  drawCard(state);
  drawScorecard(state, now);
  drawChance(balls);
  drawMomentum(balls);
  drawRuns(balls);
  $('seek').value = shown;
  $('over').textContent = now ? `${replay.teams[now.innings].code} ${overs(used(now))}` : 'Start';
  $('tip').hidden = true;
  $('play').disabled = atLiveEnd();
  drawLive();
}

function go(n) {
  shown = Math.max(0, Math.min(replay.balls.length, n));
  if (shown === replay.balls.length) pause();
  draw();
  history.replaceState(null, '', watching ? '#live' : `#${replay.id}/${shown}`);
}

function play() {
  if (shown === replay.balls.length) shown = 0;
  clearInterval(timer);
  timer = setInterval(() => go(shown + 1), BALL_MS / $('speed').value);
  $('play').textContent = 'Pause';
}

function pause() {
  clearInterval(timer);
  timer = null;
  $('play').textContent = 'Play';
}

async function getJson(url) {
  const answer = await fetch(url);
  if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
  return answer.json();
}

function fail(text) {
  pause();
  $('problem').textContent = text;
  $('problem').hidden = false;
  document.querySelector('main').hidden = $('controls').hidden = true;
}

async function open(id, at = 0) {
  pause();
  watching = false;
  const turn = ++loading;
  let next;
  try { next = await getJson(`api/match/${encodeURIComponent(id)}.json`) }
  catch { if (turn === loading) fail('That match could not be loaded. Check that CricketMap is still running, then reload.'); return }
  if (turn !== loading) return; // another match was picked meanwhile
  player = tab = null;
  show(next, at);
}

/** Puts a replay on screen. The open card and the scorecard tab stay as they are. */
function show(next, at) {
  replay = next;
  dress();
  $('problem').hidden = true;
  document.querySelector('main').hidden = $('controls').hidden = false;
  $('seek').max = replay.balls.length;
  $('about').textContent = [day(replay.date), replay.stage, replay.venue, replay.rain_adjusted && 'rain-adjusted'].filter(Boolean).join(', ');
  document.title = `${watching ? 'Live: ' : ''}${replay.teams.map(t => t.code).join(' v ')}, ${day(replay.date)} – CricketMap`;
  go(at);
}

/** Puts the two sides in their colours. */
function dress() {
  const codes = replay.teams.map(t => t.code), colors = teamColors(codes);
  colors.forEach((color, i) => {
    document.documentElement.style.setProperty('--side-' + i, color);
    document.documentElement.style.setProperty('--on-' + i, inkOn(color));
    const file = logos[codes[i]];
    $('side-' + i).children[0].innerHTML = file ? `<img src="logos/${esc(file)}" alt="">` : badge(codes[i], color);
  });
}

// ---------- a live match ----------

const atLiveEnd = () => watching && replay.live && shown === replay.balls.length;

function watch() {
  if (!live?.replay) return;
  pause();
  loading++; // a past match still on its way is no longer wanted
  watching = true;
  player = tab = null;
  // Picking any past match should count as a change, even the one that was listed last.
  $('match').insertAdjacentHTML('afterbegin', '<option value="" selected disabled hidden>Past matches</option>');
  show(live.replay, live.replay.balls.length);
}

async function pollLive() {
  try {
    const news = await getJson('api/live.json' + (live?.replay ? '?v=' + live.version : ''));
    if (!news.on) { live = null; return drawLive() }
    const old = live?.replay;
    live = { ...news, replay: news.replay ?? old ?? null };
    if (watching && news.replay) {
      // Whoever is at the newest ball stays there; whoever scrolled back is left alone.
      const following = shown === replay.balls.length;
      const playing = timer !== null;
      show(live.replay, following ? live.replay.balls.length : shown);
      if (playing && shown < replay.balls.length) play();
    }
  } catch {
    if (live) live.lost = true;
  }
  drawLive();
  if (live && !(live.finished && !live.lost)) setTimeout(pollLive, LIVE_MS);
}

function drawLive() {
  $('live-bar').hidden = !live;
  if (!live) return;
  const behind = watching ? replay.balls.length - shown : 0;
  $('live').disabled = !live.replay;
  $('live').setAttribute('aria-pressed', watching && !behind);
  $('live').textContent = live.finished ? 'Latest' : 'Live';
  const [a, b] = live.replay ? live.replay.teams.map(t => t.code) : [];
  const note = live.lost ? 'Lost contact with CricketMap. This is the last score it gave.'
    : live.failing ? `The score feed is not answering. ${live.replay ? `This score is ${Math.round(live.age / 10) * 10} seconds old.` : 'Still trying.'}`
    : !live.replay ? 'Waiting for the match to be listed.'
    : behind ? `${behind} ${behind === 1 ? 'ball' : 'balls'} behind.`
    : live.finished ? `${a} v ${b} has finished.`
    : watching ? 'Following every ball.' : `${a} v ${b} is being played now.`;
  const text = (live.simulated ? 'Simulation of a past match. ' : '') + note + (live.unfamiliar ? ' The win chance was learned from the IPL only, so it is a rough guide here.' : '');
  if ($('live-note').textContent !== text) $('live-note').textContent = text;
}

$('live').onclick = watch;

// ---------- picking a match ----------

const option = (value, text, chosen) => `<option value="${esc(value)}"${chosen ? ' selected' : ''}>${esc(text)}</option>`;

function fillPicker(one, two, id) {
  const all = [...new Set(list.flatMap(m => m.teams))].sort();
  const rivals = [...new Set(list.filter(m => m.teams.includes(one)).flatMap(m => m.teams))].filter(t => t !== one).sort();
  if (!rivals.includes(two)) two = rivals[0];
  $('team-1').innerHTML = all.map(t => option(t, t, t === one)).join('');
  $('team-2').innerHTML = rivals.map(t => option(t, t, t === two)).join('');
  const games = list.filter(m => m.teams.includes(one) && m.teams.includes(two));
  const pick = games.find(m => m.id === id) ?? games[0];
  $('match').innerHTML = games.map(m => option(m.id, `${day(m.date)}, ${m.stage}`, m === pick)).join('');
  return pick.id;
}

async function start() {
  try { [list, logos] = await Promise.all([getJson('api/matches.json'), getJson('api/logos.json')]) }
  catch { return fail('The match list could not be loaded. Check that CricketMap is still running, then reload.') }
  const [id, at] = location.hash.slice(1).split('/');
  await pollLive();
  const wanted = list.find(m => m.id === id) ?? list.find(m => m.id === FEATURED) ?? list[0];
  if (!wanted) return fail('No matches found. Run “cricket-map fetch”, then start it again.');
  fillPicker(...wanted.teams, wanted.id);
  if (live?.replay && (id === 'live' || !id)) return watch();
  await open(wanted.id, wanted.id === id ? Number(at) || 0 : 0);
  if (replay && shown === 0 && !matchMedia('(prefers-reduced-motion: reduce)').matches) play();
}

$('picker').onsubmit = e => e.preventDefault();
$('team-1').onchange = $('team-2').onchange = () => open(fillPicker($('team-1').value, $('team-2').value));
$('match').onchange = e => open(e.target.value);

// ---------- controls ----------

$('play').onclick = () => timer ? pause() : play();
$('speed').onchange = () => { if (timer) play() };
$('back').onclick = () => { pause(); go(shown - 1) };
$('next').onclick = () => { pause(); go(shown + 1) };
$('seek').oninput = e => { pause(); go(+e.target.value) };
$('card-close').onclick = () => { player = null; draw() };

addEventListener('keydown', e => {
  if (!replay || e.ctrlKey || e.metaKey || e.altKey || e.target.closest('select, input')) return;
  if (e.key === 'ArrowLeft') $('back').click();
  else if (e.key === 'ArrowRight') $('next').click();
  else if (e.key === 'Escape' && player) $('card-close').click();
  else if (e.key === ' ' && !e.target.closest('button, a')) { e.preventDefault(); $('play').click() }
});

// Panels are redrawn on every ball, so pointerdown is used: a click could lose its target half way.
addEventListener('pointerdown', e => {
  const cell = e.target.closest('[data-n]');
  if (cell) { pause(); go(+cell.dataset.n + 1) }
});
$('right').addEventListener('click', e => {
  const name = e.target.closest('.name'), side = e.target.closest('[data-tab]');
  if (name) {
    player = { name: name.dataset.name };
    draw();
    $('card').scrollIntoView({ block: 'nearest' });
  }
  if (side) { tab = +side.dataset.tab; draw() }
});

// ---------- hovering ----------

function tip(e, b) {
  const box = $('tip');
  box.innerHTML = `<b>${esc(b.text)}</b>${esc(b.bowler)} to ${esc(b.batter)}<br>${replay.teams[b.innings].code} ${b.runs}/${b.wickets} after ${overs(used(b))}<br>` +
    `${replay.teams[0].code} ${percent(b.chance)}, ${replay.teams[1].code} ${percent(1 - b.chance)}<br>Impact ${points(b.impact)}, momentum ${points(b.momentum)} to ${replay.teams[0].code}`;
  box.hidden = false;
  box.style.left = Math.max(4, Math.min(innerWidth - box.offsetWidth - 4, e.clientX + 14)) + 'px';
  box.style.top = Math.max(4, e.clientY - box.offsetHeight - 12) + 'px';
}

/** The last ball shown at or before the pointer, or the first one. */
function ballAt(svg, e) {
  const box = svg.getBoundingClientRect();
  const t = (e.clientX - box.left - LEFT) / (box.width - LEFT - RIGHT) * matchBalls();
  const balls = replay.balls.slice(0, shown);
  return balls.findLast(b => moment(b) <= t + .5) ?? balls[0];
}

for (const id of ['chance', 'momentum']) {
  const svg = $(id);
  svg.addEventListener('pointermove', e => {
    const b = ballAt(svg, e);
    if (!b) return;
    const cross = svg.querySelector('.cross'), at = timeScale(svg.clientWidth)(moment(b));
    cross.setAttribute('x1', at);
    cross.setAttribute('x2', at);
    cross.setAttribute('visibility', 'visible');
    tip(e, b);
  });
  svg.addEventListener('pointerleave', () => { svg.querySelector('.cross')?.setAttribute('visibility', 'hidden'); $('tip').hidden = true });
  svg.addEventListener('click', e => { const b = ballAt(svg, e); if (b) { pause(); go(replay.balls.indexOf(b) + 1) } });
}
for (const id of ['map-0', 'map-1']) {
  $(id).addEventListener('pointermove', e => {
    const cell = e.target.closest('[data-n]');
    if (cell) tip(e, replay.balls[cell.dataset.n]); else $('tip').hidden = true;
  });
  $(id).addEventListener('pointerleave', () => { $('tip').hidden = true });
}
addEventListener('resize', () => { if (replay) draw() });

start();
