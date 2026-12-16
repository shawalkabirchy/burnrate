'use strict';

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const appWindow = window.__TAURI__.window.getCurrentWindow();

const $ = (id) => document.getElementById(id);
const RING_LEN = 2 * Math.PI * 18;
const LEVELS = ['ok', 'warn', 'hot', 'none'];
const RANGE_TEXT = { five_hour: 'in this 5-hour window', today: 'today', week: 'this week' };

let snap = null;
let range = 'five_hour';
let expanded = false;

// ---------- formatting ----------

function fmtDur(ms) {
  const m = Math.max(0, Math.ceil(ms / 60000));
  const d = Math.floor(m / 1440);
  const h = Math.floor((m % 1440) / 60);
  const mm = m % 60;
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${mm}m`;
  return `${mm}m`;
}

function fmtClock(ms) {
  const d = new Date(ms);
  const t = d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  if (d.toDateString() === new Date().toDateString()) return t;
  return `${d.toLocaleDateString([], { weekday: 'short' })} ${t}`;
}

function fmtTok(n) {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1)}M`;
  if (n >= 1e4) return `${Math.round(n / 1e3)}K`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1)}K`;
  return String(n);
}

function fmtAgo(ms) {
  const s = Math.round((Date.now() - ms) / 1000);
  if (s < 45) return 'just now';
  if (s < 3600) return `${Math.round(s / 60)}m ago`;
  return `${Math.round(s / 3600)}h ago`;
}

/** A pace in percent per hour, shown per day for the weekly window: "12%/h", "3.5%/day". */
function fmtRate(perHour, weekly) {
  const v = weekly ? perHour * 24 : perHour;
  return `${v.toFixed(v < 10 ? 1 : 0)}%/${weekly ? 'day' : 'h'}`;
}

const level = (pct) => (pct >= 85 ? 'hot' : pct >= 60 ? 'warn' : 'ok');
const isActive = (w) => !!(w && w.reset_ms);

function setLevel(el, lvl) {
  el.classList.remove(...LEVELS);
  el.classList.add(lvl);
}

/** Human forecast text for a window. `weekly` tweaks the wording, `short` is for the pill. */
function describe(w, { weekly = false, short = false } = {}) {
  if (!isActive(w)) {
    if (weekly) return { text: 'No usage yet this week.', cls: 'none' };
    return { text: short ? 'No active window' : 'No active window. It starts with your next message.', cls: 'none' };
  }
  const f = w.forecast || { kind: 'unknown' };
  switch (f.kind) {
    case 'at_limit':
      return { text: short ? 'Limit reached' : `Limit reached. Resets ${fmtClock(w.reset_ms)}.`, cls: 'hot' };
    case 'hits_limit':
      return {
        text: short
          ? `Limit ~${fmtClock(f.at_ms)}`
          : `At this pace you'll hit the limit around ${fmtClock(f.at_ms)}. Slow to ${fmtRate(f.safe_per_hour, weekly)} to make it to the reset.`,
        cls: 'hot',
      };
    case 'safe': {
      const p = Math.round(f.projected_pct);
      return { text: short ? `On pace for ${p}%` : `On pace for ${p}% by reset.`, cls: p >= 85 ? 'warn' : 'ok' };
    }
    case 'idle':
      // The weekly forecast reads as idle when usage is tiny (e.g. 1% after 4 days), not only when it's zero.
      if (weekly) return w.pct > 0 ? { text: 'Light usage. Well under your weekly limit.', cls: 'ok' } : { text: 'No usage yet this week.', cls: 'none' };
      return { text: short ? 'Idle' : 'Idle. No usage in the last 40 minutes.', cls: 'none' };
    default:
      if (weekly) return { text: 'Forecast starts after the first day of the week.', cls: 'none' };
      return { text: short ? 'Measuring pace…' : 'Measuring your pace…', cls: 'none' };
  }
}

function projectedPct(w) {
  const f = w && w.forecast;
  if (!f) return null;
  if (f.kind === 'safe') return Math.min(100, f.projected_pct);
  if (f.kind === 'hits_limit') return 100;
  return null;
}

// ---------- render ----------

