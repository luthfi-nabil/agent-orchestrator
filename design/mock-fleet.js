// Milestone 5 mock data and the live terminal drawer, shared by guardrails.html, fleet.html and event-log.html.
// Mockup-only: the real values come from fleet.json (every 3 s), usage.json, limits.json, settings and log.jsonl.
// M5-D02 (2026-11-15): counted tokens, budget period, pause reasons, usage-limits meter, orchestrator banner, scenarios.
//   tokens  = the CLI's own total (shown on the agent row)      counted / countedDay = counted tokens in the last 5 h / today
//   lp, lg  = limits provider and model group of the agent      reasons[] = pause reasons { reason, since, detail, until }
window.AM_FLEET = [
  { id: 'lead', av: 'LD', cls: 'lead', group: 'Orchestrator', role: 'Plans work, starts temps', prov: 'Claude Code · opus-5.5', lp: 'claude',
    state: 'active', tool: 'Write tasks.json', tokens: 182400, counted: 121800, countedDay: 204000, cost: 4.12, ctx: 46, brk: 'none', inbox: 1, queue: 0, last: 'now', limit: 600000, override: true, reasons: [] },
  { id: 'api-dev', av: 'AD', cls: '', group: 'Agents', role: 'Backend developer', prov: 'Claude Code · sonnet-5.5', lp: 'claude',
    state: 'active', tool: 'Bash cargo test', tokens: 96100, counted: 58300, countedDay: 97500, cost: 1.38, ctx: 71, brk: 'steer', inbox: 0, queue: 2, last: 'now', limit: 400000, reasons: [],
    trip: { rule: 'storm', why: '8 tool errors in 10 min (cargo test exit 101 ×6, Edit no match ×2)', at: '11:04', n: 1 } },
  { id: 'ui-dev', av: 'UD', cls: '', group: 'Agents', role: 'Frontend developer', prov: 'Claude Code · sonnet-5.5', lp: 'claude',
    state: 'paused', tool: 'Edit invoice_list.rs', tokens: 54000, counted: 22400, countedDay: 61200, cost: 0.77, ctx: 32, brk: 'none', inbox: 0, queue: 1, qpaused: true, last: '4 min', limit: 400000,
    reasons: [ { reason: 'delivery-failed', since: '10:58', detail: 'queue item 2: no proof of submit after 60 s' }, { reason: 'user', since: '11:01', detail: 'queue paused by you' } ] },
  { id: 'qa', av: 'QA', cls: '', group: 'Agents', role: 'Tester', prov: 'Antigravity · sonnet-5.5', lp: 'agy', lg: 'Claude and GPT models',
    state: 'idle', tool: null, tokens: null, counted: null, cost: null, ctx: null, brk: 'none', inbox: 2, queue: 1, last: '12 min', limit: null, reasons: [], note: 'brief unconfirmed' },
  { id: 'researcher', av: 'RS', cls: '', group: 'Agents', role: 'Library research', prov: 'Gemini CLI · gemini-3-pro', lp: 'gemini',
    state: 'idle', tool: null, tokens: null, counted: null, cost: null, ctx: null, brk: 'none', inbox: 0, queue: 1, last: 'not started', limit: null, reasons: [], note: 'not logged in' },
  { id: 'reviewer', av: 'RV', cls: '', group: 'Agents', role: 'Code reviewer', prov: 'Claude Code · opus-5.5', lp: 'claude',
    state: 'active', tool: 'Grep unwrap\\(', tokens: 41700, counted: 30900, countedDay: 30900, cost: 0.94, ctx: 88, brk: 'constrain', inbox: 0, queue: 3, last: 'now', limit: 400000,
    reasons: [ { reason: 'constrain', since: '11:07', detail: 'breaker level constrain (loop, trip 2): the queue holds everything except items from you and the orchestrator' } ],
    trip: { rule: 'loop', why: 'Grep with the same input ("unwrap\\(" in src/) 6 times in a row; steered at 11:02, repeated 5 more times', at: '11:07', n: 2 } },
  { id: 'temp-7f3a', av: 'T', cls: 'temp', group: 'Temps', role: 'Add VAT column migration · from lead', prov: 'Claude Code · sonnet-5.5', lp: 'claude',
    state: 'paused', tool: 'Read schema.sql', tokens: 48200, counted: 21300, countedDay: 21300, cost: 0.29, ctx: 18, brk: 'none', inbox: 0, queue: 0, last: '1 min', limit: 20000, override: true, cap: true,
    reasons: [ { reason: 'budget', since: '10:52', detail: '21.3k of 20.0k counted tokens (tokenCap of its spawn request)' } ] },
  { id: 'planner', av: 'PL', cls: '', group: 'Archived', role: 'Planner', prov: 'Claude Code · fable-5.2', lp: 'claude',
    state: 'archived', tool: null, tokens: 0, counted: 0, cost: 0, ctx: null, brk: 'none', inbox: 0, queue: 0, last: '2 days', limit: 400000, reasons: [] },
  { id: 'docs-writer', av: 'DW', cls: '', group: 'Archived', role: 'Documentation', prov: 'Claude Code · sonnet-5.5', lp: 'claude',
    state: 'archived', tool: null, tokens: 0, counted: 0, cost: 0, ctx: null, brk: 'none', inbox: 0, queue: 0, last: '5 days', limit: 400000, reasons: [] }
];
window.AM_FLOOR_BUDGET = 2000000;

