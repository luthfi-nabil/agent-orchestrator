/* =====================================================================
   mock-activity.js — milestone 12 (Feature 20), task M12-D01
   window.amActivity: mock data and one renderer for the Activity tab,
   used by activity.html (live) and activity-states.html (stills).
   Shapes follow plan-m12.md section 2.10 (ActivityEntry): a turn holds
   its children here only for the mock; the app groups entries by `turn`.
   ===================================================================== */
(function () {
  'use strict';

  // ---------- helpers ----------
  function esc(s) { return String(s == null ? '' : s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;'); }
  function dur(ms) {
    if (ms == null) return '';
    if (ms < 1000) return (ms / 1000).toFixed(1) + ' s';
    var s = Math.round(ms / 1000);
    if (s < 60) return (ms / 1000).toFixed(1) + ' s';
    var m = Math.floor(s / 60), r = s % 60;
    if (m < 60) return m + ' m ' + (r < 10 ? '0' : '') + r + ' s';
    return Math.floor(m / 60) + ' h ' + (m % 60) + ' m';
  }
  function secs(t) { var p = t.split(':'); return +p[0] * 3600 + +p[1] * 60 + +p[2]; }
  function hms(n) { function z(x) { return (x < 10 ? '0' : '') + x; } return z(Math.floor(n / 3600)) + ':' + z(Math.floor(n / 60) % 60) + ':' + z(n % 60); }
  var SHORT = 120;

  // ---------- constructors (one per record kind of plan 2.2) ----------
  var seq = 4700;
  function tool(t, name, input, o) {
    o = o || {};
    return { k: 'tool', seq: ++seq, t: t, tool: name, input: input, ok: o.ok === undefined ? true : o.ok, ms: o.ms, error: o.error,
      files: o.files || [], interrupt: !!o.interrupt, cut: !!o.cut, running: !!o.running, callId: 'toolu_01' + (seq * 7919).toString(36).toUpperCase() + 'xQ' };
  }
  function msgIn(t, from, act, work, subject) { return { k: 'msg-in', seq: ++seq, t: t, who: from, act: act, work: work, subject: subject }; }
  function msgOut(t, to, act, work, subject, failed) { return { k: 'msg-out', seq: ++seq, t: t, who: to, act: act, work: work, subject: subject, failed: failed }; }
  function delivery(t, o) { o.k = 'delivery'; o.seq = ++seq; o.t = t; return o; }
  function guard(t, what, level, rule, detail) { return { k: 'guard', seq: ++seq, t: t, what: what, level: level, rule: rule, detail: detail }; }
  function session(t, what, text) { return { k: 'session', seq: ++seq, t: t, what: what, text: text }; }
  function gap(why, from, to, text) { return { k: 'gap', seq: ++seq, t: from, why: why, from: from, to: to, text: text }; }
  function turn(n, t, o, kids) {
    o.k = 'turn'; o.seq = ++seq; o.n = n; o.t = t; o.kids = kids || []; return o;
  }

  // ---------- the full agent: api-dev on Claude Code ----------
  var LONG = 'cargo test -p invoice-api -- --nocapture --test-threads=1 totals::rounds_half_even totals::sums_line_items totals::vat_per_line routes::get_totals_404 routes::get_totals_ok';
  var HEREDOC = 'cat <<\'EOF\' > scripts\\seed_invoices.sql\n' + Array.apply(null, Array(40)).map(function (_, i) {
    return "INSERT INTO invoices (id, customer_id, net, vat_rate) VALUES (" + (1000 + i) + ", " + (i % 7 + 1) + ", " + (120 + i * 3) + ".50, 0.1100);";
  }).join('\n').slice(0, 1890) + '…';

  function fullItems() {
    seq = 4700;
    return [
      msgIn('09:12:03', 'lead', 'request', 'INV-14', 'Invoice totals endpoint'),
      delivery('09:12:39', { source: 'agent', who: 'lead', itemKind: 'messages', kindText: '1 message', mode: 'idle', proof: 'hook', outcome: 'delivered', ms: 600, item: 'q-0091' }),
      turn(9, '09:12:40', { ms: 1571000, end: 'stop', by: 'queue', source: 'agent', who: 'lead', kindText: 'request INV-14', prompt: 'New messages (1): from lead · request · INV-14 "Invoice totals endpoint"', tokens: '41.2k' }, [
        tool('09:12:44', 'Read', 'src\\routes\\mod.rs', { ms: 90 }),
        tool('09:12:47', 'Read', 'src\\invoice.rs', { ms: 80 }),
        tool('09:12:55', 'Grep', '"struct Invoice" in src', { ms: 210 }),
        tool('09:13:20', 'Glob', 'src/**/*.rs', { ms: 40 }),
        tool('09:15:02', 'Write', 'src\\routes\\totals.rs', { ms: 120, files: [{ path: 'src\\routes\\totals.rs', op: 'write' }] }),
        tool('09:15:40', 'Edit', 'src\\routes\\mod.rs', { ms: 150, files: [{ path: 'src\\routes\\mod.rs', op: 'edit' }] }),
        tool('09:17:11', 'Write', 'src\\totals.rs', { ms: 110, files: [{ path: 'src\\totals.rs', op: 'write' }] }),
        tool('09:18:30', 'Bash', HEREDOC, { ms: 300, cut: true }),
        tool('09:19:02', 'Bash', 'cargo build -p invoice-api', { ms: 31200 }),
        tool('09:21:15', 'Bash', LONG, { ms: 9400 }),
        tool('09:24:30', 'Read', 'tests\\api.rs', { ms: 70 }),
        tool('09:25:10', 'Edit', 'tests\\api.rs', { ms: 140, files: [{ path: 'tests\\api.rs', op: 'edit' }] }),
        tool('09:31:44', 'Bash', 'cargo test -p invoice-api', { ms: 6810 }),
        tool('09:38:40', 'Write', '.agentmonitor\\agents\\api-dev\\outbox\\to-lead-inv14-done.json', { ms: 60, files: [{ path: '.agentmonitor\\agents\\api-dev\\outbox\\to-lead-inv14-done.json', op: 'write' }] }),
        msgOut('09:38:44', 'lead', 'done', 'INV-14', 'Invoice totals endpoint: done')
      ]),
      msgIn('10:05:17', 'ui-dev', 'query', 'INV-14', 'Totals rounding: half-even or half-up?'),
      delivery('10:05:20', { source: 'agent', who: 'ui-dev', itemKind: 'messages', kindText: '1 message', mode: 'idle', proof: 'hook', outcome: 'delivered', ms: 500, item: 'q-0094' }),
      turn(10, '10:05:21', { ms: 263000, end: 'stop', by: 'queue', source: 'agent', who: 'ui-dev', kindText: 'query INV-14', prompt: 'New messages (1): from ui-dev · query · INV-14', tokens: '6.9k' }, [
        tool('10:05:30', 'Read', 'src\\totals.rs', { ms: 70 }),
        tool('10:06:02', 'Grep', '"round" in src', { ms: 180 }),
        msgOut('10:09:41', 'ui-dev', 'inform', 'INV-14', 'Rounding is half-even')
      ]),
      turn(11, '10:11:02', { ms: 88000, end: 'unknown', by: 'typed', prompt: 'check the migration before you go on', tokens: '3.1k' }, [
        tool('10:11:09', 'Read', 'migrations\\0008_vat_rate.sql', { ms: 60 }),
        tool('10:11:40', 'Bash', 'cargo sqlx migrate info', { ms: 1900 }),
        tool('10:12:21', 'Bash', 'cargo sqlx migrate run', { ok: null })
      ]),
      gap('app-closed', '10:12:30', '10:19:05', 'the app was closed'),
      session('10:19:05', 'restart', 'App started again · session resumed (claude -c) · turn 11 and 1 call closed as "not known"'),
      delivery('10:24:10', { source: 'user', who: 'you', itemKind: 'prompt', kindText: 'prompt', mode: 'idle', proof: 'none', outcome: 'failed', ms: 12000, item: 'q-0097',
        error: 'Text stayed in the input box after Enter and one retry (screen check). The queue paused.' }),
      delivery('10:26:38', { source: 'user', who: 'you', itemKind: 'prompt', kindText: 'prompt (Retry)', mode: 'idle', proof: 'hook', outcome: 'delivered', ms: 700, item: 'q-0097' }),
      turn(12, '10:26:40', { ms: 718000, end: 'stop', by: 'queue', source: 'user', who: 'you', kindText: 'prompt', prompt: 'Fix the gross total rounding (off by 0.01), then smoke-test the route on localhost.', tokens: '22.6k' }, [
        tool('10:26:44', 'Read', 'src\\totals.rs', { ms: 100 }),
        tool('10:26:51', 'Grep', '"round_half_even" in src', { ms: 200 }),
        tool('10:27:30', 'Edit', 'src\\totals.rs', { ms: 300, files: [{ path: 'src\\totals.rs', op: 'edit' }] }),
        tool('10:28:02', 'Write', 'tests\\totals_rounding.rs', { ms: 100, files: [{ path: 'tests\\totals_rounding.rs', op: 'write' }] }),
        tool('10:28:10', 'Bash', 'cargo test -p invoice-api', { ok: false, ms: 6800,
          error: 'Exit code 101\n\nrunning 43 tests\ntest totals::rounds_half_even ... FAILED\n\nthread \'totals::rounds_half_even\' panicked at src/totals.rs:41:9:\nassertion `left == right` failed\n  left: "12.34"\n right: "12.35"\n\ntest result: FAILED. 42 passed; 1 failed' }),
        tool('10:31:47', 'Edit', 'src\\totals.rs', { ms: 200, files: [{ path: 'src\\totals.rs', op: 'edit' }] }),
        tool('10:32:15', 'Bash', 'curl -s -H "Authorization: Bearer ***" http://localhost:8080/invoices/42/totals', { ms: 400 }),
        tool('10:33:02', 'Task', 'Check rounding edge cases in the totals tests', { ok: null }),
        msgOut('10:38:20', 'lead', 'done', 'INV-14', 'Rounding fixed: gross total matches'),
        msgOut('10:38:31', 'qa-bot', 'request', 'INV-14', 'Smoke test the totals route', 'unknown recipient "qa-bot"')
      ]),
      msgIn('10:39:58', 'lead', 'request', 'INV-16', 'Pagination on /invoices'),
      msgIn('10:39:59', 'lead', 'note', 'INV-16', 'Reviewer queued after INV-16'),
      delivery('10:40:01', { source: 'agent', who: 'lead', itemKind: 'messages', kindText: '2 messages (request + note)', mode: 'idle', proof: 'hook', outcome: 'delivered', ms: 500, item: 'q-0099' }),
      turn(13, '10:40:02', { ms: 387000, end: 'interrupted', by: 'queue', source: 'agent', who: 'lead', kindText: 'request + note INV-16', prompt: 'New messages (2): from lead · request · INV-16 "Pagination on /invoices" …', tokens: '12.4k' }, [
        tool('10:40:10', 'Read', 'src\\routes\\invoices.rs', { ms: 90 }),
        tool('10:41:22', 'Edit', 'src\\routes\\invoices.rs', { ms: 250, files: [{ path: 'src\\routes\\invoices.rs', op: 'edit' }] }),
        tool('10:42:05', 'Bash', 'cargo sqlx prepare', { ok: false, ms: 2100, error: 'error: set `DATABASE_URL` to use query macros online, or run `cargo sqlx prepare` to update the query cache' }),
        tool('10:43:11', 'Bash', 'cargo sqlx prepare', { ok: false, ms: 2000, error: 'error: set `DATABASE_URL` to use query macros online, or run `cargo sqlx prepare` to update the query cache' }),
        tool('10:44:08', 'Bash', 'cargo sqlx prepare', { ok: false, ms: 2000, error: 'error: set `DATABASE_URL` to use query macros online, or run `cargo sqlx prepare` to update the query cache' }),
        guard('10:44:12', 'breaker', 'steer', 'same failing command 3 times in 5 min', 'cargo sqlx prepare · a steer message was sent to api-dev'),
        tool('10:44:40', 'Bash', 'cargo sqlx prepare --database-url postgres://app:***@localhost:5432/invoices', { ok: false, interrupt: true, ms: 108600, error: 'Interrupted by the user (Esc), before a Steer.' })
      ]),
      delivery('10:46:29', { source: 'user', who: 'you', itemKind: 'prompt', kindText: 'prompt', mode: 'now', proof: 'hook', outcome: 'delivered', ms: 400, item: 'q-0101', note: 'interrupted the turn (Esc), then typed' }),
      turn(14, '10:46:31', { running: true, by: 'queue', source: 'user', who: 'you', steer: true, kindText: 'prompt', prompt: 'Use the staging database, not production.', tokens: '8.8k' }, [
        tool('10:46:38', 'Read', '.env.staging', { ms: 60 }),
        tool('10:46:52', 'Grep', '"DATABASE_URL" in .', { ms: 170 }),
        msgIn('10:47:40', 'lead', 'note', 'INV-16', 'Staging DB is read-only after 18:00'),
        tool('10:48:05', 'Edit', 'src\\db.rs', { ms: 220, files: [{ path: 'src\\db.rs', op: 'edit' }] }),
        tool('10:48:31', 'Bash', 'cargo sqlx prepare --database-url postgres://app:***@staging-db:5432/invoices', { ok: undefined, running: true })
      ])
    ];
  }

  // older pages for "Load older"
  var OLD_TOOLS = [['Read', 'Cargo.toml'], ['Grep', '"axum" in .'], ['Read', 'src\\main.rs'], ['Edit', 'src\\main.rs'], ['Bash', 'cargo check'], ['Read', 'README.md'], ['Glob', 'migrations/*.sql']];
  function olderTurn(n, start) {
    var s = secs(start), kids = [], k = 2 + (n % 3);
    for (var i = 0; i < k; i++) {
      var tt = OLD_TOOLS[(n + i) % OLD_TOOLS.length];
      kids.push(tool(hms(s + 8 + i * 40), tt[0], tt[1], { ms: 60 + i * 140, files: tt[0] === 'Edit' ? [{ path: tt[1], op: 'edit' }] : [] }));
    }
    return turn(n, start, { ms: (k * 40 + 30) * 1000, end: 'stop', by: n % 2 ? 'typed' : 'queue', source: 'user', who: 'you', kindText: 'prompt',
      prompt: ['Read the repo and say what is here', 'Add the health route', 'Set up sqlx', 'Add the invoices table', 'List what is missing for INV-14', 'Wire the router', 'Add tracing', 'Run clippy and fix'][(n - 1) % 8], tokens: (2 + n * 0.7).toFixed(1) + 'k' }, kids);
  }
  function olderPage(which) {
    seq = 4000 + which * 100;
    if (which === 1) return [olderTurn(5, '08:10:12'), olderTurn(6, '08:24:40'), msgIn('08:31:02', 'lead', 'inform', 'INV-12', 'Schema review passed'), olderTurn(7, '08:40:05'), olderTurn(8, '08:58:30')];
    return [session('06:58:02', 'start', 'Session started (claude --model sonnet-5.5) · brief confirmed by hook'),
      delivery('06:58:04', { source: 'app', who: 'app', itemKind: 'brief', kindText: 'start brief (code 3M8D)', mode: 'idle', proof: 'ack', outcome: 'delivered', ms: 2100, item: 'q-0001' }),
      olderTurn(1, '06:58:05'), olderTurn(2, '07:12:44'), olderTurn(3, '07:30:10'), olderTurn(4, '07:51:29')];
  }

  // ---------- a partial agent: docs-writer on Antigravity ----------
  function partialItems() {
    seq = 900;
    return [
      session('13:02:10', 'start', 'Session started (agy) · brief confirmed on screen'),
      delivery('13:02:12', { source: 'app', who: 'app', itemKind: 'brief', kindText: 'start brief (code 7KQ2)', mode: 'idle', proof: 'screen', outcome: 'delivered', ms: 1400, item: 'q-0002' }),
      turn(1, '13:02:13', { ms: 160000, end: 'stop', by: 'queue', source: 'app', who: 'app', kindText: 'start brief', screen: true, tokens: null, prompt: null }, []),
      msgIn('13:10:00', 'lead', 'request', 'DOC-3', 'User guide: the Activity tab'),
      delivery('13:10:02', { source: 'agent', who: 'lead', itemKind: 'messages', kindText: '1 message', mode: 'idle', proof: 'screen', outcome: 'delivered', ms: 1100, item: 'q-0003' }),
      turn(2, '13:10:03', { ms: 552000, end: 'stop', by: 'queue', source: 'agent', who: 'lead', kindText: 'request DOC-3', screen: true, tokens: null, prompt: null }, [
        msgOut('13:19:01', 'lead', 'done', 'DOC-3', 'Draft in docs/activity.md')
      ]),
      guard('13:21:40', 'limit', 'steer', 'Antigravity 5-hour window at 90 %', 'new work for this role goes to the next listed model'),
      turn(3, '13:22:05', { running: true, by: 'typed', screen: true, tokens: null, prompt: null }, [])
    ];
  }

  // ---------- Claude Code with its hooks silent for a while (fallback) ----------
  function fallbackItems() {
    seq = 7000;
    return [
      turn(20, '11:01:10', { ms: 64000, end: 'stop', by: 'queue', source: 'user', who: 'you', kindText: 'prompt', prompt: 'Add the cursor to the response', tokens: '4.2k' }, [
        tool('11:01:14', 'Read', 'src\\routes\\invoices.rs', { ms: 80 }),
        tool('11:01:40', 'Edit', 'src\\routes\\invoices.rs', { ms: 210, files: [{ path: 'src\\routes\\invoices.rs', op: 'edit' }] })
      ]),
      gap('telemetry-lost', '11:02:14', '11:09:40', 'hooks silent'),
      turn(21, '11:03:02', { ms: 291000, end: 'stop', by: 'queue', source: 'agent', who: 'lead', kindText: 'request INV-16', screen: true, tokens: null, prompt: null }, [
        msgOut('11:07:50', 'lead', 'query', 'INV-16', 'Max page size 200 or 500?')
      ]),
      turn(22, '11:09:41', { ms: 33000, end: 'stop', by: 'typed', prompt: 'go on', tokens: '1.9k' }, [
        tool('11:09:45', 'Read', 'src\\pagination.rs', { ms: 70 })
      ])
    ];
  }

  // ---------- the orchestrator: lead ----------
  function orchItems() {
    seq = 300;
    return [
      msgIn('10:38:20', 'api-dev', 'done', 'INV-14', 'Rounding fixed: gross total matches'),
      delivery('10:38:22', { source: 'agent', who: 'api-dev', itemKind: 'messages', kindText: '1 message', mode: 'idle', proof: 'hook', outcome: 'delivered', ms: 400, item: 'q-0310' }),
      turn(31, '10:38:23', { ms: 98000, end: 'stop', by: 'queue', source: 'agent', who: 'api-dev', kindText: 'done INV-14', prompt: 'New messages (1): from api-dev · done · INV-14', tokens: '5.4k' }, [
        tool('10:38:30', 'Read', '.agentmonitor\\tasks.json', { ms: 50 }),
        tool('10:38:51', 'Edit', '.agentmonitor\\tasks.json', { ms: 90, files: [{ path: '.agentmonitor\\tasks.json', op: 'edit' }] }),
        tool('10:39:30', 'Write', '.agentmonitor\\agents\\lead\\outbox\\to-api-dev-inv16.json', { ms: 40, files: [{ path: '.agentmonitor\\agents\\lead\\outbox\\to-api-dev-inv16.json', op: 'write' }] }),
        msgOut('10:39:58', 'api-dev', 'request', 'INV-16', 'Pagination on /invoices'),
        msgOut('10:39:59', 'api-dev', 'note', 'INV-16', 'Reviewer queued after INV-16'),
        tool('10:40:20', 'Write', '.agentmonitor\\requests\\temp-reviewer.json', { ms: 40, files: [{ path: '.agentmonitor\\requests\\temp-reviewer.json', op: 'write' }] })
      ]),
      session('10:40:25', 'temp', 'Temp temp-7f3a started from this request (shown in the event log too)')
    ];
  }

  function unknownItem() { return { k: 'unknown', seq: 9001, t: '10:50:02', raw: '{"v":2,"seq":9001,"kind":"review-note","turn":14,"src":"app","note":"…"}' }; }

  // ---------- filtering ----------
  var KINDS = [
    ['turn', '◆', 'Turns'], ['tool', '⚙', 'Tools'], ['msg', '✉', 'Messages'], ['queue', '⇣', 'Queue'],
    ['files', '✎', 'Files'], ['guard', '⛨', 'Guardrails'], ['session', '⏻', 'Session']
  ];
  function newState(o) {
    var s = { kinds: { turn: true, tool: true, msg: true, queue: true, files: true, guard: true, session: true }, failedOnly: false, q: '',
      expanded: {}, open: {}, filesOpen: false, found: null, pill: 0, older: 0, partial: false, off: false, empty: false, error: null, notice: null };
    for (var k in o || {}) s[k] = o[k];
    return s;
  }
  function allKinds(st) { for (var k in st.kinds) if (!st.kinds[k]) return false; return true; }
  function filtering(st) { return !allKinds(st) || st.failedOnly || !!st.q; }
  function textOf(e) {
    switch (e.k) {
      case 'tool': return [e.tool, e.input, e.error, (e.files || []).map(function (f) { return f.path; }).join(' ')].join(' ');
      case 'msg-in': case 'msg-out': return [e.who, e.act, e.work, e.subject, e.failed].join(' ');
      case 'delivery': return [e.who, e.kindText, e.error, e.note].join(' ');
      case 'guard': return [e.what, e.level, e.rule, e.detail].join(' ');
      case 'session': return e.text;
      case 'gap': return e.text;
      case 'turn': return [e.prompt, e.who, e.kindText].join(' ');
      default: return e.raw || '';
    }
  }
  function kindOk(e, st) {
    var K = st.kinds;
    if (e.k === 'tool') return K.tool || (K.files && e.files.length > 0 && e.ok === true);
    if (e.k === 'msg-in' || e.k === 'msg-out') return K.msg;
    if (e.k === 'delivery') return K.queue;
    if (e.k === 'guard') return K.guard;
    if (e.k === 'session' || e.k === 'gap') return K.session;
    return true;
  }
  function failedOk(e, st) {
    if (!st.failedOnly) return true;
    return (e.k === 'tool' && e.ok === false && !e.interrupt) || (e.k === 'delivery' && e.outcome === 'failed') || (e.k === 'msg-out' && !!e.failed);
  }
  function qOk(e, st) { return !st.q || textOf(e).toLowerCase().indexOf(st.q.toLowerCase()) >= 0; }
  function visible(e, st) { return kindOk(e, st) && failedOk(e, st) && qOk(e, st); }

  // ---------- counts ----------
  function counts(t) {
    var c = { tools: 0, failed: 0, files: {}, nfiles: 0 }; /* a still may show part of a turn: counts come from allKids */
    (t.allKids || t.kids).forEach(function (e) {
      if (e.k !== 'tool') return;
      c.tools++; if (e.ok === false && !e.interrupt) c.failed++;
      if (e.ok === true) e.files.forEach(function (f) { c.files[f.path] = 1; });
    });
    c.nfiles = Object.keys(c.files).length;
    return c;
  }
  function chipCounts(items) {
    var c = { turn: 0, tool: 0, msg: 0, queue: 0, files: 0, guard: 0, session: 0 };
    function one(e) {
      if (e.k === 'turn') { c.turn++; e.kids.forEach(one); }
      else if (e.k === 'tool') { c.tool++; if (e.ok === true && e.files.length) c.files++; }
      else if (e.k === 'msg-in' || e.k === 'msg-out') c.msg++;
      else if (e.k === 'delivery') c.queue++;
      else if (e.k === 'guard') c.guard++;
      else if (e.k === 'session' || e.k === 'gap') c.session++;
    }
    items.forEach(one);
    return c;
  }
  function fileList(items) {
    var m = {};
    items.forEach(function (t) {
      if (t.k !== 'turn') return;
      t.kids.forEach(function (e) {
        if (e.k !== 'tool' || e.ok !== true) return;
        e.files.forEach(function (f) {
          var r = m[f.path] || (m[f.path] = { path: f.path, n: 0, turn: 0, t: '', ops: {} });
          r.n++; r.turn = t.n; r.t = e.t; r.ops[f.op] = 1;
        });
      });
    });
    return Object.keys(m).map(function (k) { return m[k]; }).sort(function (a, b) { return secs(b.t) - secs(a.t); });
  }

  // ---------- text with search hits and masks ----------
  function mark(s, q) {
    var h = esc(s).replace(/\*\*\*/g, '<span class="ac-mask" title="Masked before it was written">***</span>');
    if (!q) return h;
    var re = new RegExp('(' + q.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/&/g, '&amp;').replace(/</g, '&lt;') + ')', 'ig');
    // do not mark inside tags
    return h.split(/(<[^>]+>)/).map(function (part) { return part.charAt(0) === '<' ? part : part.replace(re, '<mark class="ac-hit">$1</mark>'); }).join('');
  }
  function short(s) { s = String(s || '').replace(/\n/g, ' ⏎ '); return s.length > SHORT ? s.slice(0, SHORT) + '…' : s; }

  // ---------- rows ----------
  function res(e) {
    if (e.k === 'tool') {
      if (e.running) return '<span class="ac-res run" title="In progress">● running</span>';
      if (e.interrupt) return '<span class="ac-res int" title="Stopped by an interrupt; not counted as failed">⏹ interrupted</span>';
      if (e.ok === true) return '<span class="ac-res ok" title="Ended without an error">✓ ok</span>';
      if (e.ok === false) return '<span class="ac-res fail" title="PostToolUseFailure">✕ failed</span>';
      return '<span class="ac-res unk" title="The call was still open when its turn ended">? not known</span>';
    }
    if (e.k === 'delivery') return e.outcome === 'failed' ? '<span class="ac-res fail">✕ failed</span>' : '<span class="ac-res ok">✓ delivered</span>';
    if (e.k === 'msg-out') return e.failed ? '<span class="ac-res fail">✕ refused</span>' : '<span class="ac-res plain">sent</span>';
    if (e.k === 'msg-in') return '<span class="ac-res plain">received</span>';
    if (e.k === 'guard') return '<span class="ac-res plain ac-guard lv-' + e.level + '">' + e.level + '</span>';
    return '';
  }
  function srcChip(e) {
    if (e.source === 'user') return '<span class="src user">you</span>';
    if (e.source === 'agent') return '<span class="src agent">' + esc(e.who) + '</span>';
    if (e.source === 'automation') return '<span class="src auto">automation</span>';
    return '<span class="src app">app</span>';
  }
  var GLYPH = { tool: '⚙', 'msg-in': '↙', 'msg-out': '↗', delivery: '⇣', guard: '⛨', session: '⏻', unknown: '·' };
  var PROOF = { hook: 'proof: hook', ack: 'proof: .ack file', screen: 'proof: screen', none: 'no proof' };

  function rowHtml(e, st, o) {
    var q = st.q, open = !!st.open[e.seq], cls = 'ac-row k-' + e.k, main = '', d = '', bad = false, click = true;
    if (e.k === 'tool') {
      var files = e.ok === true ? e.files.map(function (f) { return '<span class="ac-file ' + f.op + '" title="' + (f.op === 'write' ? 'written' : 'edited') + '">' + mark(f.path.split('\\').pop(), q) + '</span>'; }).join('') : '';
      main = '<span class="tool">' + mark(e.tool, q) + '</span><span class="x inp" title="' + esc(short(e.input)) + '">' + mark(short(e.input), q) + '</span>' + files + (e.cut ? '<span class="ac-cut" title="Stored text cut at 2,000 characters">cut</span>' : '');
      d = e.running ? '<span style="color:var(--accent)">' + (o.runFor || '12 s') + '</span>' : dur(e.ms);
      bad = e.ok === false && !e.interrupt;
    } else if (e.k === 'msg-in' || e.k === 'msg-out') {
      main = '<span class="ac-lbl">' + (e.k === 'msg-in' ? 'from' : 'to') + '</span><b>' + mark(e.who, q) + '</b><span class="act ' + e.act + '">' + e.act + '</span><span class="mono xs faint">' + mark(e.work, q) + '</span><span class="x">' + mark(e.subject, q) + '</span>' +
        (e.failed ? '<span class="xs" style="color:var(--danger);white-space:nowrap">' + mark(e.failed, q) + '</span>' : '') +
        '<a class="xs" href="agent-detail.html#messages" title="Open this message in the Messages tab" style="white-space:nowrap">Messages ↗</a>';
      bad = !!e.failed; click = false;
    } else if (e.k === 'delivery') {
      main = '<span class="ac-lbl">' + (e.outcome === 'failed' ? 'Delivery' : 'Delivered') + '</span>' + srcChip(e) + '<span class="faint xs">' + mark(e.kindText, q) + '</span>' +
        (e.mode === 'now' ? '<span class="tag steer">steer · now</span>' : '<span class="ac-lbl">when idle</span>') + '<span class="ac-lbl">· ' + PROOF[e.proof] + '</span>' +
        (e.error ? '<span class="x xs" style="color:var(--danger)">' + mark(e.error, q) + '</span>' : e.note ? '<span class="x xs faint">' + mark(e.note, q) + '</span>' : '<span class="x"></span>');
      d = dur(e.ms); bad = e.outcome === 'failed';
    } else if (e.k === 'guard') {
      main = '<b class="ac-guard lv-' + e.level + '">' + (e.what === 'breaker' ? 'Circuit breaker' : e.what === 'limit' ? 'Usage limit' : e.what === 'budget' ? 'Token budget' : e.what) + ' · ' + e.level + '</b><span class="x">' + mark(e.rule, q) + ' <span class="faint">· ' + mark(e.detail, q) + '</span></span><a class="xs" href="guardrails.html" style="white-space:nowrap">Guardrails ↗</a>';
      click = false;
    } else if (e.k === 'session') {
      main = '<span class="x muted">' + mark(e.text, q) + '</span>'; click = false;
    } else if (e.k === 'unknown') {
      main = '<span class="ac-lbl">Unknown entry</span><span class="x inp">' + esc(e.raw) + '</span><span class="ac-lbl">written by a newer version; kept as it is</span>'; click = false;
    }
    if (bad) cls += ' bad';
    if (open) cls += ' sel';
    if (click) cls += ' click';
    var h = '<div class="' + cls + '"' + (click ? ' data-open="' + e.seq + '" tabindex="0"' : '') + '><span class="t">' + e.t + '</span><span class="g">' + (GLYPH[e.k] || '·') + '</span><span class="m">' + main + '</span>' + res(e) + '<span class="d">' + d + '</span></div>';
    if (open) h += openHtml(e, o);
    return h;
  }

  function openHtml(e, o) {
    var top = o.top ? ' top' : '';
    if (e.k === 'tool') {
      var len = e.input.length;
      return '<div class="ac-open' + top + '"><div class="oh"><span>Tool call · seq ' + e.seq + ' · call id ' + e.callId + '</span><span class="grow"></span>' +
        '<button class="btn sm" data-copy="input">Copy input</button>' + (e.error ? '<button class="btn sm" data-copy="error">Copy error</button>' : '') + '</div><div class="ob">' +
        '<span class="lab">Input as stored<span class="faint">· ' + len.toLocaleString('en') + ' characters' + (e.cut ? ', cut at 2,000 (setting activityInputChars)' : '') + ' · file contents are never stored</span></span>' +
        '<div class="ac-code">' + mark(e.input, '') + '</div>' +
        (e.error ? '<span class="lab">' + (e.interrupt ? 'Interrupted' : 'Error text') + '</span><div class="ac-code err">' + esc(e.error) + '</div>' : '') +
        '<dl class="kv"><dt>Result</dt><dd>' + res(e) + '</dd><dt>Started</dt><dd class="mono">2026-11-16 ' + e.t + '.214</dd><dt>Duration</dt><dd>' + (e.ms != null ? dur(e.ms) + ' <span class="faint">(hook times)</span>' : e.running ? 'running' : '<span class="faint">not known: the turn ended with the call open</span>') + '</dd>' +
        (e.files.length ? '<dt>Files</dt><dd>' + e.files.map(function (f) { return '<span class="mono">' + esc(f.path) + '</span> <span class="faint">(' + f.op + (e.ok === true ? '' : ', not counted: the call did not end ok') + ')</span>'; }).join('<br>') + '</dd>' : '') +
        '</dl></div></div>';
    }
    if (e.k === 'delivery') {
      return '<div class="ac-open top"><div class="oh"><span>Queue delivery · item ' + e.item + '</span><span class="grow"></span><a class="xs" href="agent-detail.html#queue">Open the Queue tab ↗</a></div><div class="ob"><dl class="kv">' +
        '<dt>Source</dt><dd>' + srcChip(e) + '</dd><dt>Kind</dt><dd>' + esc(e.kindText) + '</dd><dt>Mode</dt><dd>' + (e.mode === 'now' ? 'now (Steer)' : 'when idle') + '</dd>' +
        '<dt>Proof</dt><dd>' + PROOF[e.proof] + '</dd><dt>Outcome</dt><dd>' + res(e) + '</dd><dt>Took</dt><dd>' + dur(e.ms) + '</dd>' +
        (e.error ? '<dt>Reason</dt><dd style="color:var(--danger)">' + esc(e.error) + '</dd>' : '') + (e.note ? '<dt>Note</dt><dd>' + esc(e.note) + '</dd>' : '') + '</dl></div></div>';
    }
    return '';
  }

  function gapHtml(e, q) {
    var lost = e.why === 'telemetry-lost';
    var min = Math.round((secs(e.to) - secs(e.from)) / 60);
    var txt = lost ? '<b>Hooks silent from ' + e.from + ' to ' + e.to + '</b> (' + min + ' min): turns in this stretch come from the screen and have no tool calls.'
      : e.why === 'off' ? '<b>No capture from ' + e.from + ' to ' + e.to + '</b>: the activity log was off.'
      : '<b>No capture from ' + e.from + ' to ' + e.to + '</b> (' + min + ' min): the app was closed.';
    return '<div class="ac-gap' + (lost ? ' lost' : '') + '"><span class="g">⋯</span><span class="grow">' + txt + '</span><span class="faint">gap</span></div>';
  }

  function turnHtml(t, st, o) {
    var f = filtering(st), q = st.q;
    var kids = t.kids.filter(function (e) { return !f || visible(e, st); });
    var selfHit = st.kinds.turn && !st.failedOnly && qOk(t, st);
    if (f && !kids.length && !selfHit) return '';
    var asHeading = f && (!st.kinds.turn || !selfHit);
    var expanded = f ? kids.length > 0 : (st.expanded[t.n] !== undefined ? st.expanded[t.n] : !!t.running);
    var c = counts(t), part = t.screen;
    var how = t.by === 'queue'
      ? '<span class="how">via queue · ' + srcChip(t) + (t.steer ? '<span class="tag steer">steer</span>' : '') + '<span class="faint xs">' + mark(t.kindText, q) + '</span></span>'
      : t.by === 'typed' ? '<span class="how">typed in the terminal</span>' : '<span class="how">how it started is not known</span>';
    var cnt = '<span class="ac-counts">' +
      (part ? '<span class="c" title="This CLI reports no tool calls">⚙ <b>n/a</b></span>'
        : '<span class="c' + (c.tools ? '' : ' zero') + '">⚙ <b>' + c.tools + '</b> ' + (c.tools === 1 ? 'tool' : 'tools') + '</span><span class="c' + (c.failed ? ' bad' : ' zero') + '">✕ <b>' + c.failed + '</b> failed</span><span class="c' + (c.nfiles ? '' : ' zero') + '">✎ <b>' + c.nfiles + '</b> ' + (c.nfiles === 1 ? 'file' : 'files') + '</span>') +
      '<span class="c">' + (t.tokens ? '<b>' + t.tokens + '</b> tokens' : '<b>n/a</b> tokens') + '</span>' +
      (t.end === 'interrupted' ? '<span class="ac-res int">⏹ interrupted</span>' : t.end === 'unknown' ? '<span class="ac-res unk" title="Left open when the app closed">? end not known</span>' : '') +
      '</span>';
    var d = t.running ? 'running ' + (o.turnFor || '3 m 12 s') : dur(t.ms);
    var cls = 'ac-row ac-turn' + (t.running ? ' running' : '') + (t.end === 'interrupted' ? ' ended-int' : '') + (t.end === 'unknown' ? ' ended-unk' : '') + (asHeading ? ' heading' : '');
    var h = '<div class="' + cls + '" data-turn="' + t.n + '" tabindex="0" title="' + (f ? 'Heading of the matching entries' : expanded ? 'Collapse' : 'Expand') + '">' +
      '<span class="t">' + t.t + '</span><span class="g">' + (expanded ? '▾' : '▸') + '</span>' +
      '<span class="m"><span class="no">Turn ' + t.n + '</span>' + how + (part ? '<span class="ac-scr" title="Start and end seen on the screen; up to 1 second late">from the screen</span>' : '') +
      (t.prompt ? '<span class="x pr">“' + mark(short(t.prompt), q) + '”</span>' : '<span class="x"></span>') + '</span>' + cnt + '<span class="d">' + d + '</span></div>';
    if (expanded && (kids.length || part)) {
      h += '<div class="ac-kids' + (part ? ' screen' : '') + '">' + kids.map(function (e) { return rowHtml(e, st, o); }).join('');
      if (f && kids.length < t.kids.length) h += '<div class="ac-hidden">' + (t.kids.length - kids.length) + ' more in this turn, hidden by the filter</div>';
      if (part && !t.kids.length) h += '<div class="ac-hidden">No tool calls: this CLI does not report them.</div>';
      h += '</div>';
    }
    return h;
  }

  function timelineHtml(items, st, o) {
    var f = filtering(st), h = '';
    items.forEach(function (e) {
      if (e.k === 'turn') h += turnHtml(e, st, o);
      else if (e.k === 'gap') { if (!f || visible(e, st)) h += gapHtml(e, st.q); }
      else if (!f || visible(e, st)) h += rowHtml(e, st, { top: true, runFor: o.runFor });
    });
    return h;
  }

  // ---------- the head ----------
  function headHtml(items, st, o) {
    var c = chipCounts(items), dis = st.off || st.empty || st.error;
    var chips = KINDS.map(function (k) {
      var off = st.partial && (k[0] === 'tool' || k[0] === 'files');
      var title = off ? ' title="This CLI reports no tool calls, so there are no ' + k[2].toLowerCase() + ' to show."' : '';
      return '<button class="ac-chip' + (st.kinds[k[0]] && !off ? ' on' : '') + '" data-kind="' + k[0] + '"' + (off || dis ? ' disabled' : '') + title + '><span class="g">' + k[1] + '</span>' + k[2] +
        (dis ? '' : '<span class="n">' + (off ? 'n/a' : c[k[0]]) + '</span>') + '</button>';
    }).join('');
    var nf = fileList(items).length;
    return '<div class="ac-head"><div class="ac-line">' + chips + '<span class="grow"></span>' +
      '<label class="ac-switch" data-failed><span class="switch' + (st.failedOnly ? ' on' : '') + '"></span>Failed only</label></div>' +
      '<div class="ac-line"><span class="ac-search"><span class="mag">⌕</span><input class="input" data-q placeholder="Search tool, input, path, subject, agent, error" value="' + esc(st.q) + '"' + (dis ? ' disabled' : '') + '><span class="key">/</span></span>' +
      '<button class="btn sm" data-all' + (dis || !st.q ? ' disabled title="Type a search first"' : ' title="Search every activity file of this agent, rotated ones included"') + '>Search all history</button>' +
      (filtering(st) ? '<button class="btn sm ghost" data-clear>Clear filters</button>' : '') +
      '<span class="grow"></span><span class="ac-sum">' + (o.sum || '') + '</span>' +
      '<button class="btn sm ac-btn-files' + (st.filesOpen ? ' primary' : '') + '" data-files' + (dis || st.partial ? ' disabled' : '') + (st.partial ? ' title="This CLI reports no file changes"' : '') + '>✎ Files changed <span class="n">' + (st.partial ? 'n/a' : nf) + '</span></button>' +
      '<button class="btn sm" data-export' + (dis ? ' disabled' : '') + ' title="Save the entries shown (filter applied) as JSON lines">⤓ Export</button></div></div>';
  }

  function filesHtml(items, st) {
    var L = fileList(items);
    return '<aside class="ac-files"' + (st.filesOpen ? '' : ' hidden') + '><div class="fh"><h3 class="grow">Files changed <span class="faint small" style="font-weight:400">' + L.length + ' · loaded range</span></h3><button class="btn ghost sm" data-files title="Close">✕</button></div>' +
      '<div class="fl">' + L.map(function (r) {
        return '<div class="ac-frow" data-path="' + esc(r.path) + '" title="Show the calls that changed this file"><span class="p">' + esc(r.path) + '</span><span class="n">' + r.n + '× · ' + Object.keys(r.ops).join(', ') + '</span>' +
          '<span class="s">last in turn ' + r.turn + ' at ' + r.t + '</span></div>';
      }).join('') + '</div>' +
      '<div class="ff"><span>Newest first. A file counts when its Write or Edit call ended ok.</span><span><b>Not counted:</b> files changed by shell commands (Bash, PowerShell).</span></div></aside>';
  }

  function stateBody(st, agent) {
    if (st.off) return '<div class="h9-empty"><span class="gl">⏻</span><span class="tt">Activity log is off</span><span class="tx">Nothing is recorded for any agent on this floor while it is off. Turning it on adds a gap mark for the time it was off.</span><label class="ac-switch" data-on style="margin-top:4px"><span class="switch"></span>Record activity on this floor</label></div>';
    if (st.empty) return '<div class="h9-empty"><span class="gl">◆</span><span class="tt">Nothing yet: ' + esc(agent) + ' has not run a turn</span><span class="tx">Turns, tool calls, messages and queue deliveries show here as they happen, newest at the bottom.</span></div>';
    if (st.error) return '<div class="h9-err"><span class="gl">!</span><span class="tt">Could not read the activity log</span><span class="tx">The tab shows nothing rather than a part. The agent keeps working and new entries are still written.</span><span class="why">' + esc(st.error) + '</span><span class="acts"><button class="btn primary">Retry</button><button class="btn">Open the folder</button></span></div>';
    return '';
  }

  function olderBar(st, items) {
    var turns = items.filter(function (e) { return e.k === 'turn'; }).map(function (e) { return e.n; });
    var rng = turns.length ? 'turns ' + Math.min.apply(null, turns) + '–' + Math.max.apply(null, turns) : '';
    if (st.older >= 2) return '<div class="ac-older end">Start of history · oldest file <span class="mono">activity.3.jsonl</span> reached · ' + rng + '</div>';
    return '<div class="ac-older"><span>Showing ' + rng + ' · newest ' + (st.older ? '1,000' : '500') + ' entries</span><button class="btn sm" data-older>↑ Load older (500)</button></div>';
  }

  function foundHtml(items, st) {
    var q = st.found, hits = [];
    items.forEach(function (e) {
      if (e.k === 'turn') { e.kids.forEach(function (k) { if (textOf(k).toLowerCase().indexOf(q.toLowerCase()) >= 0) hits.push([e.n, k]); }); }
      else if (textOf(e).toLowerCase().indexOf(q.toLowerCase()) >= 0) hits.push([null, e]);
    });
    hits.reverse();
    var oldHits = [[3, tool('07:31:02', 'Grep', '"' + q + '" in src', { ms: 140 })], [2, tool('07:13:40', 'Read', 'docs\\' + q + '.md', { ok: false, ms: 30, error: 'File does not exist.' })]];
    var row = function (h) {
      return rowHtml(h[1], { q: q, open: {}, kinds: {} }, { top: true }).replace('<span class="t">', '<span class="t" title="turn ' + (h[0] || '–') + '">');
    };
    return '<div class="ac-found-file">activity.jsonl · current · ' + hits.length + '</div>' + hits.map(function (h) {
      return row(h).replace('<span class="d">', '<span class="d"><span class="tn">' + (h[0] ? 'turn ' + h[0] : '') + '</span> ');
    }).join('') +
      '<div class="ac-found-file">activity.1.jsonl · 0</div><div class="ac-found-file">activity.2.jsonl · 0</div>' +
      '<div class="ac-found-file">activity.3.jsonl · oldest · ' + oldHits.length + '</div>' + oldHits.map(function (h) {
        return row(h).replace('<span class="d">', '<span class="d"><span class="tn">turn ' + h[0] + '</span> ');
      }).join('');
  }

  // ---------- the whole panel ----------
  function panelHtml(items, st, o) {
    o = o || {};
    var notes = '';
    if (st.partial) notes += '<div class="ac-note partial"><span class="ico">◐</span><span><b>Partial:</b> this CLI reports no tool calls. Turns, messages, deliveries and guardrail events are shown. Turn times come from the screen (up to 1 second late).</span></div>';
    if (st.found) notes += '<div class="ac-note found"><span class="ico">⌕</span><span class="grow">Search all history: matches for <b>“' + esc(st.found) + '”</b> in 4 files, newest first, at most 500.</span><button class="btn sm" data-back>← Back to timeline</button></div>';
    if (st.notice) notes += '<div class="ac-note"><span class="ico">ⓘ</span><span class="grow">' + st.notice + '</span></div>';
    var body = stateBody(st, o.agent || 'api-dev');
    var scroll;
    if (body) scroll = body;
    else if (st.found) scroll = foundHtml(items, st);
    else {
      var tl = timelineHtml(items, st, o);
      scroll = (o.noOlder ? '' : olderBar(st, items)) + (tl || '<div class="h9-empty small"><span class="gl">⌕</span><span class="tt">No entries match</span><span class="tx">' + (st.q ? 'Nothing loaded matches “' + esc(st.q) + '”. Try Search all history.' : 'No entry of the kinds switched on.') + '</span><button class="btn" data-clear>Clear filters</button></div>');
    }
    return '<div class="ac-wrap">' + headHtml(items, st, o) + notes + '<div class="ac-body"><div class="ac-main"><div class="ac-scroll" data-scroll>' + scroll + '</div>' +
      '<button class="ac-pill' + (o.stillPill ? ' still' : '') + '" data-pill' + (st.pill ? '' : ' hidden') + '>↓ ' + st.pill + ' new</button></div>' + filesHtml(items, st) + '</div></div>';
  }

  window.amActivity = {
    esc: esc, dur: dur, secs: secs, hms: hms,
    full: fullItems, older: olderPage, partial: partialItems, fallback: fallbackItems, orch: orchItems, unknown: unknownItem,
    tool: tool, msgIn: msgIn, msgOut: msgOut, delivery: delivery, guard: guard, session: session, gap: gap, turn: turn,
    state: newState, panel: panelHtml, timeline: timelineHtml, row: rowHtml, turnRow: turnHtml, gapRow: gapHtml, head: headHtml, files: fileList, KINDS: KINDS
  };
})();
