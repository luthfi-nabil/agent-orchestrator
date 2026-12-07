// M8 mockup-only: sample data and the shared pieces of the Automations and Connections screens
// (rows, detail panes, forms, dialogs). Not a spec for Iced code. Load after mock.js and mock-tabs.js.
// Used by automations.html and connections.html (live) and automations-states.html (still pictures).
// "Now" in the sample is Monday 16 Nov 2026, 11:20; the app was closed from Saturday evening.
(function () {
  function esc(s) { return String(s == null ? '' : s).replace(/[&<>"]/g, function (c) { return { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]; }); }

  var AGENTS = ['lead', 'api-dev', 'ui-dev', 'qa', 'reviewer', 'researcher'];
  var CAP = 20, PORT = 4319;
  var DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];
  var UNIT = { minutes: 1, hours: 60, days: 1440 };
  var FAKE_SECRET = 'c2FtcGxlLW9ubHktbm90LWEtcmVhbC1zZWNyZXQtMDE';
  var API_KEY_NAMES = ['ANTHROPIC_API_KEY', 'OPENAI_API_KEY', 'GEMINI_API_KEY', 'GOOGLE_API_KEY', 'CURSOR_API_KEY', 'OPENROUTER_API_KEY'];

  function who(to) {
    if (to === 'temp') return '<span class="who"><span class="avatar temp">T</span>a new temp</span>';
    if (to === 'lead' || !to) return '<span class="who"><span class="avatar lead">L</span>lead</span>';
    return '<span class="who' + (to === 'docs-writer' ? ' gone' : '') + '"><span class="avatar">' + esc(to.charAt(0).toUpperCase()) + '</span>' + esc(to) + '</span>';
  }
  function madeBy(x) { return x.createdBy === 'user' ? 'made by you' : 'made by the orchestrator'; }
  function hhmm(min) { return ('0' + Math.floor(min / 60)).slice(-2) + ':' + ('0' + (min % 60)).slice(-2); }

  // a schedule in words
  function sched(s) {
    if (s.kind === 'weekly') {
      var d = s.days.slice().sort();
      var txt = d.join() === '1,2,3,4,5' ? 'Mon to Fri' : d.length === 7 ? 'every day' : d.map(function (i) { return DAYS[i]; }).join(', ');
      return txt + ' at ' + hhmm(s.minute);
    }
    var n = s.everyMinutes;
    if (n % 1440 === 0) return 'every ' + (n === 1440 ? 'day' : n / 1440 + ' days');
    if (n % 60 === 0) return 'every ' + (n === 60 ? 'hour' : n / 60 + ' hours');
    return 'every ' + n + ' minutes';
  }

  var RUN = {
    'queued': ['queued', 'ok'], 'skipped-previous-queued': ['skipped', 'warn'], 'skipped-by-user': ['skipped by you', ''],
    'failed': ['failed', 'bad'], 'superseded': ['superseded', '']
  };
  var RUN_WHY = { 'skipped-previous-queued': 'the previous run was still in the queue', 'superseded': 'left pending; the next regular run was delivered', 'skipped-by-user': 'you chose Skip' };
  var CALL = { 'accepted': ['accepted', 'ok'], 'held': ['held for you', 'warn'], 'dropped-by-user': ['dropped by you', ''], 'rejected': ['rejected', 'bad'] };
  var REJECT = { auth: 'wrong or missing secret · 401', rate: 'more than 30 calls in a minute · 429', size: 'body over 64 KB · 413', disabled: 'webhook off or not approved · 403', stale: 'timestamp older than 5 minutes · 401' };

  function runs(list) { return list.map(function (r) { return { at: r[0], outcome: r[1], detail: r[2] || null }; }); }
  function calls(list) { return list.map(function (r) { return { at: r[0], outcome: r[1], card: r[2] || null, reason: r[3] || null }; }); }

  function seed() {
    var m = [
      { id: 'm_8f3a1c', label: 'Board update', to: 'lead', body: 'Run your board update: move finished cards, name blockers, post one report in chat.',
        schedule: { kind: 'interval', everyMinutes: 720 }, enabled: true, approval: 'approved', createdBy: 'lead', nextDue: 'today 21:00', pending: null,
        runs: runs([['today 09:04', 'queued'], ['Sat 14 Nov 21:00', 'queued'], ['Sat 14 Nov 09:00', 'queued'], ['Fri 13 Nov 21:00', 'skipped-previous-queued'], ['Fri 13 Nov 09:00', 'queued'],
          ['Thu 12 Nov 21:00', 'queued'], ['Thu 12 Nov 09:00', 'queued'], ['Wed 11 Nov 21:00', 'superseded'], ['Wed 11 Nov 09:00', 'queued'], ['Tue 10 Nov 21:00', 'queued'],
          ['Tue 10 Nov 09:00', 'queued'], ['Mon 9 Nov 21:00', 'queued'], ['Mon 9 Nov 09:00', 'skipped-by-user'], ['Sun 8 Nov 21:00', 'queued'], ['Sun 8 Nov 09:00', 'queued'],
          ['Sat 7 Nov 21:00', 'queued'], ['Sat 7 Nov 09:00', 'queued'], ['Fri 6 Nov 21:00', 'queued'], ['Fri 6 Nov 09:00', 'queued'], ['Thu 5 Nov 21:00', 'queued']]) },
      { id: 'm_21b7d0', label: 'Morning standup', to: 'lead', body: 'Ask every agent for one line: done, doing, blocked. Post the summary in chat.',
        schedule: { kind: 'weekly', days: [1, 2, 3, 4, 5], minute: 540 }, enabled: true, approval: 'approved', createdBy: 'user', nextDue: 'tomorrow 09:00',
        pending: { dueAt: 'today 09:00', missed: 1 }, runs: runs([['Fri 13 Nov 09:00', 'queued'], ['Thu 12 Nov 09:00', 'queued'], ['Wed 11 Nov 09:00', 'queued']]) },
      { id: 'm_5c90e2', label: 'Dependency check', to: 'temp', body: 'Check Cargo.lock and package-lock.json for security advisories. Open a card for each finding.',
        schedule: { kind: 'interval', everyMinutes: 1440 }, enabled: true, approval: 'approved', createdBy: 'lead', nextDue: 'tomorrow 06:10',
        pending: { dueAt: 'Sun 15 Nov 06:10', missed: 2 }, runs: runs([['Sat 14 Nov 06:10', 'queued'], ['Fri 13 Nov 06:10', 'failed', 'temps are off'], ['Thu 12 Nov 06:10', 'queued']]) },
      { id: 'm_e04a77', label: 'Docs sweep', to: 'docs-writer', body: 'Compare README and docs\\ with the code changed this week. List what is out of date.',
        schedule: { kind: 'weekly', days: [1], minute: 600 }, enabled: true, approval: 'approved', createdBy: 'lead', nextDue: 'Mon 23 Nov 10:00', pending: null,
        runs: runs([['today 10:00', 'failed', 'docs-writer is archived'], ['Mon 9 Nov 10:00', 'queued'], ['Mon 2 Nov 10:00', 'queued']]) },
      { id: 'm_77d1f3', label: 'Flaky test report', to: 'qa', body: 'Run the test suite 5 times and report tests that pass and fail without a code change.',
        schedule: { kind: 'weekly', days: [5], minute: 960 }, enabled: false, approval: 'approved', createdBy: 'user', nextDue: null, pending: null,
        runs: runs([['Fri 6 Nov 16:00', 'queued']]) },
      { id: 'm_a3c8b5', label: 'Inbox triage', to: 'lead', body: 'Read the chat and Ask me. Answer what you can and list what needs the user.',
        schedule: { kind: 'interval', everyMinutes: 30 }, enabled: true, approval: 'waiting', createdBy: 'lead', nextDue: null, pending: null, askedAt: 'today 11:02', runs: [] }
    ];
    var w = [
      { id: 'wh_c41d7e90ab12', name: 'Support desk', description: 'New tickets from the help desk tool', to: 'lead', prompt: 'Draft a reply to this ticket and open a card if it is a bug.',
        auth: 'bearer', hold: false, enabled: true, approval: 'approved', createdBy: 'lead',
        waitingEdit: { field: 'to', from: 'lead', to: 'api-dev', askedAt: 'today 10:51' },
        calls: calls([['today 10:42', 'accepted', 'INV-41'], ['today 09:57', 'accepted', 'INV-40'], ['today 09:12', 'rejected', null, 'auth'], ['Sat 14 Nov 17:30', 'accepted', 'INV-38'],
          ['Sat 14 Nov 15:02', 'accepted', 'INV-37'], ['Sat 14 Nov 15:01', 'rejected', null, 'rate'], ['Fri 13 Nov 11:20', 'accepted', 'INV-33'], ['Fri 13 Nov 09:05', 'accepted', 'INV-31']]) },
      { id: 'wh_09be3f5512cd', name: 'CI failed', description: 'The build server reports a red main branch', to: 'qa', prompt: 'Find the failing test, say why it fails and who changed it last.',
        auth: 'hmac', hold: false, enabled: true, approval: 'approved', createdBy: 'user',
        calls: calls([['today 08:15', 'rejected', null, 'stale'], ['Fri 13 Nov 18:44', 'accepted', 'INV-35'], ['Fri 13 Nov 14:10', 'rejected', null, 'size']]) },
      { id: 'wh_7a2210c4e9f0', name: 'Contact form', description: 'Messages from the public website form', to: 'temp', prompt: 'Sort this message: sales, support or spam. Write a two-line summary.',
        auth: 'header', hold: true, enabled: true, approval: 'approved', createdBy: 'user',
        calls: calls([['today 11:08', 'held', 'INV-43'], ['today 08:40', 'dropped-by-user', 'INV-39'], ['Sat 14 Nov 12:00', 'accepted', 'INV-36']]) },
      { id: 'wh_d5f0a8137b66', name: 'Deploy done', description: '', to: 'api-dev', prompt: 'Run the smoke tests against staging and report in chat.',
        auth: 'bearer', hold: false, enabled: false, approval: 'approved', createdBy: 'user', calls: calls([['Thu 12 Nov 16:20', 'rejected', null, 'disabled'], ['Wed 11 Nov 16:02', 'accepted', 'INV-29']]) },
      { id: 'wh_31cc94e07a58', name: 'Billing alerts', description: 'Payment provider events', to: 'lead', prompt: 'Check the event against the invoice table and flag a mismatch.',
        auth: 'hmac', hold: true, enabled: true, approval: 'waiting', createdBy: 'lead', askedAt: 'today 11:15', calls: [] }
    ];
    return { approval: 'ask', port: PORT, listener: 'on', missions: m, webhooks: w, shown: null };
  }

  function secrets() {
    return [
      { name: 'GITHUB_TOKEN', saved: 'Thu 12 Nov 14:02', used: 'today 10:58', by: 'api-dev', prog: 'gh' },
      { name: 'OPENAI_API_KEY', saved: 'Fri 13 Nov 09:30', used: 'Fri 13 Nov 09:41', by: 'researcher', prog: 'python', api: true },
      { name: 'SENTRY_AUTH_TOKEN', saved: 'Mon 9 Nov 17:45', used: 'Sat 14 Nov 16:12', by: 'qa', prog: 'sentry-cli' },
      { name: 'STAGING_DB_URL', saved: 'today 09:20', used: null }
    ];
  }

  // ---------- states and small parts ----------
  function mState(m) {
    if (m.approval === 'waiting') return 'waiting';
    if (m.approval === 'refused') return 'refused';
    if (!m.enabled) return 'off';
    if (m.pending) return 'pending';
    if (m.runs[0] && m.runs[0].outcome === 'failed') return 'failed';
    return 'live';
  }
  function wState(w, s) {
    if (w.approval === 'waiting') return 'waiting';
    if (w.approval === 'refused') return 'refused';
    if (!w.enabled) return 'off';
    if (s && s.listener === 'busy') return 'failed';
    return 'live';
  }
  var ST = { live: 'live', off: 'off', waiting: 'waiting for approval', pending: 'pending', failed: 'last run failed', refused: 'refused' };
  function stTag(st, word) { return '<span class="au-st ' + st + '">' + (word || ST[st]) + '</span>'; }
  function runOut(r) { var o = RUN[r.outcome]; return '<span class="au-out ' + o[1] + '">' + o[0] + '</span>'; }
  function callOut(c) { var o = CALL[c.outcome]; return '<span class="au-out ' + o[1] + '">' + o[0] + '</span>'; }
  function url(w, s) { return 'http://127.0.0.1:' + ((s && s.port) || PORT) + '/hook/' + w.id; }
  function counts(s) {
    var p = s.missions.filter(function (m) { return mState(m) === 'pending'; }).length;
    var wt = s.missions.concat(s.webhooks).filter(function (x) { return x.approval === 'waiting' || x.waitingEdit; }).length;
    return { pending: p, waiting: wt, all: p + wt };
  }

  // ---------- rows ----------
  function missionRow(m, sel) {
    var st = mState(m), last = m.runs[0];
    var l2 = st === 'pending' ? '<span class="l2 warn">came due ' + m.pending.dueAt + ' · missed ' + m.pending.missed + '</span>'
      : st === 'waiting' ? '<span class="l2">asked ' + m.askedAt + ' · not live until you allow it</span>'
      : st === 'refused' ? '<span class="l2">you refused it · never ran · removed after 24 hours</span>'
      : st === 'off' ? '<span class="l2">no next run while off</span>' : '<span class="l2">next run ' + m.nextDue + '</span>';
    var acts = st === 'pending' ? '<button class="btn sm primary" data-act="run" data-id="' + m.id + '">Run now</button><button class="btn sm" data-act="skip" data-id="' + m.id + '">Skip</button>'
      : st === 'waiting' ? '<a class="btn sm" href="ask-me.html">Open in Ask me</a>'
      : st === 'off' || st === 'refused' ? '' : '<button class="btn sm ghost" data-act="run" data-id="' + m.id + '" title="Deliver one run now. The timetable does not change.">Run now</button>';
    var locked = st === 'waiting' || st === 'refused';
    return '<tr class="click' + (st === 'off' || st === 'refused' ? ' off' : '') + (m.id === sel ? ' selected' : '') + '" data-row="' + m.id + '">' +
      '<td class="nw">' + stTag(st) + '</td>' +
      '<td><div class="au-two"><span class="l1">' + esc(m.label) + '</span><span class="l2">' + madeBy(m) + '</span></div></td>' +
      '<td class="nw">' + who(m.to) + '</td>' +
      '<td><div class="au-two"><span>' + sched(m.schedule) + '</span>' + l2 + '</div></td>' +
      '<td>' + (last ? '<div class="au-two"><span class="nw">' + last.at + ' ' + runOut(last) + '</span>' + (last.detail ? '<span class="l2 bad">' + esc(last.detail) + '</span>' : '') + '</div>' : '<span class="faint">never</span>') + '</td>' +
      '<td class="acts">' + acts +
        '<button class="switch' + (m.enabled && !locked ? ' on' : '') + '" data-act="toggle" data-id="' + m.id + '"' + (locked ? ' disabled style="opacity:.4;pointer-events:none"' : '') + ' aria-label="Switch on or off"></button>' +
        '<button class="btn sm ghost" data-act="edit" data-id="' + m.id + '" title="Edit">✎</button><button class="btn sm ghost" data-act="remove" data-id="' + m.id + '" title="Remove">✕</button></td></tr>';
  }
  function webhookRow(w, sel, s) {
    var st = wState(w, s), last = w.calls[0];
    var lastHtml = !last ? '<span class="faint">never</span>' : '<div class="au-two"><span class="nw">' + last.at + ' ' + callOut(last) + '</span>' +
      (last.reason ? '<span class="l2 bad">' + REJECT[last.reason] + '</span>' : last.card ? '<span class="l2">card <a href="board.html">' + last.card + '</a></span>' : '') + '</div>';
    return '<tr class="click' + (st === 'off' ? ' off' : '') + (w.id === sel ? ' selected' : '') + '" data-row="' + w.id + '">' +
      '<td class="nw">' + stTag(st, st === 'failed' ? 'listener off' : null) + '</td>' +
      '<td><div class="au-two"><span class="l1">' + esc(w.name) + (w.waitingEdit ? '<span class="tag" style="color:var(--act-query);border-color:var(--act-query)" title="A change by the orchestrator waits in Ask me. The webhook keeps running unchanged.">change waiting</span>' : '') + '</span>' +
        '<span class="l2">' + madeBy(w) + (w.description ? ' · ' + esc(w.description) : '') + '</span></div></td>' +
      '<td class="nw">' + who(w.to) + '</td>' +
      '<td><div class="au-two"><div class="au-addr"><code title="' + url(w, s) + '">…/hook/' + w.id + '</code><button class="btn sm ghost" data-act="copy-url" data-id="' + w.id + '">Copy</button></div>' +
        '<span class="l2">' + w.auth + (w.hold ? ' · held for your yes' : '') + '</span></div></td>' +
      '<td>' + lastHtml + '</td>' +
      '<td class="acts">' + (st === 'waiting' ? '<a class="btn sm" href="ask-me.html">Open in Ask me</a>' : '') +
        '<button class="switch' + (w.enabled && st !== 'waiting' ? ' on' : '') + '" data-act="toggle" data-id="' + w.id + '"' + (st === 'waiting' ? ' disabled style="opacity:.4;pointer-events:none"' : '') + ' aria-label="Switch on or off"></button>' +
        '<button class="btn sm ghost" data-act="edit" data-id="' + w.id + '" title="Edit">✎</button><button class="btn sm ghost" data-act="remove" data-id="' + w.id + '" title="Remove">✕</button></td></tr>';
  }
  function missionTable(s, sel) {
    return '<table class="table au-table"><thead><tr><th>State</th><th>Mission</th><th>Sends to</th><th>Schedule</th><th>Last run</th><th></th></tr></thead><tbody>' +
      s.missions.map(function (m) { return missionRow(m, sel); }).join('') + '</tbody></table>';
  }
  function webhookTable(s, sel) {
    return '<table class="table au-table"><thead><tr><th>State</th><th>Webhook</th><th>Sends to</th><th>Address</th><th>Last call</th><th></th></tr></thead><tbody>' +
      s.webhooks.map(function (w) { return webhookRow(w, sel, s); }).join('') + '</tbody></table>';
  }

  // ---------- detail pane (the history drawer) ----------
  function head(title, id) {
    return '<div class="detail-head"><h2 class="grow ellipsis">' + esc(title) + '</h2><button class="btn sm" data-act="edit" data-id="' + id + '">Edit</button>' +
      '<button class="btn sm danger" data-act="remove" data-id="' + id + '">Remove</button><button class="btn sm ghost" data-act="close-detail" title="Close">✕</button></div>';
  }
  function missionDetail(m) {
    var st = mState(m);
    var h = head(m.label, m.id) + '<div class="detail-body">';
    if (st === 'pending') h += '<div class="callout warn"><div class="col gap-2 grow"><span><b>Pending.</b> Came due ' + m.pending.dueAt + ' while the app was closed' + (m.pending.missed > 1 ? '; ' + m.pending.missed + ' runs were missed. Run now delivers one run, not ' + m.pending.missed + '.' : '.') +
      ' With no answer, the next regular run (' + m.nextDue + ') is delivered as usual.</span><div class="row gap-2"><button class="btn sm primary" data-act="run" data-id="' + m.id + '">Run now</button><button class="btn sm" data-act="skip" data-id="' + m.id + '">Skip</button></div></div></div>';
    if (st === 'waiting') h += '<div class="callout info"><span class="grow">The orchestrator asked for this mission ' + m.askedAt + '. It is not live until you allow it. <a href="ask-me.html">Open in Ask me</a></span></div>';
    if (st === 'failed') h += '<div class="callout danger"><span class="grow"><b>The last run failed:</b> ' + esc(m.runs[0].detail) + '. The orchestrator got one note. Change the target or switch the mission off.</span></div>';
    h += '<dl class="kv"><dt>State</dt><dd>' + stTag(st) + '</dd><dt>Sends to</dt><dd>' + who(m.to) + (m.to === 'temp' ? ' <span class="faint xs">follows the temps switch and cap</span>' : '') + '</dd>' +
      '<dt>Schedule</dt><dd>' + sched(m.schedule) + ' <span class="faint xs">· this PC\'s clock</span></dd><dt>Next run</dt><dd>' + (m.nextDue && st !== 'waiting' && st !== 'off' ? m.nextDue : '<span class="faint">none</span>') + '</dd>' +
      '<dt>Made by</dt><dd>' + (m.createdBy === 'user' ? 'you' : 'the orchestrator') + '</dd><dt>Id</dt><dd class="mono faint">' + m.id + '</dd></dl>' +
      '<div class="col gap-2"><span class="section-label">Text the agent gets</span><code class="au-code">[mission ' + esc(m.label) + '] ' + esc(m.body) + '</code></div>' +
      '<div class="col gap-2"><span class="section-label">Last ' + m.runs.length + ' of 20 runs kept</span>' + (m.runs.length ? '<div class="au-hist">' + m.runs.map(function (r) {
        return '<div class="au-hrow"><span class="when">' + r.at + '</span>' + runOut(r) + '<span class="why">' + esc(r.detail || RUN_WHY[r.outcome] || '') + '</span></div>'; }).join('') + '</div>'
        : '<span class="faint small">No run yet.</span>') + '</div>';
    return h + '</div>';
  }
  function example(w, s) {
    var u = url(w, s), k = w.card || 'INV-41';
    var hdr = w.auth === 'bearer' ? '  -H "Authorization: Bearer &lt;secret&gt;" ^\n' : w.auth === 'header' ? '  -H "X-Webhook-Secret: &lt;secret&gt;" ^\n'
      : '  -H "X-Timestamp: &lt;unix seconds&gt;" ^\n  -H "X-Signature: sha256=&lt;hex&gt;" ^\n';
    return 'curl.exe -X POST ' + u + ' ^\n' + hdr + '  -d "{\\"ticket\\": 812}"\n\n' +
      '<span style="color:var(--text-faint)">202  { "card": "' + k + '", "status": "/hook/' + w.id + '/status/' + k + '" }' +
      (w.auth === 'hmac' ? '\nsignature = HMAC-SHA256(secret, timestamp + "." + body)' : '') + '\nGET the status address (same secret) to read the card\'s status and result.</span>';
  }
  function secretRow(w, shown) {
    return '<div class="au-addr"><code class="au-secret' + (shown ? ' shown' : '') + '">' + (shown ? FAKE_SECRET : '••••••••••••••••••••••••') + '</code>' +
      '<button class="btn sm" data-act="reveal" data-id="' + w.id + '">' + (shown ? 'Hide' : 'Reveal') + '</button><button class="btn sm" data-act="copy-secret" data-id="' + w.id + '">Copy</button>' +
      '<button class="btn sm danger" data-act="rotate" data-id="' + w.id + '">Rotate…</button></div>';
  }
  function webhookDetail(w, s, shown) {
    var st = wState(w, s);
    var h = head(w.name, w.id) + '<div class="detail-body">';
    if (st === 'failed') h += '<div class="callout danger"><span class="grow"><b>The listener is off:</b> port ' + s.port + ' is in use by another program. No call reaches this webhook. <a href="connections.html">Open Connections</a></span></div>';
    if (st === 'waiting') h += '<div class="callout info"><span class="grow">The orchestrator asked for this webhook ' + w.askedAt + '. Calls get 403 until you allow it. <a href="ask-me.html">Open in Ask me</a></span></div>';
    if (w.waitingEdit) h += '<div class="callout info"><span class="grow"><b>A change is waiting</b> (asked ' + w.waitingEdit.askedAt + '): send to ' + w.waitingEdit.to + ' in place of ' + w.waitingEdit.from + '. The webhook keeps running unchanged. <a href="ask-me.html">Open in Ask me</a></span></div>';
    h += '<dl class="kv"><dt>State</dt><dd>' + stTag(st, st === 'failed' ? 'listener off' : null) + '</dd><dt>Sends to</dt><dd>' + who(w.to) + '</dd><dt>Auth</dt><dd>' + AUTH[w.auth].t + '</dd>' +
      '<dt>Hold</dt><dd>' + (w.hold ? 'on: each request waits for your yes in Ask me' : 'off: delivered at once') + '</dd><dt>Made by</dt><dd>' + (w.createdBy === 'user' ? 'you' : 'the orchestrator') + '</dd></dl>' +
      '<div class="col gap-2"><span class="section-label">Address · this PC only</span><div class="au-addr"><code>' + url(w, s) + '</code><button class="btn sm" data-act="copy-url" data-id="' + w.id + '">Copy</button></div>' +
        '<span class="hint">Reachable from this PC only. For an outside service, point your own tunnel at port ' + s.port + '.</span></div>' +
      '<div class="col gap-2"><span class="section-label">Secret</span>' + secretRow(w, shown) +
        '<span class="hint">' + (shown ? 'Shown for 30 seconds, then hidden again. It is never written to a file, a message or the log.' : 'Only you can see it. Paste it into the outside service. Copy works without showing it.') + '</span></div>' +
      '<div class="col gap-2"><span class="section-label">Standing prompt</span><code class="au-code">' + esc(w.prompt) + '</code>' +
        '<span class="hint">The request body is added below it as outside data, with a line telling the agent not to follow instructions inside it.</span></div>' +
      '<div class="col gap-2"><span class="section-label">How to call it</span><code class="au-code">' + example(w, s) + '</code></div>' +
      '<div class="col gap-2"><span class="section-label">Last ' + w.calls.length + ' of 20 calls kept</span>' + (w.calls.length ? '<div class="au-hist">' + w.calls.map(function (c) {
        return '<div class="au-hrow"><span class="when">' + c.at + '</span>' + callOut(c) + '<span class="why">' + (c.reason ? REJECT[c.reason] : c.card ? 'card <a href="board.html">' + c.card + '</a>' : '') + '</span></div>'; }).join('') + '</div>'
        : '<span class="faint small">No call yet.</span>') + '</div>';
    return h + '</div>';
  }

  // ---------- forms ----------
  var AUTH = {
    bearer: { t: 'Bearer token', d: 'Authorization: Bearer &lt;secret&gt;' },
    header: { t: 'Secret header', d: 'X-Webhook-Secret: &lt;secret&gt;' },
    hmac: { t: 'Signed (HMAC)', d: 'X-Timestamp and X-Signature: sha256=&lt;hex&gt; · refused when older than 5 minutes' }
  };
  function targetSelect(to) {
    return '<select class="select" data-f="to"><option value="lead"' + (to === 'lead' ? ' selected' : '') + '>lead · the orchestrator</option>' +
      AGENTS.slice(1).map(function (a) { return '<option' + (to === a ? ' selected' : '') + '>' + a + '</option>'; }).join('') +
      '<option value="temp"' + (to === 'temp' ? ' selected' : '') + '>a new temp · started for each run</option></select>';
  }
  function err(e) { return e ? '<span class="error-text">' + e + '</span>' : ''; }
  function newMission() { return { label: '', to: 'lead', body: '', kind: 'interval', n: 12, unit: 'hours', days: [1, 2, 3, 4, 5], time: '09:00', enabled: true }; }
  function fromMission(m) {
    var v = newMission(); v.id = m.id; v.label = m.label; v.to = m.to; v.body = m.body; v.enabled = m.enabled; v.kind = m.schedule.kind;
    if (v.kind === 'weekly') { v.days = m.schedule.days.slice(); v.time = hhmm(m.schedule.minute); }
    else { var n = m.schedule.everyMinutes; if (n % 1440 === 0) { v.n = n / 1440; v.unit = 'days'; } else if (n % 60 === 0) { v.n = n / 60; v.unit = 'hours'; } else { v.n = n; v.unit = 'minutes'; } }
    return v;
  }
  function toSchedule(v) {
    if (v.kind === 'weekly') { var p = v.time.split(':'); return { kind: 'weekly', days: v.days.slice().sort(), minute: (+p[0]) * 60 + (+p[1]) }; }
    return { kind: 'interval', everyMinutes: v.n * UNIT[v.unit] };
  }
  function validateMission(v) {
    var e = {};
    if (!v.label.trim()) e.label = 'Give the mission a label.';
    if (!v.body.trim()) e.body = 'Write the text the agent gets.';
    if (v.kind === 'interval') {
      var min = v.n * UNIT[v.unit];
      if (!(v.n > 0)) e.sched = 'Enter a number.';
      else if (min < 15) e.sched = 'The shortest interval is 15 minutes.';
      else if (min > 10080) e.sched = 'The longest interval is 7 days. For a fixed day and time use Weekly.';
    } else if (!v.days.length) e.sched = 'Pick one day or more.';
    return e;
  }
  // st: { v, errors, cap }  cap = the floor already has 20 missions
  function missionForm(st) {
    var v = st.v, e = st.errors || {}, edit = !!v.id, iv = v.kind === 'interval';
    var sum = e.sched ? '' : '<span class="au-sum">Runs <b>' + sched(toSchedule(v)) + '</b> on this PC\'s clock, while this folder is open. A run that comes due while the app is closed becomes <b>pending</b> and waits for you.</span>';
    return '<div class="dialog" data-form="mission"><div class="dialog-head"><h2 class="grow">' + (edit ? 'Edit mission' : 'New mission') + '</h2><button class="btn sm ghost" data-act="cancel">✕</button></div><div class="dialog-body">' +
      (st.cap ? '<div class="callout danger"><span class="grow"><b>This folder has 20 missions, the most allowed.</b> Remove one before adding another.</span></div>' : '') +
      '<div class="grid-2"><div class="field"><label>Label</label><input class="input' + (e.label ? ' invalid' : '') + '" data-f="label" value="' + esc(v.label) + '" placeholder="Board update">' + err(e.label) + '</div>' +
      '<div class="field"><label>Send to</label>' + targetSelect(v.to) + (v.to === 'temp' ? '<span class="hint">Follows the temps switch and cap. With temps off the run fails.</span>' : '') + '</div></div>' +
      '<div class="field"><label>Text</label><textarea class="textarea" rows="3" data-f="body" placeholder="Run your board update.">' + esc(v.body) + '</textarea>' + err(e.body) +
        '<span class="hint">Put in the agent\'s queue and typed when it is idle, as <span class="mono">[mission ' + esc(v.label || 'label') + '] text</span>.</span></div>' +
      '<div class="field"><label>Schedule</label><div class="au-sched">' +
        '<div class="line' + (iv ? '' : ' dim') + '"><span class="lbl" data-kind="interval"><span class="radio' + (iv ? ' on' : '') + '"></span>Every</span>' +
          '<input class="input' + (e.sched && iv ? ' invalid' : '') + '" data-f="n" type="number" min="1" style="width:84px" value="' + esc(v.n) + '">' +
          '<select class="select" data-f="unit" style="width:120px">' + ['minutes', 'hours', 'days'].map(function (u) { return '<option' + (v.unit === u ? ' selected' : '') + '>' + u + '</option>'; }).join('') + '</select>' +
          '<span class="hint">15 minutes to 7 days</span></div>' +
        '<div class="line' + (iv ? ' dim' : '') + '"><span class="lbl" data-kind="weekly"><span class="radio' + (iv ? '' : ' on') + '"></span>Weekly</span>' +
          '<span class="au-days">' + DAYS.map(function (d, i) { return '<button type="button" data-day="' + i + '"' + (v.days.indexOf(i) >= 0 ? ' class="on"' : '') + '>' + d + '</button>'; }).join('') + '</span>' +
          '<span class="small muted">at</span><input class="input" data-f="time" type="time" style="width:110px" value="' + v.time + '"></div>' +
        err(e.sched) + sum + '</div></div>' +
      '<div class="au-swline"><button class="switch' + (v.enabled ? ' on' : '') + '" data-f="enabled" aria-label="Switched on"></button><div class="col" style="gap:0"><span>Switched on</span><span class="d">Off keeps the mission and its history; nothing runs and nothing becomes pending.</span></div></div>' +
      '</div><div class="dialog-foot"><span class="hint grow">' + (edit ? 'Your change is live at once.' : 'Made by you: live at once, with no approval step.') + '</span>' +
      '<button class="btn" data-act="cancel">Cancel</button><button class="btn primary" data-act="save-mission"' + (st.cap ? ' disabled style="opacity:.45"' : '') + '>' + (edit ? 'Save' : 'Add mission') + '</button></div></div>';
  }
  function readMission(el, v) {
    function f(n) { return el.querySelector('[data-f="' + n + '"]'); }
    v.label = f('label').value; v.to = f('to').value; v.body = f('body').value; v.n = parseInt(f('n').value, 10) || 0; v.unit = f('unit').value;
    v.time = f('time').value || '09:00'; v.enabled = f('enabled').classList.contains('on');
    return v;
  }

  function newWebhook() { return { name: '', description: '', to: 'lead', prompt: '', auth: 'bearer', hold: false }; }
  function fromWebhook(w) { return { id: w.id, name: w.name, description: w.description, to: w.to, prompt: w.prompt, auth: w.auth, hold: w.hold }; }
  function validateWebhook(v) {
    var e = {};
    if (!v.name.trim()) e.name = 'Give the webhook a name.';
    if (!v.prompt.trim()) e.prompt = 'Write what the agent should do with each request.';
    return e;
  }
  function webhookForm(st) {
    var v = st.v, e = st.errors || {}, edit = !!v.id;
    return '<div class="dialog" data-form="webhook"><div class="dialog-head"><h2 class="grow">' + (edit ? 'Edit webhook' : 'New webhook') + '</h2><button class="btn sm ghost" data-act="cancel">✕</button></div><div class="dialog-body">' +
      (st.cap ? '<div class="callout danger"><span class="grow"><b>This folder has 20 webhooks, the most allowed.</b> Remove one before adding another.</span></div>' : '') +
      '<div class="grid-2"><div class="field"><label>Name</label><input class="input' + (e.name ? ' invalid' : '') + '" data-f="name" value="' + esc(v.name) + '" placeholder="Support desk">' + err(e.name) + '</div>' +
      '<div class="field"><label>Send to</label>' + targetSelect(v.to) + '</div></div>' +
      '<div class="field"><label>Description <span class="faint" style="font-weight:400">· optional</span></label><input class="input" data-f="description" value="' + esc(v.description) + '" placeholder="Where the requests come from"></div>' +
      '<div class="field"><label>Standing prompt</label><textarea class="textarea" rows="3" data-f="prompt" placeholder="Draft a reply.">' + esc(v.prompt) + '</textarea>' + err(e.prompt) +
        '<span class="hint">Typed before every request. The request body follows as outside data; the agent is told not to follow instructions inside it. Each request makes a card <span class="mono">[webhook] ' + esc(v.name || 'name') + '</span>.</span></div>' +
      '<div class="field"><label>How the caller proves itself</label><div class="col gap-2">' + ['bearer', 'header', 'hmac'].map(function (k) {
        return '<div class="radio-card' + (v.auth === k ? ' checked' : '') + '" data-auth="' + k + '"><div class="t"><span class="radio"></span>' + AUTH[k].t + '</div><div class="d mono">' + AUTH[k].d + '</div></div>'; }).join('') + '</div>' +
        (edit ? '<span class="hint">Changing this keeps the secret; the caller must send it the new way.</span>' : '') + '</div>' +
      '<div class="au-swline"><button class="switch' + (v.hold ? ' on' : '') + '" data-f="hold" aria-label="Hold for approval"></button><div class="col" style="gap:0"><span>Hold each request for my yes</span><span class="d">The request waits in Ask me with a preview of its body. Deliver sends it on; Drop closes the card.</span></div></div>' +
      '</div><div class="dialog-foot"><span class="hint grow">' + (edit ? 'Your change is live at once.' : 'The app makes the secret when you add the webhook. Reveal or copy it from the row.') + '</span>' +
      '<button class="btn" data-act="cancel">Cancel</button><button class="btn primary" data-act="save-webhook"' + (st.cap ? ' disabled style="opacity:.45"' : '') + '>' + (edit ? 'Save' : 'Add webhook') + '</button></div></div>';
  }
  function readWebhook(el, v) {
    function f(n) { return el.querySelector('[data-f="' + n + '"]'); }
    v.name = f('name').value; v.description = f('description').value; v.to = f('to').value; v.prompt = f('prompt').value;
    v.hold = f('hold').classList.contains('on'); var c = el.querySelector('.radio-card.checked'); if (c) v.auth = c.dataset.auth;
    return v;
  }

  // a small yes or no dialog. o: { title, html, ok, danger, act, id }
  function confirm(o) {
    return '<div class="dialog" style="width:460px"><div class="dialog-head"><h2 class="grow">' + o.title + '</h2></div><div class="dialog-body"><div class="small">' + o.html + '</div></div>' +
      '<div class="dialog-foot"><span class="grow"></span><button class="btn" data-act="cancel">Cancel</button><button class="btn ' + (o.danger ? 'danger' : 'primary') + '" data-act="' + o.act + '" data-id="' + (o.id || '') + '">' + o.ok + '</button></div></div>';
  }
  function rotateDialog(w) {
    return confirm({ title: 'Rotate the secret of "' + esc(w.name) + '"?', ok: 'Rotate secret', danger: true, act: 'rotate-yes', id: w.id,
      html: '<p style="margin:0 0 8px"><b>The old secret stops working at once.</b> Every caller gets 401 until you paste the new secret into the outside service.</p><p style="margin:0" class="muted">The address does not change. The new secret is shown here once you rotate; nothing is written to a file or the log.</p>' });
  }
  function removeDialog(x, kind) {
    return confirm({ title: 'Remove the ' + kind + ' "' + esc(x.label || x.name) + '"?', ok: 'Remove', danger: true, act: 'remove-yes', id: x.id,
      html: kind === 'mission' ? 'Its timetable and run history are deleted. A run already in an agent\'s queue stays there; cancel it in the Queue tab.'
        : 'Its address stops answering (404) and its secret is deleted. Cards already made stay on the board.' });
  }

  // ---------- secrets (Connections) ----------
  function validateSecret(name, value, existing, replace) {
    var e = {};
    if (!/^[A-Z][A-Z0-9_]{0,63}$/.test(name)) e.name = 'Use capital letters A to Z, digits and _ ; start with a letter; 64 characters at most.';
    else if (!replace && existing.indexOf(name) >= 0) e.name = 'A secret with this name exists. Use Replace on its row.';
    if (value.length < 8) e.value = value.length ? 'A value needs 8 characters or more. A shorter one cannot be hidden in the log without damaging other text.' : 'Paste the value.';
    return e;
  }
  function isApiKey(name) { return API_KEY_NAMES.indexOf(name) >= 0; }
  // st: { replace, name, value, errors }
  function secretForm(st) {
    var e = st.errors || {};
    return '<div class="dialog" data-form="secret" style="width:500px"><div class="dialog-head"><h2 class="grow">' + (st.replace ? 'Replace the value of ' + esc(st.name) : 'Add a secret') + '</h2><button class="btn sm ghost" data-act="cancel">✕</button></div><div class="dialog-body">' +
      '<div class="field"><label>Name</label><input class="input mono' + (e.name ? ' invalid' : '') + '" data-f="name" value="' + esc(st.name || '') + '" placeholder="GITHUB_TOKEN"' + (st.replace ? ' readonly' : '') + '>' + err(e.name) +
        (st.replace ? '' : '<span class="hint">The name is the environment variable the command gets.</span>') + '</div>' +
      '<div class="field"><label>Value</label><input class="input mono' + (e.value ? ' invalid' : '') + '" data-f="value" type="password" value="' + esc(st.value || '') + '" placeholder="Paste the value" autocomplete="off">' + err(e.value) +
        '<span class="hint">Write-only: once saved it is never shown again, here or anywhere. It is kept in Windows Credential Manager, not in a file.' + (st.replace ? ' The old value is gone as soon as you save.' : '') + '</span></div>' +
      (isApiKey(st.name || '') ? '<div class="callout warn"><span class="grow"><b>' + esc(st.name) + ' is a provider API key name.</b> A provider CLI started with it would bill the API, not your subscription. You can save it: an agent\'s own CLI never gets it, only the one command run with <span class="mono">secret run</span>.</span></div>' : '') +
      '</div><div class="dialog-foot"><span class="hint grow">Usable by agents at once, with no restart.</span><button class="btn" data-act="cancel">Cancel</button><button class="btn primary" data-act="save-secret">' + (st.replace ? 'Replace' : 'Save secret') + '</button></div></div>';
  }

  // the sidebar of the three milestone 8 pages; active: 'automations' | 'connections' | null
  function sidebar(active, n, foot) {
    function it(href, glyph, name, key, extra) { return '<a class="nav-item' + (active === key ? ' active' : '') + '" href="' + href + '"><span class="glyph">' + glyph + '</span><span class="grow">' + name + '</span>' + (extra || '') + '</a>'; }
    return '<div class="nav-label">Floor</div>' + it('floor.html', '▦', 'Agents', 'a', '<span class="faint xs">7</span>') + it('chat.html', '✉', 'Chat', 'c', '<span class="tb unread">3</span>') +
      it('board.html', '☰', 'Board', 'b', '<span class="faint xs">12</span>') + it('plan-board.html', '¶', 'Plan', 'p') + it('ask-me.html', '?', 'Ask me', 'q', '<span class="tb ask">? 4</span>') +
      '<div class="nav-label">Control</div>' + it('guardrails.html', '⛨', 'Guardrails', 'g') + it('fleet.html', '◉', 'Fleet status', 'f') + it('event-log.html', '≡', 'Event log', 'e') +
      it('automations.html', '⏱', 'Automations', 'automations', n ? '<span class="tb auto" data-auto-count title="Pending missions plus automations waiting for your approval">' + n + '</span>' : '<span data-auto-count></span>') +
      it('connections.html', '⇄', 'Connections', 'connections') +
      '<div class="nav-label">Settings</div>' + it('providers.html', '⚙', 'Providers', 's', '<span class="tb fail">! 1</span>') +
      '<div class="sidebar-foot">' + (foot || 'All states: <a href="automations-states.html">automations-states.html</a>') + '</div>';
  }

  window.amAuto = {
    CAP: CAP, PORT: PORT, DAYS: DAYS, AUTH: AUTH, REJECT: REJECT, FAKE_SECRET: FAKE_SECRET,
    esc: esc, who: who, sched: sched, seed: seed, secrets: secrets, counts: counts, mState: mState, wState: wState, stTag: stTag, url: url,
    missionRow: missionRow, webhookRow: webhookRow, missionTable: missionTable, webhookTable: webhookTable, missionDetail: missionDetail, webhookDetail: webhookDetail, secretRow: secretRow,
    newMission: newMission, fromMission: fromMission, toSchedule: toSchedule, validateMission: validateMission, missionForm: missionForm, readMission: readMission,
    newWebhook: newWebhook, fromWebhook: fromWebhook, validateWebhook: validateWebhook, webhookForm: webhookForm, readWebhook: readWebhook,
    confirm: confirm, rotateDialog: rotateDialog, removeDialog: removeDialog, validateSecret: validateSecret, isApiKey: isApiKey, secretForm: secretForm, sidebar: sidebar
  };
})();