// Usage-limits meter: one entry per provider, as in %APPDATA%\AgentMonitor\limits.json (machine-wide, every folder).
// status: ok | no-reading | n/a | not-logged-in | not-installed.  age = seconds since the reading.  Mock clock: 11:08.
window.AM_LIMITS = [
  { id: 'claude', name: 'Claude Code', plan: 'Pro plan', status: 'ok', age: 40, source: 'status line', warn: 80, pause: 90, groups: [
    { name: null, windows: [
      { id: '5h', short: '5 h', label: '5 hour', pct: 52, resetsIn: '1 h 11 min', at: '12:19' },
      { id: 'weekly', short: 'weekly', label: 'Weekly · all models', pct: 47, resetsIn: '5 d 15 h', at: 'Sat 21 Nov 02:59' },
      { id: 'weekly-opus', short: 'weekly Opus', label: 'Weekly · Opus', pct: 26, resetsIn: '5 d 15 h', at: 'Sat 21 Nov 02:59' } ] } ] },
  { id: 'agy', name: 'Antigravity', plan: null, status: 'ok', age: 190, source: 'agy /usage', warn: 80, pause: 90, groups: [
    { name: 'Gemini Models', models: 'Gemini 3.1 Pro, Gemini 3 Flash', windows: [
      { id: '5h', short: '5 h', label: '5 hour', pct: 12, resetsIn: '3 h 11 min', at: '14:19' },
      { id: 'weekly', short: 'weekly', label: 'Weekly', pct: 8, resetsIn: '4 d 2 h', at: 'Thu 19 Nov 13:00' } ] },
    { name: 'Claude and GPT models', models: 'Claude Opus 5.5, Claude Sonnet 5.5, GPT-OSS 120B', windows: [
      { id: '5h', short: '5 h', label: '5 hour', pct: 31, resetsIn: '3 h 11 min', at: '14:19' },
      { id: 'weekly', short: 'weekly', label: 'Weekly', pct: 53, resetsIn: '4 d 2 h', at: 'Thu 19 Nov 13:00' } ] },
    { name: 'Gemini 4 Argon', models: 'Gemini 4 Argon', windows: [
      { id: 'weekly', short: 'weekly', label: 'Weekly', pct: 4, resetsIn: '4 d 2 h', at: 'Thu 19 Nov 13:00' } ] } ] },
  { id: 'opencode', name: 'OpenCode', status: 'n/a', why: 'This CLI reports no limits. Its agents keep their token budget.' },
  { id: 'gemini', name: 'Gemini CLI', status: 'not-logged-in', why: 'Login check failed, so there is nothing to read.', act: 'Log in', href: 'providers.html' },
  { id: 'codex', name: 'Codex', status: 'not-installed', why: 'codex is not on PATH.', act: 'Providers', href: 'providers.html' },
  { id: 'cursor', name: 'Cursor', status: 'not-installed', why: 'cursor-agent is not on PATH.', act: 'Providers', href: 'providers.html' }
];