function render() {
  if (!snap) return;
  const five = snap.five_hour;
  const week = snap.seven_day;
  const hasData = !!(five || week);
  document.body.classList.toggle('stale', snap.status === 'stale');

  renderPill(five, week, hasData);
  renderLimit('five', five, { weekly: false, hasData });
  renderLimit('week', week, { weekly: true, hasData });
  renderShares();
  renderResumeCta();
  renderSessions();
  renderProjects();
  renderPlanFit();

  const plan = $('plan');
  plan.hidden = !snap.plan;
  plan.textContent = snap.plan || '';

  const account = $('account');
  account.hidden = !snap.account;
  account.textContent = snap.account || '';
  account.title = snap.account ? `Signed in to Claude Code as ${snap.account}` : '';

  const notice = $('notice');
  notice.hidden = !snap.message;
  notice.textContent = snap.message || '';

  $('updated').textContent = snap.updated_ms
    ? `Updated ${fmtAgo(snap.updated_ms)}${snap.status === 'stale' ? ' (offline)' : ''}`
    : snap.status === 'loading'
      ? 'Loading…'
      : 'No data yet';
  $('version').textContent = `v${snap.version}`;
}

function renderPill(five, week, hasData) {
  const pct = isActive(five) ? five.pct : 0;
  const ring = $('pill-ring');
  setLevel(ring, hasData ? level(pct) : 'none');
  const arcLen = (Math.min(100, pct) / 100) * RING_LEN;
  const arc = $('pill-arc');
  arc.style.strokeDasharray = `${arcLen} ${RING_LEN}`;
  arc.style.opacity = arcLen > 0.5 ? '1' : '0';
  $('pill-pct').textContent = hasData ? Math.round(pct) : '–';
  $('pill-reset').textContent = isActive(five) ? `· ${fmtDur(five.reset_ms - Date.now())} left` : '';

  const fc = $('pill-forecast');
  if (!hasData) {
    const short = snap.status === 'loading' ? 'Loading…' : snap.message ? snap.message.split('.')[0] : 'No data';
    fc.textContent = short;
    fc.title = snap.message || '';
    setLevel(fc, 'none');
  } else {
    const d = describe(five, { short: true });
    fc.textContent = d.text;
    fc.title = describe(five).text;
    setLevel(fc, d.cls);
  }

  const wpct = isActive(week) ? week.pct : 0;
  setLevel($('pill-week-box'), week ? level(wpct) : 'none');
  $('pill-week').textContent = week ? `${Math.round(wpct)}%` : '–';
  $('pill-week-bar').style.width = `${Math.min(100, wpct)}%`;
}

function renderLimit(id, w, { weekly, hasData }) {
  const card = $(id);
  const pct = isActive(w) ? w.pct : 0;
  setLevel(card, w ? level(pct) : 'none');
  $(`${id}-pct`).textContent = hasData ? `${Math.round(pct)}%` : '–';
  $(`${id}-fill`).style.width = `${Math.min(100, pct)}%`;
  const proj = projectedPct(w);
  $(`${id}-proj`).style.width = proj == null ? '0' : `${Math.max(pct, proj)}%`;

  $(`${id}-reset`).textContent = isActive(w)
    ? `resets in ${fmtDur(w.reset_ms - Date.now())} · ${fmtClock(w.reset_ms)}`
    : '';

  const rate = w && w.rate_per_hour;
  $(`${id}-rate`).textContent = rate && rate >= 0.05 ? `+${fmtRate(rate, weekly)}` : '';

  // Even-pace marker: where usage would be now if spread evenly across the window.
  const mark = $(`${id}-pace`);
  const bar = mark.parentElement;
  if (isActive(w) && w.start_ms && w.reset_ms > w.start_ms) {
    const even = Math.min(1, Math.max(0, (Date.now() - w.start_ms) / (w.reset_ms - w.start_ms))) * 100;
    mark.hidden = false;
    mark.style.left = `${even}%`;
    const diff = Math.round(pct - even);
    bar.title = `Even pace: ${Math.round(even)}% by now. You're ${
      Math.abs(diff) < 1 ? 'right on pace' : `${Math.abs(diff)}% ${diff > 0 ? 'ahead of' : 'behind'} it`
    }.`;
  } else {
    mark.hidden = true;
    bar.title = '';
  }

  const fc = $(`${id}-forecast`);
  if (!hasData) {
    fc.textContent = '';
  } else {
    const d = describe(w, { weekly });
    fc.textContent = d.text;
    fc.className = `forecast ${d.cls}`;
  }
}

