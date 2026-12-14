// Renders /api/board. All data goes in through textContent, never as markup.
const REPO = 'https://github.com/hffgzktbcc-blip/ounce-core';
const ENGINE = { interpreter: 'interpreter', tier3: 'tier-3', 'native-jit': 'native-jit', unknown: 'not recorded' };
const ICON = { runs: '✓', partial: '◐', fails: '✕', unknown: '?' };

function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
  node.append(...children.filter((c) => c !== null && c !== ''));
  return node;
}
const link = (href, text) => el('a', { href, rel: 'noreferrer' }, text);
const badge = (status) => el('span', { class: `badge ${status}` }, el('span', { 'aria-hidden': 'true' }, ICON[status]), ` ${status}`);
const day = (date) => date?.slice(0, 10) ?? 'unknown';
const commit = (sha) => (sha ? link(`${REPO}/commit/${sha}`, sha.slice(0, 7)) : 'unknown');
const list = (items) => (items.length ? el('ul', {}, ...items.map((i) => el('li', {}, i))) : 'unknown');

function timing(t) {
  if (!t) return 'unknown';
  if (t.ratio !== null) return `${t.ratio.toFixed(1)}× native (${t.run_seconds} s)`;
  return el('span', {}, `${t.run_seconds} s`, el('small', {}, ` (${ENGINE[t.engine]}; native unknown)`));
}

const describe = (r) => `${r.status}, ${ENGINE[r.engine]}, ${r.env}, ${r.commit_sha || 'commit unknown'}, ${day(r.checked_at)}`;

// One lane per (engine, environment); one column per (date, commit), oldest first.
function history(rows) {
  if (!rows.length) return 'none';
  const column = (r) => `${r.checked_at} ${r.commit_sha}`;
  const columns = [...new Set(rows.map(column))];
  const lanes = new Map();
  for (const r of rows) {
    const name = `${r.engine} · ${r.env}`;
    lanes.set(name, [...(lanes.get(name) ?? []), r]);
  }
  return el('div', { class: 'history', role: 'img', 'aria-label': `History: ${rows.map(describe).join('; ')}` },
    ...[...lanes].map(([name, lane]) =>
      el('div', { class: 'lane', title: name }, ...columns.map((c) => {
        const r = lane.find((x) => column(x) === c);
        return el('span', r ? { class: `mark ${r.status}`, title: describe(r) } : { class: 'mark none' });
      }))));
}

function details(w) {
  const rows = [...w.history].reverse().map((r) => el('li', {},
    badge(r.status), ' ', el('b', {}, ENGINE[r.engine]), ` · ${r.env} · `, commit(r.commit_sha), ` · ${day(r.checked_at)}`,
    el('p', {}, r.notes, ' ', r.source.startsWith('https://') ? link(r.source, 'source') : r.source)));
  return el('details', {}, el('summary', {}, `Evidence (${w.history.length})`), el('ul', {}, ...rows));
}

function row(w) {
  const cell = (label, content, attrs = {}) => el('td', { 'data-label': label, ...attrs }, el('div', {}, content));
  return el('tbody', {},
    el('tr', {},
      el('th', { scope: 'row' }, w.name, el('small', {}, w.description)),
      cell('Status', badge(w.status)),
      cell('Engine', list(w.engines.map((e) => el('span', { class: `engine ${e.status}` }, `${ICON[e.status]} ${ENGINE[e.engine]}`)))),
      cell('Commit', list([...new Set(w.current.map((r) => r.commit_sha).filter(Boolean))].map(commit))),
      cell('Time vs native', timing(w.timing)),
      cell('PRs', w.prs.length
        ? el('span', { class: 'prs' }, ...w.prs.map((p) => el('a', { href: `${REPO}/pull/${p.number}`, title: p.state, class: p.state }, `#${p.number}`)))
        : 'none recorded'),
      cell('Checked', day(w.checked_at)),
      cell('History', history(w.history))),
    el('tr', { class: 'evidence' }, el('td', { colspan: '8' }, details(w))));
}

async function main() {
  const summary = document.getElementById('summary');
  try {
    const response = await fetch('api/board.json').catch(() => fetch('/api/board'));
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    const { workloads } = await response.json();
    const table = document.getElementById('board');
    table.append(...workloads.map(row));
    table.hidden = !workloads.length;
    document.getElementById('unmerged').hidden = !workloads.some((w) => w.current.some((r) => r.prs.some((p) => p.state === 'open')));
    const count = (s) => workloads.filter((w) => w.status === s).length;
    summary.textContent = workloads.length
      ? `${workloads.length} workloads: ${count('runs')} run, ${count('partial')} partial, ${count('fails')} fail, ${count('unknown')} unknown.`
      : 'No results loaded yet.';
  } catch (error) {
    summary.textContent = `Could not load results (${error.message}).`;
  }
}
main();