// Budget period (setting budgetPeriod): rolling5h (default) or daily. Kept per browser session so both screens follow one choice.
window.amPeriod = {
  get: function () { var p = null; try { p = sessionStorage.getItem('am-period'); } catch (e) {} return p === 'daily' ? 'daily' : 'rolling5h'; },
  set: function (p) { try { sessionStorage.setItem('am-period', p); } catch (e) {} },
  daily: function () { return amPeriod.get() === 'daily'; },
  short: function () { return amPeriod.daily() ? 'today' : 'last 5 h'; },          // "Tokens · last 5 h"
  used: function () { return amPeriod.daily() ? 'Used today' : 'Used in the last 5 h'; },
  per: function () { return amPeriod.daily() ? 'per day' : 'per 5 hours'; },
  clears: function () { return amPeriod.daily() ? 'at the daily reset, 00:00' : 'when use in the last 5 hours falls under the limit'; }
};

// Usage-limits helpers.
window.amLim = {
  prov: function (id) { return AM_LIMITS.filter(function (p) { return p.id === id; })[0]; },
  cls: function (pct, p) { return pct >= p.pause ? 'danger' : pct >= p.warn ? 'warn' : ''; },
  // the fullest window of a provider (of one model group when given)
  fullest: function (p, group) {
    var best = null;
    if (!p || p.status !== 'ok') return null;
    p.groups.forEach(function (g) {
      if (group && g.name !== group) return;
      g.windows.forEach(function (w) { if (!best || w.pct > best.pct) best = { pct: w.pct, short: w.short, label: w.label, at: w.at, group: g.name }; });
    });
    return best;
  },
  forAgent: function (a) { return amLim.fullest(amLim.prov(a.lp), a.lg); },
  statusText: { 'no-reading': 'no reading yet', 'n/a': 'n/a (reports no limits)', 'not-logged-in': 'not logged in', 'not-installed': 'not installed' },
  bar: function (pct, p) {
    return '<div class="lm-bar" title="warn at ' + p.warn + ' %, pause at ' + p.pause + ' %"><div class="fill ' + amLim.cls(pct, p) + '" style="width:' + pct + '%"></div>' +
      '<div class="mark w" style="left:' + p.warn + '%"></div><div class="mark p" style="left:' + p.pause + '%"></div></div>';
  }
};

// Pause reasons: the chip shows the strongest, the tooltip lists all (plan 3.9 "One pause record").
window.amReasons = {
  order: ['breaker-stop', 'limit', 'budget', 'delivery-failed', 'constrain', 'user'],
  chip: { 'breaker-stop': 'stopped', 'limit': 'paused · limit', 'budget': 'paused · budget', 'delivery-failed': 'paused · delivery failed', 'constrain': 'constrained', 'user': 'paused · by you' },
  name: { 'breaker-stop': 'breaker stop', 'limit': 'limit', 'budget': 'budget', 'delivery-failed': 'delivery failed', 'constrain': 'constrain', 'user': 'user' },
  sorted: function (a) { return (a.reasons || []).slice().sort(function (x, y) { return amReasons.order.indexOf(x.reason) - amReasons.order.indexOf(y.reason); }); },
  has: function (a, r) { return (a.reasons || []).some(function (x) { return x.reason === r; }); },
  get: function (a, r) { return (a.reasons || []).filter(function (x) { return x.reason === r; })[0]; }
};