function renderShares() {
  const box = $('week-shares');
  box.replaceChildren();
  const items = [
    ...(snap.models || []).map((m) => ({ label: `${m.label} limit`, pct: m.pct })),
    ...(snap.surfaces || []).map((s) => ({ label: s.label, pct: s.pct })),
  ];
  for (const it of items) {
    const span = document.createElement('span');
    const b = document.createElement('b');
    b.textContent = `${Math.round(it.pct)}%`;
    span.append(`${it.label} `, b);
    box.append(span);
  }
}

function renderProjects() {
  const rows = (snap.projects && snap.projects[range]) || [];
  const total = rows.reduce((sum, r) => sum + r.tokens, 0) || 1;
  const list = $('rows');
  list.replaceChildren();

  for (const r of rows) {
    const li = document.createElement('li');
    if (!r.path) li.className = 'other';
    li.title = [
      r.path,
      `${r.messages} responses · in ${fmtTok(r.input)} · out ${fmtTok(r.output)}`,
      `cache write ${fmtTok(r.cache_write)} · cache read ${fmtTok(r.cache_read)}`,
    ]
      .filter(Boolean)
      .join('\n');

    const top = document.createElement('div');
    top.className = 'row-top';
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = r.name;
    const tok = document.createElement('span');
    tok.className = 'tok';
    tok.textContent = `${fmtTok(r.tokens)} · ${Math.round((r.tokens / total) * 100)}%`;
    top.append(name);
    const chip = resumeChip(r);
    if (chip) top.append(chip);
    top.append(tok);

    const bar = document.createElement('div');
    bar.className = 'row-bar';
    const fill = document.createElement('div');
    fill.style.width = `${(r.tokens / total) * 100}%`;
    bar.append(fill);

    li.append(top, bar);
    list.append(li);
  }

  const empty = $('rows-empty');
  empty.hidden = rows.length > 0;
  empty.textContent =
    range === 'five_hour' && !isActive(snap.five_hour)
      ? 'No active 5-hour window.'
      : `No Claude Code activity ${RANGE_TEXT[range]}.`;
}

// ---------- reopen at reset ----------

const queuedFor = (path) => (snap.resume || []).find((q) => q.path === path);

function queueResume(row) {
  invoke('queue_resume', { path: row.path, sessionId: row.session_id || null }).catch(console.error);
}

function cancelResume(path) {
  invoke('cancel_resume', { path }).catch(console.error);
}

/** The ↻ chip on a project row: queued shows the time (click to cancel), otherwise shown on hover. */
function resumeChip(row) {
  if (!row.path) return null;
  const q = queuedFor(row.path);
  if (!q && !snap.resume_reset_ms) return null;
  const chip = document.createElement('button');
  chip.className = q ? 'resume-chip queued' : 'resume-chip';
  if (q) {
    chip.textContent = `↻ ${fmtClock(q.reset_ms)}`;
    chip.title = `Reopens this session in a terminal at ${fmtClock(q.reset_ms)}. Click to cancel.`;
    chip.addEventListener('click', () => cancelResume(row.path));
  } else {
    chip.textContent = '↻';
    chip.title = `Reopen this session in a terminal when your limit resets (${fmtClock(snap.resume_reset_ms)})`;
    chip.addEventListener('click', () => queueResume(row));
  }
  return chip;
}

