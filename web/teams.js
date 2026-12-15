'use strict';
// Team colours and badges. The colours are close to each side's kit, lightened where needed to show on
// the dark page. The badges are drawn for this project and are not the teams' own logos.
//
// `yields`: against these sides the first colours are too alike, in normal or colour-blind vision
// (OKLab distance under 15, or under 8 simulated), so this team wears its second colour.

const TEAMS = {
  SRH: { colors: ['#ff8a1f', '#f4d0a8'], mark: 'sun' },
  RCB: { colors: ['#d8202f', '#c9a45c'], mark: 'crown' },
  CSK: { colors: ['#f7d21e', '#4a86d8'], mark: 'paw' },
  MI: { colors: ['#2f7fd6', '#d9b25f'], mark: 'waves' },
  KKR: { colors: ['#8a5bd0', '#e0b64a'], mark: 'swords', yields: ['MI'] },
  RR: { colors: ['#ec4c9a', '#4f7fe0'], mark: 'gem', yields: ['RCB'] },
  DC: { colors: ['#3b78e7', '#ef4b4b'], mark: 'star', yields: ['MI', 'KKR'] },
  PBKS: { colors: ['#e0393e', '#c9ced6'], mark: 'stripes', yields: ['RCB', 'RR'] },
  GT: { colors: ['#5f7fa8', '#d8bd7a'], mark: 'kite', yields: ['MI', 'KKR', 'RR', 'DC'] },
  LSG: { colors: ['#27b3d6', '#f08a3c'], mark: 'wings', yields: ['MI', 'GT'] },
  DEC: { colors: ['#8fa3c4', '#d9b25f'], mark: 'bolt', yields: ['RR', 'GT', 'LSG', 'PWI'] },
  GL: { colors: ['#f2762e', '#8fb6e8'], mark: 'kite', yields: ['SRH', 'PBKS'] },
  RPS: { colors: ['#b455b8', '#e9a6d8'], mark: 'star', yields: ['MI', 'KKR', 'RR', 'DC', 'GT'] },
  PWI: { colors: ['#2fb5a8', '#c9ced6'], mark: 'swords', yields: ['RR', 'LSG'] },
  KTK: { colors: ['#9a62d8', '#f2953a'], mark: 'waves', yields: ['MI', 'KKR', 'DC', 'GT', 'RPS'] },
};
const NEUTRAL = ['#d98a00', '#3d8fe0']; // sides without an entry: bats first, then chases

const MARKS = {
  sun: '<circle cx="24" cy="21" r="6"/><path d="M24 6v6M13 10l4 5M35 10l-4 5M7 20h7M41 20h-7" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"/>',
  crown: '<path d="M11 24V11l7 6 6-9 6 9 7-6v13z"/>',
  paw: '<ellipse cx="24" cy="21" rx="7" ry="5.5"/><circle cx="14" cy="15" r="3"/><circle cx="20.5" cy="10" r="3"/><circle cx="27.5" cy="10" r="3"/><circle cx="34" cy="15" r="3"/>',
  waves: '<path d="M9 12q5-5 10 0t10 0 10 0M9 20q5-5 10 0t10 0 10 0" fill="none" stroke="currentColor" stroke-width="3.5" stroke-linecap="round"/>',
  swords: '<path d="M13 8l20 17M35 8L15 25M12 20l7 7M36 20l-7 7" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"/>',
  gem: '<path d="M16 8h16l6 7-14 12L10 15z"/>',
  star: '<path d="M24 6l3.8 7.2 8 1.3-5.7 5.8 1.2 8L24 24.7l-7.3 3.6 1.2-8-5.7-5.8 8-1.3z"/>',
  stripes: '<path d="M11 25L22 8h5L16 25zM21 25L32 8h5L26 25z"/>',
  kite: '<path d="M24 5l10 11-10 11-10-11z"/>',
  wings: '<path d="M24 25L8 9q10 0 16 8 6-8 16-8z"/>',
  bolt: '<path d="M27 5L14 18h8l-3 9 14-14h-8z"/>',
};

/** Colours for the side batting first and the side chasing. */
function teamColors(codes) {
  return codes.map((code, i) => {
    const team = TEAMS[code];
    // One known side against an unknown one would risk a clash nobody has checked.
    if (!team || !TEAMS[codes[1 - i]]) return NEUTRAL[i];
    return team.colors[team.yields?.includes(codes[1 - i]) ? 1 : 0];
  });
}

/** Black or white, whichever reads better on the colour. */
function inkOn(color) {
  const [r, g, b] = [1, 3, 5].map(i => (parseInt(color.slice(i, i + 2), 16) / 255) ** 2.2);
  const light = .2126 * r + .7152 * g + .0722 * b;
  return (light + .05) / .054 > 1.05 / (light + .05) ? '#0a100d' : '#ffffff';
}

/** A shield in the team's colours. `color` is the one it wears in this match. */
function badge(code, color) {
  const team = TEAMS[code], ink = inkOn(color);
  const rim = team ? team.colors.find(c => c !== color) : '#ece6d2';
  const mark = team ? `<g fill="${ink}" color="${ink}">${MARKS[team.mark]}</g>` : '';
  return `<svg viewBox="0 0 48 56" aria-hidden="true"><path d="M3 3h42v29q0 14-21 21Q3 46 3 32z" fill="${color}" stroke="${rim}" stroke-width="3" stroke-linejoin="round"/>${mark}` +
    `<text x="24" y="${team ? 42 : 32}" text-anchor="middle" fill="${ink}" textLength="${code.length > 3 ? 25 : 22}" lengthAdjust="spacingAndGlyphs">${code.slice(0, 4).replace(/[<&]/g, '')}</text></svg>`;
}