window.amFmt = {
  k: function (n) { return n == null ? 'n/a' : n >= 1e6 ? (n / 1e6).toFixed(2) + 'M' : n >= 1000 ? (n / 1000).toFixed(1) + 'k' : String(n); },
  usd: function (n) { return n == null ? 'n/a' : '$' + n.toFixed(2); },
  // counted tokens of the chosen period
  cnt: function (a) { return a.counted == null ? null : amPeriod.daily() && a.countedDay != null ? a.countedDay : a.counted; },
  state: function (a) {
    if (a.note) return '<span class="badge state-error"><span class="dot"></span>' + a.note + '</span>';
    var rs = amReasons.sorted(a);
    if (rs.length) {
      var top = rs[0], tip = (rs.length > 1 ? rs.length + ' pause reasons, strongest first' : 'Pause reason') + ':\n' + rs.map(function (r) {
        return '• ' + amReasons.name[r.reason] + ' · since ' + r.since + (r.until ? ' · until ' + r.until : '') + (r.detail ? ' · ' + r.detail : '');
      }).join('\n');
      return '<span class="badge ' + (top.reason === 'breaker-stop' ? 'state-stopped' : 'state-paused') + '" title="' + tip.replace(/"/g, '&quot;') + '"><span class="dot"></span>' +
        amReasons.chip[top.reason] + (rs.length > 1 ? '<span class="more">+' + (rs.length - 1) + '</span>' : '') + '</span>';
    }
    return '<span class="badge state-' + a.state + '"><span class="dot"></span>' + (a.state === 'idle' ? 'idle · ' + a.last : a.state) + '</span>';
  },
  brk: function (l) { return '<span class="brk ' + l + '">' + (l === 'none' ? 'clear' : l) + '</span>'; },
  bud: function (used, lim) {
    var p = lim ? Math.min(100, Math.round((used || 0) / lim * 100)) : 0, c = p >= 100 ? 'over' : p >= 80 ? 'warn' : '';
    return '<div class="bud"><div class="track"><div class="fill ' + c + '" style="width:' + p + '%"></div><div class="mark" style="left:80%"></div></div>' +
      '<span class="txt">' + amFmt.k(used || 0) + ' / ' + amFmt.k(lim) + '</span></div>';
  },
  ctx: function (p) {
    if (p == null) return '<span class="faint small">n/a</span>';
    return '<div class="meter"><div class="track"><div class="fill ' + (p >= 80 ? 'danger' : p >= 60 ? 'warn' : '') + '" style="width:' + p + '%"></div></div><span class="small num">' + p + '%</span></div>';
  }
};

// Orchestrator banner: ONE shared component (styles.css .orch-banner). Full width, under the tab bar, on every screen
// of the floor while the orchestrator is paused, constrained or stopped by a guardrail. kind: budget | limit | stop | null.
window.amOrch = {
  kind: null,
  show: function (kind) {
    var shell = document.querySelector('.shell'), old = document.getElementById('orch-banner');
    if (old) old.remove();
    amOrch.kind = kind || null;
    shell.classList.toggle('has-orch', !!kind);
    if (!kind) return;
    var lead = AM_FLEET.filter(function (a) { return a.cls === 'lead'; })[0], c5 = amLim.prov('claude');
    var w = amLim.fullest(c5) || { pct: 0, label: '', at: '' };
    var v = {
      budget: { ico: '⏸', head: 'The orchestrator is paused: token budget used up',
        why: amFmt.k(amFmt.cnt(lead)) + ' of ' + amFmt.k(lead.limit) + ' counted tokens, ' + amPeriod.short() + '. Clears by itself ' + amPeriod.clears() + '.',
        acts: '<button class="btn sm primary" data-orch-act>Resume until the window clears</button><button class="btn sm" data-orch-act>Raise limit…</button>' },
      limit: { ico: '⏸', head: 'The orchestrator is paused: Claude Code ' + w.label.toLowerCase() + ' limit at ' + w.pct + ' %',
        why: 'Pause mark ' + c5.pause + ' %. The window resets at ' + w.at + '; the provider may refuse requests until then.',
        acts: '<button class="btn sm primary" data-orch-act>Resume until the window clears</button>' },
      stop: { ico: '⛨', head: 'The orchestrator is stopped: circuit breaker',
        why: 'Rule repeat, trip 3: the same message to api-dev 3 times in 10 minutes. The process was ended at 11:06.',
        acts: '<button class="btn sm primary" data-orch-act>Restart</button>' }
    }[kind];
    var b = document.createElement('div');
    b.className = 'orch-banner' + (kind === 'stop' ? ' stop' : ''); b.id = 'orch-banner'; b.setAttribute('role', 'alert');
    b.innerHTML = '<span class="ob-ico">' + v.ico + '</span><span class="ob-txt"><b>' + v.head + '.</b> The floor is quiet until you choose. <span class="why">' + v.why + '</span></span>' +
      '<span class="ob-acts">' + v.acts + '<a class="btn sm ghost" href="ask-me.html" title="Blocked card INV-31, assigned to lead, question from app">Open in Ask me · INV-31 →</a></span>';
    var after = document.getElementById('foldertabs') || document.querySelector('.titlebar');
    after.parentNode.insertBefore(b, after.nextSibling);
  }
};

// Mockup scenarios, shared by Guardrails and Fleet status. apply() rebuilds the data from the first state.
(function () {
  var baseF = JSON.stringify(AM_FLEET), baseL = JSON.stringify(AM_LIMITS);
  function ag(id) { return AM_FLEET.filter(function (a) { return a.id === id; })[0]; }
  function win(prov, group, id) {
    return amLim.prov(prov).groups.filter(function (g) { return g.name === group; })[0].windows.filter(function (w) { return w.id === id; })[0];
  }
  window.amScenario = {
    name: 'normal', meter: 'ok',
    apply: function (name, meter) {
      amScenario.name = name || 'normal'; if (meter) amScenario.meter = meter;
      window.AM_FLEET = JSON.parse(baseF); window.AM_LIMITS = JSON.parse(baseL); window.AM_FLOOR_BUDGET = 2000000;
      var s = amScenario.name, orch = null, c = amLim.prov('claude'), g = amLim.prov('agy');
      if (amScenario.meter === 'stale') { g.age = 22 * 60; g.stale = true; }
      if (amScenario.meter === 'none') { c.status = 'no-reading'; c.groups = []; }
      if (s === 'over') {            // floor budget crossed: every agent paused, the orchestrator too
        window.AM_FLOOR_BUDGET = 250000;
        AM_FLEET.forEach(function (a) { if (a.state === 'archived' || a.note) return; a.state = 'paused';
          a.reasons.push({ reason: 'budget', since: '11:06', detail: 'floor budget: 254.7k of 250.0k counted tokens' }); });
      }
      if (s === 'stop') {            // reviewer: third trip, process ended
        var rv = ag('reviewer'); rv.brk = 'stop'; rv.state = 'stopped';
        rv.reasons = [{ reason: 'breaker-stop', since: '11:12', detail: 'loop, trip 3: process ended. Only Restart clears it.' }];
        rv.trip.why = 'Grep "unwrap\\(" again ×5 while constrained · process ended 11:12'; rv.trip.at = '11:12'; rv.trip.n = 3;
      }
      if (s === 'limit') {           // qa paused by the meter: Antigravity, Claude and GPT models, 5 hour window
        win('agy', 'Claude and GPT models', '5h').pct = 91; g.age = 35;
        var qa = ag('qa'); delete qa.note; qa.state = 'paused';
        qa.reasons = [{ reason: 'limit', since: '11:05', until: '14:19', detail: 'Antigravity · Claude and GPT models · 5 hour 91 % (pause at 90 %)' }];
      }
      if (s === 'orch-budget') {
        var l = ag('lead'); l.counted = 612400; l.countedDay = 612400; l.tokens = 913000; l.state = 'paused';
        l.reasons = [{ reason: 'budget', since: '11:06', detail: '612.4k of 600.0k counted tokens' }]; orch = 'budget';
      }
      if (s === 'orch-limit') {      // the Claude Code 5 hour window at the pause mark: every Claude Code agent pauses
        win('claude', null, '5h').pct = 92; c.age = 12;
        AM_FLEET.forEach(function (a) { if (a.lp !== 'claude' || a.state === 'archived') return; a.state = 'paused';
          a.reasons.push({ reason: 'limit', since: '11:06', until: '12:19', detail: 'Claude Code · 5 hour 92 % (pause at 90 %)' }); });
        orch = 'limit';
      }
      if (s === 'orch-stop') {
        var o = ag('lead'); o.brk = 'stop'; o.state = 'stopped'; o.tool = 'Write outbox';
        o.reasons = [{ reason: 'breaker-stop', since: '11:06', detail: 'repeat, trip 3: process ended. Only Restart clears it.' }];
        o.trip = { rule: 'repeat', why: 'The same outbox message to api-dev ("status of INV-16?") 3 times in 10 min; steered 10:41, constrained 10:52 · process ended 11:06', at: '11:06', n: 3 };
        orch = 'stop';
      }
      amOrch.show(orch);
      document.querySelectorAll('[data-sc]').forEach(function (b) { b.classList.toggle('on', b.dataset.sc === s); });
      document.querySelectorAll('[data-meter]').forEach(function (b) { b.classList.toggle('on', b.dataset.meter === amScenario.meter); });
    }
  };
})();

// Live terminal drawer: any element with data-term="<agent id>" opens it. Esc or ✕ closes.
(function () {
  var screens = {
    'lead': '<span class="c8">╭─ claude · opus-5.5 · lead ───────────────────────────────╮</span>\n<span class="c6">›</span> New messages (1): from <b>reviewer</b> · <span class="c3">query</span> · INV-16 "may I keep grepping?"\n\n<span class="c15">●</span> reviewer is constrained by the breaker. Reading its summary before I sign off.\n\n<span class="c5">⏺ Read</span>(agents\\reviewer\\outbox\\to-lead-summary.json)\n  <span class="c8">⎿ Read 14 lines</span>\n\n<span class="c3">✻ Working…</span> <span class="c8">(182.4k tokens)</span>\n<span class="c6">></span> <span class="cursor"></span>',
    'api-dev': '<span class="c5">⏺ Bash</span>(cargo test -p invoice-api)\n  <span class="c8">⎿</span> test result: <span class="c1">FAILED</span>. 40 passed; 2 failed\n\n<span class="c6">›</span> <span class="c4">Circuit breaker: steer</span> — 8 tool errors in 10 min. Stop retrying the same fix.\n  Summarize what you tried and change approach, or ask lead.\n\n<span class="c15">●</span> Understood. Two tests fail on rounding; I tried the same edit twice.\n  Reading the rounding spec before another change.\n\n<span class="c3">✻ Working…</span> <span class="c8">(96.1k tokens)</span>\n<span class="c6">></span> <span class="cursor"></span>',
    'reviewer': '<span class="c5">⏺ Grep</span>(unwrap\\( in src/)\n  <span class="c8">⎿ 31 matches</span>\n<span class="c5">⏺ Grep</span>(unwrap\\( in src/)\n  <span class="c8">⎿ 31 matches</span>\n\n<span class="c6">›</span> <span class="c3">Circuit breaker: constrain</span> — same Grep 6 times in a row after a steer.\n  Go read-only. Summarize what you have and get lead\'s sign-off before more tool calls.\n\n<span class="c15">●</span> Read-only now. Sending lead a summary of the 31 unwrap() sites.\n<span class="c6">></span> <span class="cursor"></span>',
    'temp-7f3a': '<span class="c5">⏺ Read</span>(schema.sql)\n  <span class="c8">⎿ Read 118 lines</span>\n\n<span class="c3">[agent monitor] token cap reached: 21.3k of 20.0k. Paused after this turn.</span>\n<span class="c8">No wakes are sent while paused. Resume from Guardrails or here.</span>\n<span class="c6">></span> <span class="cursor"></span>',
    'qa': '<span class="c4">antigravity</span> <span class="c8">v1 · model sonnet-5.5</span>\n\n<span class="c3">Brief unconfirmed. Reported to lead. Queue held until the brief is confirmed.</span>\n<span class="c6">❯</span> <span class="cursor"></span>',
    'researcher': '<span class="c3">gemini: login check failed</span> <span class="c8">(exit 41 · "not authenticated")</span>\n<span class="c8">Agent not started. Log in from this pane.</span>'
  };
  var d = document.createElement('div');
  d.className = 'tdrawer'; d.hidden = true; d.id = 'tdrawer';
  d.innerHTML = '<div class="term-bar"><span class="avatar" id="td-av" style="width:20px;height:20px">LD</span><b id="td-name">lead</b><span id="td-state"></span>' +
    '<span id="td-brk"></span><span class="faint xs">watching live · PTY</span><span class="grow"></span><span class="faint xs">120×32</span>' +
    '<a class="btn sm" id="td-open" href="agent-detail.html">Open detail ↗</a><button class="btn sm ghost" id="td-x" title="Close (Esc)">✕</button></div>' +
    '<div class="terminal" id="td-term"></div>' +
    '<div class="tin"><input class="input" id="td-in" placeholder="Type into the terminal · Enter sends · keys go straight to the PTY"><button class="btn primary" id="td-send">Send</button></div>' +
    '<div class="term-foot"><span id="td-foot">● Typing goes to this agent\'s terminal</span><span>Ctrl+Shift+V paste</span><span class="grow"></span><span>Typing is held while a permission prompt waits</span></div>';
  document.addEventListener('DOMContentLoaded', function () { document.body.appendChild(d); });
  function open(id) {
    var a = (window.AM_FLEET || []).filter(function (x) { return x.id === id; })[0] || { id: id, av: id.slice(0, 2).toUpperCase(), cls: '', state: 'idle', brk: 'none', last: '' };
    document.getElementById('td-av').textContent = a.av; document.getElementById('td-av').className = 'avatar ' + a.cls;
    document.getElementById('td-name').textContent = a.id;
    document.getElementById('td-state').innerHTML = amFmt.state(a);
    document.getElementById('td-brk').innerHTML = a.brk !== 'none' ? amFmt.brk(a.brk) : '';
    var dead = a.state === 'archived' || a.note === 'not logged in';
    document.getElementById('td-term').innerHTML = screens[id] || (dead
      ? '<span class="c8">No process. Agent archived; folder and memory kept.\nRestore it to start the terminal again.</span>'
      : '<span class="c8">… earlier output …</span>\n<span class="c15">●</span> Waiting for the next message.\n<span class="c6">></span> <span class="cursor"></span>');
    var inp = document.getElementById('td-in'); inp.disabled = dead;
    inp.placeholder = dead ? 'No running process to type into' : 'Type into ' + a.id + '\'s terminal · Enter sends · keys go straight to the PTY';
    document.getElementById('td-foot').textContent = dead ? '○ No process' : '● Typing goes to ' + a.id + '\'s terminal';
    d.hidden = false; if (!dead) inp.focus();
  }
  function send() {
    var inp = document.getElementById('td-in'); if (!inp.value) return;
    var t = document.getElementById('td-term');
    t.innerHTML = t.innerHTML.replace(/<span class="cursor"><\/span>$/, '') + inp.value.replace(/</g, '&lt;') + '\n<span class="c8">(typed by you)</span>\n<span class="c6">></span> <span class="cursor"></span>';
    t.scrollTop = t.scrollHeight; inp.value = '';
  }
  document.addEventListener('click', function (e) {
    var b = e.target.closest('[data-term]');
    if (b) { e.preventDefault(); e.stopPropagation(); open(b.dataset.term); return; }
    if (e.target.closest('#td-x')) d.hidden = true;
    if (e.target.closest('#td-send')) send();
  }, true);
  document.addEventListener('keydown', function (e) {
    if (e.key === 'Escape' && !d.hidden) d.hidden = true;
    if (e.key === 'Enter' && e.target.id === 'td-in') send();
  });
  window.amTerm = { open: open };
})();