/** On the 5-hour card near the limit: one click to reopen your busiest project at the reset. */
function renderResumeCta() {
  const box = $('five-resume');
  const top = ((snap.projects && snap.projects.five_hour) || []).find((r) => r.path);
  const q = top && queuedFor(top.path);
  box.replaceChildren();
  box.hidden = !top || (!q && !snap.resume_reset_ms);
  if (box.hidden) return;
  const btn = document.createElement('button');
  btn.className = 'link-btn';
  const text = document.createElement('span');
  if (q) {
    text.textContent = `↻ ${top.name} reopens at ${fmtClock(q.reset_ms)}.`;
    btn.textContent = 'Cancel';
    btn.addEventListener('click', () => cancelResume(top.path));
  } else {
    btn.textContent = `↻ Reopen ${top.name} when it resets`;
    btn.title = `Opens a terminal with this session at ${fmtClock(snap.resume_reset_ms)}. Nothing is sent until you type.`;
    btn.addEventListener('click', () => queueResume(top));
  }
  box.append(...(q ? [text, btn] : [btn]));
}

// ---------- sessions (live feed) ----------

function renderSessions() {
  const list = snap.sessions || [];
  $('sessions').hidden = !snap.live_feed;
  $('sessions-empty').hidden = list.length > 0;
  const ol = $('session-rows');
  ol.replaceChildren();
  for (const s of list) {
    const ctx = s.context_pct;
    const li = document.createElement('li');
    li.className = 'session';
    setLevel(li, ctx == null ? 'none' : level(ctx));
    li.title = [s.path, `Updated ${fmtAgo(s.updated_ms)}`].filter(Boolean).join('\n');

    const top = document.createElement('div');
    top.className = 'row-top';
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = s.model ? `${s.name} · ${s.model}` : s.name;
    const pct = document.createElement('span');
    pct.className = 'tok';
    pct.textContent = ctx == null ? '–' : `${Math.round(ctx)}%`;
    top.append(name, pct);

    const bar = document.createElement('div');
    bar.className = 'row-bar';
    const fill = document.createElement('div');
    fill.style.width = `${Math.min(100, ctx || 0)}%`;
    bar.append(fill);

    li.append(top, bar);
    ol.append(li);
  }
}

const FIT_LEVEL = { upgrade: 'warn', downgrade: 'ok', fits: 'ok' };

function renderPlanFit() {
  const card = $('fit');
  const f = snap.plan_fit;
  card.hidden = !f;
  if (!f) return;
  setLevel(card, FIT_LEVEL[f.verdict] || 'none');
  $('fit-head').textContent = f.headline;
  $('fit-detail').textContent = f.detail;
  $('fit-caveat').textContent = f.caveat || '';
}

// ---------- interactions ----------

async function setExpanded(value) {
  if (value === expanded) return;
  expanded = value;
  if (value) {
    // Grow the window first, then show the panel, so nothing renders clipped.
    await invoke('set_expanded', { expanded: true }).catch(console.error);
    document.body.classList.add('expanded');
  } else {
    document.body.classList.remove('expanded');
    await invoke('set_expanded', { expanded: false }).catch(console.error);
  }
}

// Drag the widget from anywhere that isn't a button.
document.addEventListener('mousedown', (e) => {
  if (e.button !== 0 || e.target.closest('button')) return;
  appWindow.startDragging().catch(() => {});
});

document.addEventListener('contextmenu', (e) => e.preventDefault());
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && expanded) setExpanded(false);
});

$('expand').addEventListener('click', () => setExpanded(true));
$('collapse').addEventListener('click', () => setExpanded(false));
$('hide').addEventListener('click', () => invoke('hide_widget'));
$('refresh').addEventListener('click', (e) => {
  const btn = e.currentTarget;
  btn.classList.remove('spin');
  void btn.offsetWidth; // restart the animation
  btn.classList.add('spin');
  invoke('refresh_now');
});

for (const tab of document.querySelectorAll('.tabs button')) {
  tab.addEventListener('click', () => {
    range = tab.dataset.range;
    for (const t of document.querySelectorAll('.tabs button')) t.classList.toggle('active', t === tab);
    renderProjects();
  });
}

listen('snapshot', (e) => {
  snap = e.payload;
  render();
});

invoke('get_snapshot').then((s) => {
  snap = s;
  expanded = !!s.expanded;
  document.body.classList.toggle('expanded', expanded);
  render();
});

// Keep countdowns and "updated x ago" fresh between refreshes.
setInterval(render, 20000);
