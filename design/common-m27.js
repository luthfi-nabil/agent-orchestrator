/* Agent Monitor — M27 mockup helpers (AMN-174). Plain script, no network, opens from disk.
   Each page sets window.PAGE = { nav, title, states:[...], render(i) } before loading this file
   is NOT required: pages call M27.mount({...}) after this script. */
(function () {
  'use strict';
  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const esc = s => String(s).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
  const q = new URLSearchParams(location.search);

  /* ---------------- theme ---------------- */
  const theme = q.get('theme') || sessionStorage.getItem('m27-theme') || 'dark';
  document.documentElement.dataset.theme = theme;

  /* ---------------- shell ---------------- */
  const NAV = [
    ['Floor'],
    ['▦', 'Agents', 'agents-scroll-m27.html', '7'],
    ['✉', 'Chat', null, '2'],
    ['▤', 'Messages', null, '41'],
    ['☰', 'Board', 'board-dnd-m27.html', '12'],
    ['¶', 'Plan', null, ''],
    ['◫', 'PRDs', 'prd-review-m27.html', '4'],
    ['⚑', 'Workflow', 'workflow-review-m27.html', ''],
    ['?', 'Ask me', null, ''],
    ['Control'],
    ['⛨', 'Guardrails', null, ''],
    ['◉', 'Fleet status', null, ''],
    ['≡', 'Event log', null, ''],
    ['◉', 'Meetings', null, ''],
    ['⏱', 'Automations', null, ''],
    ['⇄', 'Connections', null, ''],
    ['Settings'],
    ['⚙', 'Providers', null, ''],
    ['🎙', 'Recording and speech', null, ''],
  ];

  function shellHtml(o) {
    const nav = NAV.map(n => {
      if (n.length === 1) return `<div class="nav-label">${n[0]}</div>`;
      const [g, label, href, count] = n;
      const on = label === o.nav;
      const inner = `<span class="glyph" aria-hidden="true">${g}</span><span class="grow">${label}</span>${count ? `<span class="faint xs">${count}</span>` : ''}`;
      if (href) return `<a class="nav-item${on ? ' active' : ''}" href="${href}" ${on ? 'aria-current="page"' : ''} title="${label}">${inner}</a>`;
      return `<span class="nav-item" title="${label} (not part of M27)">${inner}</span>`;
    }).join('');
    const states = o.states.map((s, i) => `<option value="${i}">${i + 1}. ${esc(s)}</option>`).join('');
    return `
<div class="shell with-tabs m27" id="shell">
  <header class="titlebar">
    <span class="brand"><span class="brand-mark">AM</span>Agent Monitor</span>
    <span class="moved-chip" id="moved-chip" hidden>moved window · auth-platform</span>
    <span class="vsep"></span><span class="grow"></span>
    <span class="stat"><span style="color:var(--state-active)">●</span><b>3</b> active</span>
    <span class="stat"><span style="color:var(--state-idle)">●</span><b>2</b> idle</span>
    <span class="stat"><span style="color:var(--kind-temp)">●</span>temps <b id="temps-count">1/3</b></span>
    <button class="btn sm" id="back-main" hidden>Back to main window</button>
    <span class="vsep"></span>
    <button class="btn ghost sm" id="theme-btn" aria-label="Switch light or dark theme">◐</button>
  </header>
  <div class="foldertabs" role="tablist" aria-label="Folders">
    <div class="ftab active" role="tab" aria-selected="true"><span class="dot"></span><span class="ellipsis">auth-platform</span></div>
    <div class="ftab" role="tab" aria-selected="false"><span class="dot" style="background:var(--state-idle)"></span><span class="ellipsis">billing-api</span></div>
  </div>
  <div class="m27-mockbar" role="region" aria-label="Mockup controls (not part of the app)">
    <span class="tag m27-new">M27 mockup</span>
    <label for="state-pick">State</label>
    <select class="select" id="state-pick">${states}</select>
    <span class="grow"></span>
    <a href="index-m27.html">All M27 mockups</a>
  </div>
  <nav class="sidebar" aria-label="Floor screens">${nav}<div class="sidebar-foot">Floor: <span class="mono">.agentmonitor\\</span></div></nav>
  <main class="content" id="content" tabindex="-1"></main>
</div>
<div id="layer"></div><div class="m27-toast" id="toast" role="status" aria-live="polite"></div>`;
  }

  let PAGE = null, stateIdx = 0;
  function mount(o) {
    PAGE = o;
    document.title = `${o.title} · Agent Monitor (M27 mockup)`;
    document.body.insertAdjacentHTML('afterbegin', shellHtml(o));
    $('#theme-btn').onclick = () => {
      const t = document.documentElement.dataset.theme === 'light' ? 'dark' : 'light';
      document.documentElement.dataset.theme = t; sessionStorage.setItem('m27-theme', t);
    };
    $('#back-main').onclick = () => toast('In the app this returns the floor to the main window.');
    const pick = $('#state-pick');
    stateIdx = Math.min(Math.max(+(q.get('s') || 1) - 1, 0), o.states.length - 1);
    pick.value = stateIdx;
    pick.onchange = () => setState(+pick.value);
    setState(stateIdx);
  }
  function setState(i) {
    stateIdx = i;
    $('#state-pick').value = i;
    closeDialog(true);
    $('#toast').innerHTML = '';
    rerender();
  }
  function rerender() {
    const html = PAGE.render(stateIdx);
    if (typeof html === 'string') $('#content').innerHTML = html;
    if (PAGE.after) PAGE.after(stateIdx);
  }
  function moved(on) {
    $('#shell').classList.toggle('moved', !!on);
    $('#moved-chip').hidden = !on; $('#back-main').hidden = !on;
  }

  /* ---------------- dialog (Iced: stack + scrim + container) ---------------- */
  let lastFocus = null;
  function openDialog({ title, body, foot, wide = false, danger = false, onClose }) {
    lastFocus = document.activeElement;
    $('#layer').innerHTML = `<div class="modal-layer" id="modal-layer">
      <div class="dialog${wide ? ' wide' : ''}" role="dialog" aria-modal="true" aria-labelledby="dlg-title">
        <div class="dialog-head"><h2 id="dlg-title"${danger ? ' style="color:var(--danger)"' : ''}>${title}</h2><span class="grow"></span>
          <button class="btn ghost sm" data-close aria-label="Close dialog">✕</button></div>
        <div class="dialog-body">${body}</div>
        <div class="dialog-foot"><span class="grow"></span>${foot || ''}</div>
      </div></div>`;
    const layer = $('#modal-layer');
    layer._onClose = onClose;
    $$('[data-close]', layer).forEach(b => b.onclick = () => closeDialog());
    layer.addEventListener('mousedown', ev => { if (ev.target === layer) closeDialog(); });
    const f = $$('button, input, select, textarea, [tabindex="0"]', layer).filter(x => !x.disabled && !x.hasAttribute('data-close'));
    (f.find(x => x.dataset.autofocus !== undefined) || f[0] || $('[data-close]', layer)).focus();
  }
  function closeDialog(silent) {
    const layer = $('#modal-layer');
    if (!layer) return;
    const cb = layer._onClose;
    $('#layer').innerHTML = '';
    if (!silent && cb) cb();
    if (lastFocus && document.contains(lastFocus)) lastFocus.focus();
  }
  document.addEventListener('keydown', ev => {
    const layer = $('#modal-layer');
    if (!layer) return;
    if (ev.key === 'Escape') { ev.preventDefault(); closeDialog(); }
    if (ev.key === 'Tab') {
      const f = $$('button, input, select, textarea, [tabindex="0"]', layer).filter(x => !x.disabled);
      if (!f.length) return;
      const first = f[0], last = f[f.length - 1];
      if (ev.shiftKey && document.activeElement === first) { ev.preventDefault(); last.focus(); }
      else if (!ev.shiftKey && document.activeElement === last) { ev.preventDefault(); first.focus(); }
    }
  });

  function toast(text, kind = 'info') {
    $('#toast').innerHTML = `<div class="callout ${kind}"><span class="grow">${text}</span><button class="btn ghost sm" aria-label="Dismiss" onclick="this.closest('.callout').remove()">✕</button></div>`;
  }

  /* ---------------- providers (Providers settings) ---------------- */
  const PROVIDERS = [
    { id: 'claude', name: 'Claude Code', login: 'ok', def: 'opus-5.5', models: ['opus-5.6', 'sonnet-5.6', 'opus-5.5', 'sonnet-5.5', 'haiku-5.5', 'fable-5.2'], limits: [['5h', 11], ['Weekly', 19]] },
    { id: 'codex', name: 'Codex', login: 'ok', def: 'gpt-6.3-astra', models: ['gpt-6.3-astra', 'gpt-6.2-sol'], limits: [['5h', 92, '16:40'], ['Weekly', 31]] },
    { id: 'antigravity', name: 'Antigravity', login: 'ok', def: 'claude-sonnet-5-5-medium', models: ['claude-sonnet-5-5-medium', 'claude-opus-5-5-high', 'gemini-4-argon-high'], limits: 'stale' },
    { id: 'gemini', name: 'Gemini CLI', login: 'out', def: 'gemini-4-pro', models: ['gemini-4-pro', 'gemini-4-flash'], limits: null },
    { id: 'opencode', name: 'OpenCode', login: 'unknown', def: 'default', models: ['default', 'go-large'], limits: 'unknown' },
  ];
  const PICK = {};
  const provLabel = p => p.name + (p.login === 'out' ? ' · not logged in' : p.login === 'unknown' ? ' · login not checked' : '');

  function pickInit(key, pi = 0, model = null, opts = {}) {
    const p = PROVIDERS[pi];
    PICK[key] = { p: pi, m: model || p.def, unavail: opts.unavail || null, label: opts.label || 'Reviewer', disabled: !!opts.disabled, onChange: opts.onChange };
  }
  function pickCheck(key) {
    const s = PICK[key], p = PROVIDERS[s.p];
    if (s.unavail) return { ok: false, why: `${s.unavail} is not in the model list any more. Pick a model.` };
    if (p.login === 'out') return { ok: false, why: `Not logged in to ${p.name}. Sign in from Providers.` };
    if (!p.models.includes(s.m)) return { ok: false, why: 'Pick a model from the list.' };
    return { ok: true };
  }
  function pickRows(key) {
    const s = PICK[key], p = PROVIDERS[s.p], rows = [];
    if (s.unavail) rows.push(row('warn', '!', `Your last choice, <b>${esc(p.name)} · ${esc(s.unavail)}</b>, is no longer in the model list. Nothing was swapped: pick a model.`));
    if (p.login === 'out') rows.push(row('danger', '✕', `<b>Not logged in to ${esc(p.name)}.</b> Sign in from Providers, then try again. <button class="btn sm" onclick="M27.toast('Opens Settings → Providers.')">Open Providers</button>`));
    if (Array.isArray(p.limits)) {
      const hot = p.limits.filter(l => l[1] >= 90);
      hot.forEach(l => rows.push(row('warn', '!', `<b>${esc(p.name)} ${l[0]} window at ${l[1]}%</b>${l[2] ? ` (resets ${l[2]})` : ''}. The job may stop at the limit.`)));
    } else if (p.limits === 'stale') rows.push(row('warn', '!', `<b>${esc(p.name)} usage reading is stale</b> (checked 2 h ago). The job may hit a limit.`));
    else if (p.limits === 'unknown') rows.push(row('info', 'i', `${esc(p.name)} reports no usage limits (n/a).`));
    return rows.join('');
  }
  function row(kind, ic, html) { return `<div class="ai-row ${kind}"><span class="ic" aria-hidden="true">${ic}</span><span class="grow">${html}</span></div>`; }
  function limitText(p) {
    if (Array.isArray(p.limits)) return p.limits.map(l => `${l[0]} ${l[1]}%`).join(' · ');
    if (p.limits === 'stale') return 'usage stale';
    if (p.limits === 'unknown') return 'limits n/a';
    return 'usage unknown';
  }
  function aiPicker(key, opts = {}) {
    const s = PICK[key], p = PROVIDERS[s.p];
    const provOpts = PROVIDERS.map((x, i) => `<option value="${i}" ${i === s.p ? 'selected' : ''}>${esc(provLabel(x))}</option>`).join('');
    let modelOpts = p.models.map(m => `<option value="${esc(m)}" ${!s.unavail && m === s.m ? 'selected' : ''}>${esc(m)}${m === p.def ? ' (default)' : ''}</option>`).join('');
    if (s.unavail) modelOpts = `<option value="" selected>${esc(s.unavail)} (not in the list)</option>` + modelOpts;
    const dis = s.disabled ? 'disabled' : '';
    const login = p.login === 'ok' ? '<span class="ok">✓ logged in</span>' : p.login === 'out' ? '<span style="color:var(--danger)">✕ not logged in</span>' : '<span>login not checked</span>';
    return `<div class="m27-stack" data-picker="${key}" style="gap:var(--sp-2)">
      ${opts.title ? `<div class="ai-pick-title">${opts.title}</div>` : ''}
      <div class="ai-pick">
        <label>Provider<select class="select" aria-label="${esc(s.label)} provider" onchange="M27.pickProvider('${key}', +this.value)" ${dis}>${provOpts}</select></label>
        <label>Model<select class="select${s.unavail ? ' unavail' : ''}" aria-label="${esc(s.label)} model" onchange="M27.pickModel('${key}', this.value)" ${dis}>${modelOpts}</select></label>
      </div>
      <div class="ai-meta">${login}<span>·</span><span>default ${esc(p.def)}</span><span>·</span><span>${esc(limitText(p))}</span></div>
      ${opts.noRows ? '' : pickRows(key)}
    </div>`;
  }
  function refreshPicker(key) {
    const el = $(`[data-picker="${key}"]`);
    const s = PICK[key];
    const focusIdx = el ? $$('select', el).indexOf(document.activeElement) : -1;
    if (s.onChange) s.onChange(key);
    else if (el) {
      const title = $('.ai-pick-title', el);
      el.outerHTML = aiPicker(key, { title: title ? title.innerHTML : '' });
    }
    const again = $$(`[data-picker="${key}"] select`);
    if (focusIdx >= 0 && again[focusIdx]) again[focusIdx].focus();
  }
  function pickProvider(key, i) { const s = PICK[key]; s.p = i; s.m = PROVIDERS[i].def; s.unavail = null; refreshPicker(key); }
  function pickModel(key, m) { const s = PICK[key]; if (!m) return; s.m = m; s.unavail = null; refreshPicker(key); }
  function pickName(key) { const s = PICK[key]; return `${PROVIDERS[s.p].name} · ${s.unavail || s.m}`; }

  /* ---------------- job strip (screens/ai_job.rs) ---------------- */
  const PH = {
    starting: ['start', 'Starting…', o => `Starting the AI agent (${o.temp}). A CLI start takes 10–40 s.`, 'cancel'],
    running: ['run', o => o.step === 'reviewing' ? 'Reviewing' : o.step === 'writing' ? 'Writing' : 'Running', o => `${o.what} · ${o.model} · temp ${o.temp}`, 'cancel'],
    waiting: ['wait', 'Waiting', () => 'Waiting for a temp slot (3 of 3 in use). It starts by itself.', 'cancel'],
    'refused-off': ['refused', 'Refused', () => 'Temps are switched off (Guardrails → Temps). Turn them on to run AI reviews.', 'guard'],
    'refused-limit': ['refused', 'Refused', o => `${o.prov} 5h limit reached (100%). Resets at 16:40.`, 'none'],
    'refused-busy': ['refused', 'Refused', o => `A ${o.kind} is already running on this floor. One at a time.`, 'show'],
    'failed-login': ['failed', 'Failed', () => 'Not logged in to Gemini CLI: run "gemini" once and sign in.', 'again'],
    'failed-crash': ['failed', 'Failed', () => 'The AI agent stopped before it reported.', 'again'],
    'failed-invalid': ['failed', 'Failed', () => 'The AI agent ended without a valid report. Its log is kept for 24 h.', 'again-log'],
    timeout: ['failed', 'Timed out', o => `Timed out after ${o.limit || 15} min. The temp was stopped.`, 'again'],
    cancelled: ['cancel', 'Cancelled', () => 'Cancelled. The last report is kept.', 'again'],
    interrupted: ['int', 'Interrupted', () => 'The app closed while this ran. No AI agent is left running.', 'again'],
    completed: ['done', 'Done', o => `Report ready · ${o.model}`, 'none'],
  };
  function jobStrip(phase, o = {}) {
    o = Object.assign({ what: 'AI review', model: 'Claude Code · opus-5.5', temp: 'ai-review-3f2', prov: 'Claude Code', kind: 'PRD review', elapsed: 0, onCancel: 'M27.toast(\'Cancel: the temp is torn down within 5 s.\')', onAgain: 'M27.toast(\'Starts a new temp with the same input.\')', compact: false }, o);
    const d = PH[phase];
    const [cls, lab, why, act] = d;
    const label = typeof lab === 'function' ? lab(o) : lab;
    const showEl = ['starting', 'running', 'waiting', 'completed'].includes(phase);
    const el = showEl ? `<span class="el" ${['starting', 'running', 'waiting'].includes(phase) ? `data-tick="${Date.now() - o.elapsed * 1000}"` : ''}>${fmt(o.elapsed)}</span>` : '';
    let btns = '';
    if (act === 'cancel') btns = `<button class="btn sm danger" onclick="${o.onCancel}">Cancel</button>`;
    if (act === 'again') btns = `<button class="btn sm" onclick="${o.onAgain}">Run again</button>`;
    if (act === 'again-log') btns = `<button class="btn sm" onclick="M27.toast('Opens .agentmonitor/ai-jobs/&lt;job&gt;/ in Explorer.')">Open log folder</button><button class="btn sm" onclick="${o.onAgain}">Run again</button>`;
    if (act === 'guard') btns = `<button class="btn sm" onclick="M27.toast('Opens Guardrails → Temps.')">Open Guardrails</button>`;
    if (act === 'show') btns = `<button class="btn sm" onclick="M27.toast('Jumps to the running review.')">Show it</button>`;
    const steps = o.steps ? `<span class="steps" aria-label="Steps">${o.steps.map(([n, st]) => st === 'on' ? `<b>${n}</b>` : st === 'ok' ? `<span class="done-step">✓ ${n}</span>` : `<span>${n}</span>`).join('<span aria-hidden="true">→</span>')}</span>` : '';
    return `<div class="job-strip ${cls}${o.compact ? ' compact' : ''}" role="status"><span class="ph">${label}</span>${steps}<span class="why">${why(o)}</span>${el}${btns}</div>`;
  }
  function fmt(s) { s = Math.max(0, Math.floor(s)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`; }
  setInterval(() => $$('[data-tick]').forEach(x => { x.textContent = fmt((Date.now() - +x.dataset.tick) / 1000); }), 1000);

  /* ---------------- diff + markdown helpers ---------------- */
  function diff(a, b, la, lb) {
    const A = a.split('\n'), B = b.split('\n');
    const side = (L, other, cls) => L.map((t, i) => `<div class="ln ${t === other[i] ? '' : cls}"><span class="n">${i + 1}</span><span class="t">${esc(t) || ' '}</span></div>`).join('');
    return `<div class="m27-diff"><div class="side"><div class="dh">${esc(la)}</div>${side(A, B, 'del')}</div><div class="side"><div class="dh">${esc(lb)}</div>${side(B, A, 'add')}</div></div>`;
  }
  function md(text) {
    const out = []; let list = false;
    for (const raw of text.split('\n')) {
      const l = esc(raw).replace(/`([^`]+)`/g, '<code>$1</code>').replace(/\*\*([^*]+)\*\*/g, '<b>$1</b>');
      if (/^- /.test(raw)) { if (!list) { out.push('<ul>'); list = true; } out.push(`<li>${l.slice(2)}</li>`); continue; }
      if (list) { out.push('</ul>'); list = false; }
      if (/^### /.test(raw)) out.push(`<h4>${l.slice(4)}</h4>`);
      else if (/^## /.test(raw)) out.push(`<h3>${l.slice(3)}</h3>`);
      else if (/^# /.test(raw)) out.push(`<h3>${l.slice(2)}</h3>`);
      else if (raw.trim()) out.push(`<p>${l}</p>`);
    }
    if (list) out.push('</ul>');
    return `<div class="m27-md">${out.join('')}</div>`;
  }

  window.M27 = { mount, setState, rerender, moved, openDialog, closeDialog, toast, esc, $, $$, q,
    PROVIDERS, PICK, pickInit, pickCheck, aiPicker, refreshPicker, pickProvider, pickModel, pickName, pickRows,
    jobStrip, fmt, diff, md, get state() { return stateIdx; } };
})();
