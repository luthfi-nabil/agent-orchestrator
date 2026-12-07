// M4 mockup-only: Memory tab, Skills tab, Clear flow on agent-detail.html.
// Sample data for agent api-dev. Sizes are invented. Nothing here is a spec for Iced code,
// it only lets reviewers click through the states.
(function () {
  function $(id) { return document.getElementById(id); }
  function esc(s) { return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;'); }
  var md = window.amMarkdown || function (s) { return '<pre>' + esc(s) + '</pre>'; };
  var CAP = 32;

  /* ------------------------------------------------------------ data */
  var RULES = { head: '📏 Rules (never moved)', kb: 0.6, body:
    '- Write only inside `D:\\Projects\\invoice-service` and my own agent folder.\n' +
    '- Money is `Decimal`, never `f64`. Round half-even, two places, per line.\n' +
    '- Run `cargo test -p invoice-api` before sending done.\n' +
    '- Migrations are append-only; never edit a merged one.' };
  var NOTES_ALL = [
    { head: '2026-11-08 | Project layout', kb: 3.1, body: 'Workspace has `invoice-api` (axum) and `invoice-core`. Routes live in `src/routes/`, one file per resource. Config comes from `APP_*` variables.' },
    { head: '2026-11-09 | Database access', kb: 4.4, body: 'sqlx with compile-time checked queries. `DATABASE_URL` points at the local Postgres 16 in docker compose. Run `sqlx prepare` before committing.' },
    { head: '2026-11-10 | INV-9 customer search', kb: 5.2, body: 'Search uses `pg_trgm` on name and email. Limit 20. ui-dev wants the match highlighted, so the API returns match offsets.' },
    { head: '2026-11-11 | Error format', kb: 3.8, body: 'All errors are `{ "error": { "code", "message" } }`. 404 for missing invoice, 422 for validation. lead confirmed on INV-11.' },
    { head: '2026-11-12 | INV-14 totals', kb: 6.0, body: 'Totals are net, vat, gross as strings ("12.35"). Half-even per line, then summed. 42 tests. ui-dev was told the rounding rule.' },
    { head: '2026-11-12 | INV-15 vat_rate', kb: 4.8, body: 'Migration 0008 adds `invoices.vat_rate NUMERIC(5,4)`. Backfill from the customer country table (temp-7f3a, branch temp/7f3a).' }
  ];
  var HANDOFF = [
    ['INV-16', 'Pagination on /invoices', '2026-11-12T10:58', 'Not started; waits for INV-14 review.', 'Cursor = base64(id). Limit default 50, max 200.', 'src/routes/invoices.rs', 'Is next_cursor null or absent on the last page?'],
    ['INV-15', 'vat_rate column', '2026-11-12T10:50', 'Merged from temp/7f3a.', 'Use vat_rate in totals.', 'migrations/0008_vat_rate.sql', '—'],
    ['INV-14', 'Invoice totals endpoint', '2026-11-12T10:38', 'Done. 42/42 tests pass. done sent to lead.', 'None.', 'src/routes/totals.rs, src/totals.rs', '—'],
    ['INV-13', 'Credit notes draft', '2026-11-11T16:20', 'Schema drafted, no routes.', 'Wait for the plan board decision.', 'docs/credit-notes.md', 'Negative totals or a separate type?'],
    ['INV-12', 'Currency field', '2026-11-11T14:02', 'Done.', 'None.', 'src/model.rs', '—'],
    ['INV-11', 'Error envelope', '2026-11-11T10:15', 'Done.', 'None.', 'src/error.rs', '—'],
    ['INV-10', 'Customer search index', '2026-11-10T17:40', 'Done.', 'None.', 'migrations/0006_trgm.sql', '—'],
    ['INV-9', 'Customer search', '2026-11-10T15:05', 'Done.', 'None.', 'src/routes/customers.rs', '—'],
    ['INV-8', 'Health check route', '2026-11-10T09:30', 'Done.', 'None.', 'src/routes/health.rs', '—'],
    ['INV-7', 'Logging setup', '2026-11-09T16:45', 'Done.', 'None.', 'src/main.rs', '—'],
    ['INV-5', 'Auth middleware', '2026-11-09T11:20', 'Done; token check only.', 'Roles come later.', 'src/auth.rs', '—'],
    ['INV-4', 'Project skeleton', '2026-11-08T15:00', 'Done.', 'None.', 'Cargo.toml', '—']
  ];
  var INDEX_BASE = [
    ['2026-11-06 09:12', 'memory', '2026-11-01 | Toolchain notes', 1, 6.2],
    ['2026-11-06 09:12', 'memory', '2026-11-02 | First look at the repo', 1, 5.0],
    ['2026-11-08 18:30', 'handoff', 'INV-1 | Repo setup', 1, 1.4],
    ['2026-11-09 10:05', 'memory', '2026-11-03 | Docker compose', 1, 7.7],
    ['2026-11-09 17:41', 'handoff', 'INV-2 | CI pipeline', 2, 1.6],
    ['2026-11-11 08:58', 'handoff', 'INV-3 | Config loading', 2, 1.2]
  ];
  var RAW = {
    1: { kb: 21.3, text: '## 2026-11-01 | Toolchain notes\nRust 1.86, cargo nextest is not installed; use cargo test.\nclippy runs with -D warnings in CI.\n\n## 2026-11-02 | First look at the repo\nThe repo had a Node prototype in /legacy. lead said to ignore it.\n\n## INV-1 | Repo setup\n_touched: 2026-11-01T09:10:00Z_\nState: done.\nNext: none.\nFiles: Cargo.toml, .gitignore\nOpen: —\n\n## 2026-11-03 | Docker compose\nPostgres 16 on port 5433 to avoid a clash with the host install.\nVolume pgdata is kept between runs.' },
    2: { kb: 2.8, text: '## INV-2 | CI pipeline\n_touched: 2026-11-02T15:30:00Z_\nState: done.\nNext: none.\nFiles: .github/workflows/ci.yml\nOpen: —\n\n## INV-3 | Config loading\n_touched: 2026-11-03T11:02:00Z_\nState: done.\nNext: none.\nFiles: src/config.rs\nOpen: —' }
  };

  var scn = 'normal';      // normal | moved | empty
  var view = { file: 'memory', raw: 1, selIdx: -1, mode: 'rendered' };
  var openSec = {};         // which sections are expanded

  function notes() { return scn === 'moved' ? NOTES_ALL.slice(2) : scn === 'empty' ? [] : NOTES_ALL; }
  function memKb() {
    if (scn === 'empty') return 0.6;
    return Math.round((RULES.kb + notes().reduce(function (a, n) { return a + n.kb; }, 0) + (scn === 'moved' ? 1.2 : 0)) * 10) / 10;
  }
  function index() {
    if (scn === 'empty') return [];
    var ix = INDEX_BASE.slice();
    if (scn === 'moved') { ix.push(['2026-11-12 10:52', 'memory', NOTES_ALL[0].head, 2, NOTES_ALL[0].kb, true]); ix.push(['2026-11-12 10:52', 'memory', NOTES_ALL[1].head, 2, NOTES_ALL[1].kb, true]); }
    return ix;
  }
  function rawText(n) {
    var t = RAW[n].text;
    if (n === 2 && scn === 'moved') t += '\n\n## ' + NOTES_ALL[0].head + '\n' + NOTES_ALL[0].body + '\n\n## ' + NOTES_ALL[1].head + '\n' + NOTES_ALL[1].body;
    return t;
  }
  function rawKb(n) { return n === 2 && scn === 'moved' ? 10.3 : RAW[n].kb; }
  function handoff() { return scn === 'empty' ? [] : HANDOFF; }
  function fillCls(p) { return p >= 80 ? 'danger' : p >= 60 ? 'warn' : ''; }
  function tFmt(iso) { var d = iso.slice(8, 10), m = { '11': 'Nov' }[iso.slice(5, 7)]; return (+d) + ' ' + m + ' ' + iso.slice(11, 16); }

  /* ------------------------------------------------------------ memory: left list */
  function renderFiles() {
    var kb = memKb(), pct = Math.round(kb / CAP * 100), ho = handoff(), ix = index();
    $('mem-tabsize').textContent = pct + '%';
    var h = '<div class="mem-group section-label">Live</div>' +
      fileItem('memory', 'memory.md', '<div class="meter"><div class="track"><div class="fill ' + fillCls(pct) + '" style="width:' + pct + '%"></div></div><span class="xs">' + kb + ' / ' + CAP + ' KB</span></div>') +
      fileItem('handoff', 'handoff.md', '<span class="faint xs">' + ho.length + ' of 12 sections · ' + (ho.length ? '9.4' : '0.1') + ' KB</span>') +
      '<div class="mem-group section-label">Archive · read only</div>' +
      fileItem('index', 'memory-archive.md', '<span class="faint xs">index · ' + ix.length + ' entries</span>');
    if (scn !== 'empty') {
      h += fileItem('raw1', 'memory-archive-raw-1.md', '<span class="faint xs">' + rawKb(1) + ' KB · word for word</span>');
      h += fileItem('raw2', 'memory-archive-raw-2.md', '<span class="faint xs">' + rawKb(2) + ' KB · current' + (scn === 'moved' ? ' · <span style="color:var(--ok)">+2 at 10:52</span>' : '') + '</span>');
    }
    $('mem-files').innerHTML = h;
    $('mem-foot').innerHTML = '<span>Cap <b>' + CAP + ' KB</b> per agent · <a href="#" id="cap-edit">Change…</a></span>' +
      '<span>' + (scn === 'moved' ? 'Last move: today 10:52, 2 sections from memory.md' : scn === 'empty' ? 'Nothing archived yet' : 'Last move: 11 Nov 08:58, 1 section from handoff.md') + '</span>' +
      '<span class="faint">Folder: <span class="mono">.agentmonitor\\agents\\api-dev\\</span></span>';
  }
  function fileItem(key, name, sub) {
    return '<div class="mem-file' + (view.file === key ? ' selected' : '') + '" data-file="' + key + '"><span class="fn">' + name + '</span>' + sub + '</div>';
  }

  /* ------------------------------------------------------------ memory: right view */
  function head(path, extra, modes) {
    return '<div class="col grow" style="gap:2px;min-width:0"><span class="mono small ellipsis">' + path + '</span><span class="faint xs">' + extra + '</span></div>' +
      (modes ? '<div class="seg" id="mem-mode"><button data-m="rendered" class="' + (view.mode === 'rendered' ? 'on' : '') + '">Sections</button><button data-m="source" class="' + (view.mode === 'source' ? 'on' : '') + '">Source</button></div>' : '') +
      '<button class="btn sm" title="Opens the file in the system editor">Open in editor</button>';
  }
  function sec(key, title, kb, tags, body, cls) {
    var open = openSec[key] !== undefined ? openSec[key] : false;
    return '<div class="msec ' + (cls || '') + (open || cls === 'rules' ? ' open' : '') + '" data-sec="' + key + '">' +
      '<div class="msec-head">' + (cls === 'rules' ? '<span class="chev">🔒</span>' : '<span class="chev">' + (open ? '▾' : '▸') + '</span>') +
      '<b class="grow ellipsis">' + esc(title) + '</b>' + tags + '<span class="faint xs">' + kb + '</span></div>' +
      '<div class="msec-body">' + body + '</div></div>';
  }
  function renderMemory() {
    var kb = memKb(), pct = Math.round(kb / CAP * 100), n = notes();
    $('mem-head').innerHTML = head('.agentmonitor\\agents\\api-dev\\memory.md', 'Written by api-dev only · the app moves old notes out, never edits them', true) +
      '<div class="capline"><div class="row small"><span class="grow">Size against cap</span><b>' + kb + ' / ' + CAP + ' KB</b></div><div class="track"><div class="fill ' + fillCls(pct) + '" style="width:' + pct + '%"></div></div></div>';
    var c = '';
    if (scn === 'normal') c = '<div class="callout warn"><span>!</span><span><b>87% of the cap.</b> When memory.md passes ' + CAP + ' KB the oldest notes (top, after Rules) move word for word to <span class="mono">memory-archive-raw-2.md</span> and get a line in the index. Next to move: <b>' + esc(n[0].head) + '</b> (' + n[0].kb + ' KB).</span></div>';
    if (scn === 'moved') c = '<div class="callout info"><span>i</span><span><b>Today 10:52 memory.md passed ' + CAP + ' KB.</b> 2 sections moved word for word to <a href="#" data-goto="raw2">memory-archive-raw-2.md</a> (' + esc(NOTES_ALL[0].head) + ', ' + esc(NOTES_ALL[1].head) + '). <a href="#" data-goto="index">Index</a> updated. Rules untouched.</span></div>';
    if (scn === 'empty') c = '<div class="callout"><span>i</span><span>New agent: memory.md holds only the Rules heading the app wrote. api-dev adds notes as it works.</span></div>';
    $('mem-callout').innerHTML = c;
    if (view.mode === 'source') {
      var s = '# Memory — api-dev\n\n## ' + RULES.head + '\n' + (scn === 'empty' ? '' : RULES.body + '\n');
      n.forEach(function (x) { s += '\n## ' + x.head + '\n' + x.body + '\n'; });
      $('mem-body').innerHTML = '<div class="src-text">' + esc(s) + '</div>';
      return;
    }
    var h = sec('rules', RULES.head, (scn === 'empty' ? '0.1' : RULES.kb) + ' KB', '<span class="mtag lock">never moved</span>',
      scn === 'empty' ? '<span class="faint small">No rules yet.</span>' : '<div class="md">' + md(RULES.body) + '</div>', 'rules');
    if (n.length) h += '<div class="row faint xs" style="padding:4px 2px 0"><span class="grow">Notes, oldest first · the top one moves out first</span><a href="#" id="mem-expand">Expand all</a></div>';
    n.forEach(function (x, i) {
      var tags = i === 0 && scn === 'normal' ? '<span class="mtag out">moves next</span>' : '';
      if (scn === 'moved' && i === n.length - 1) tags = '';
      h += sec('n' + i, x.head, x.kb + ' KB', tags, '<div class="md">' + md(x.body) + '</div>', i === 0 && scn === 'normal' ? 'next-out' : '');
    });
    $('mem-body').innerHTML = h;
  }
  function renderHandoff() {
    var ho = handoff();
    $('mem-head').innerHTML = head('.agentmonitor\\agents\\api-dev\\handoff.md', 'One section per piece of work · newest 12 kept by _touched_', true) +
      '<div class="capline"><div class="row small"><span class="grow">Sections kept</span><b>' + ho.length + ' / 12</b></div><div class="track"><div class="fill' + (ho.length >= 12 ? ' warn' : '') + '" style="width:' + (ho.length / 12 * 100) + '%"></div></div></div>';
    $('mem-callout').innerHTML = ho.length >= 12
      ? '<div class="callout warn"><span>!</span><span><b>12 of 12.</b> The next new section moves the oldest, <b>' + ho[11][0] + ' | ' + ho[11][1] + '</b>, word for word to <span class="mono">memory-archive-raw-2.md</span>. Last moved: INV-3 on 11 Nov 08:58.</span></div>'
      : '<div class="callout"><span>i</span><span>No handoff sections yet. api-dev writes one per piece of work before it stops and when the app asks it to hand off (for example in step 1 of Clear).</span></div>';
    if (view.mode === 'source') {
      var s = '# Handoff: api-dev\n';
      ho.forEach(function (x) { s += '\n## ' + x[0] + ' | ' + x[1] + '\n_touched: ' + x[2] + ':00Z_\nState: ' + x[3] + '\nNext: ' + x[4] + '\nFiles: ' + x[5] + '\nOpen: ' + x[6] + '\n'; });
      $('mem-body').innerHTML = '<div class="src-text">' + esc(s) + '</div>';
      return;
    }
    var h = '';
    ho.forEach(function (x, i) {
      var key = 'h' + i; if (openSec[key] === undefined && i === 0) openSec[key] = true;
      var tags = (i === 0 ? '<span class="mtag new">newest</span>' : '') + (i === 11 ? '<span class="mtag out">moves out at #13</span>' : '');
      var body = '<dl class="hf"><dt>State</dt><dd>' + esc(x[3]) + '</dd><dt>Next</dt><dd>' + esc(x[4]) + '</dd><dt>Files</dt><dd class="mono">' + esc(x[5]) + '</dd><dt>Open</dt><dd>' + esc(x[6]) + '</dd></dl>';
      h += sec(key, x[0] + ' | ' + x[1], 'touched ' + tFmt(x[2]), tags, body, i === 11 ? 'next-out' : '');
    });
    $('mem-body').innerHTML = h;
  }
  function renderIndex() {
    var ix = index();
    $('mem-head').innerHTML = head('.agentmonitor\\agents\\api-dev\\memory-archive.md', 'Index of what moved out: when, heading, from, where. No summaries.', false);
    $('mem-callout').innerHTML = '';
    if (!ix.length) { $('mem-body').innerHTML = '<div class="empty"><span class="big">∅</span>Nothing has moved out yet.<span class="xs">Notes move here when memory.md passes ' + CAP + ' KB or handoff.md gets a 13th section.</span></div>'; return; }
    var h = '<table class="table"><thead><tr><th style="width:130px">Moved</th><th style="width:80px">From</th><th>Heading</th><th style="width:110px">File</th><th style="width:70px" class="th-num">Size</th></tr></thead><tbody>';
    ix.slice().reverse().forEach(function (r, i) {
      h += '<tr class="sel-row" data-raw="' + r[3] + '" data-head="' + esc(r[2]) + '" style="cursor:pointer"><td class="small">' + r[0] + '</td><td><span class="mtag ' + (r[1] === 'memory' ? 'lock' : 'folder') + '">' + r[1] + '</span></td>' +
        '<td class="small">' + esc(r[2]) + (r[5] ? ' <span class="mtag new">new</span>' : '') + '</td><td class="mono xs"><a href="#">raw-' + r[3] + '.md</a></td><td class="num small">' + r[4] + ' KB</td></tr>';
    });
    $('mem-body').innerHTML = h + '</tbody></table><span class="faint xs">Click a row to open the raw file at that section.</span>';
  }
  function renderRaw(n, headTxt) {
    $('mem-head').innerHTML = head('.agentmonitor\\agents\\api-dev\\memory-archive-raw-' + n + '.md', 'Moved text, word for word · read only · ' + rawKb(n) + ' KB' + (n === 2 ? ' · current file' : ' · full'), false);
    $('mem-callout').innerHTML = '';
    var t = esc(rawText(n));
    if (headTxt) {
      var hh = '## ' + esc(headTxt), at = t.indexOf(hh);
      if (at >= 0) { var end = t.indexOf('\n\n## ', at + 3); if (end < 0) end = t.length; t = t.slice(0, at) + '<span class="sel" id="raw-sel">' + t.slice(at, end) + '</span>' + t.slice(end); }
    }
    $('mem-body').innerHTML = '<div class="src-text">' + t + '</div>';
    var s = $('raw-sel'); if (s) s.scrollIntoView({ block: 'center' });
  }
  function renderSearch(q) {
    var hits = [], ql = q.toLowerCase();
    function look(where, key, title, text) {
      var i = text.toLowerCase().indexOf(ql); if (i < 0) return;
      var a = Math.max(0, i - 40), b = Math.min(text.length, i + q.length + 60);
      hits.push({ where: where, key: key, title: title, snip: (a ? '…' : '') + esc(text.slice(a, i)) + '<mark>' + esc(text.slice(i, i + q.length)) + '</mark>' + esc(text.slice(i + q.length, b)) + (b < text.length ? '…' : '') });
    }
    if (scn !== 'empty') look('memory.md', 'memory', 'Rules', RULES.body);
    notes().forEach(function (x) { look('memory.md', 'memory', x.head, x.body); });
    handoff().forEach(function (x) { look('handoff.md', 'handoff', x[0] + ' | ' + x[1], x.slice(3).join(' · ')); });
    if (scn !== 'empty') [1, 2].forEach(function (n) {
      rawText(n).split('\n\n## ').forEach(function (part) { var t = part.replace(/^## /, ''); look('memory-archive-raw-' + n + '.md', 'raw' + n, t.split('\n')[0], t); });
    });
    $('mem-head').innerHTML = '<div class="col grow" style="gap:2px"><b>Search “' + esc(q) + '”</b><span class="faint xs">' + hits.length + ' matches in memory.md, handoff.md and the archive · plain text, case-insensitive</span></div>';
    $('mem-callout').innerHTML = '';
    $('mem-body').innerHTML = hits.length ? hits.map(function (h) {
      return '<div class="hit" data-goto="' + h.key + '" data-head="' + esc(h.title) + '"><div class="row xs"><span class="mono">' + h.where + '</span><span class="faint">›</span><b>' + esc(h.title) + '</b></div><div class="muted" style="margin-top:4px">' + h.snip + '</div></div>';
    }).join('') : '<div class="empty">No matches.</div>';
  }
  function renderMem() {
    renderFiles();
    var q = $('mem-q').value.trim();
    if (q) return renderSearch(q);
    if (view.file === 'memory') renderMemory();
    else if (view.file === 'handoff') renderHandoff();
    else if (view.file === 'index') renderIndex();
    else renderRaw(view.file === 'raw1' ? 1 : 2, view.rawHead);
  }
  function go(file, headTxt) { view.file = file; view.rawHead = headTxt || null; $('mem-q').value = ''; renderMem(); }

  $('mem-files').addEventListener('click', function (e) { var f = e.target.closest('[data-file]'); if (f) go(f.dataset.file); });
  $('mem-q').addEventListener('input', renderMem);
  $('mem-q-x').onclick = function () { $('mem-q').value = ''; renderMem(); };
  document.querySelector('[data-panel="memory"]').addEventListener('click', function (e) {
    var m = e.target.closest('#mem-mode button'); if (m) { view.mode = m.dataset.m; renderMem(); return; }
    if (e.target.closest('#cap-edit')) { e.preventDefault(); $('cap-modal').hidden = false; return; }
    if (e.target.closest('#mem-expand')) { e.preventDefault(); notes().forEach(function (_, i) { openSec['n' + i] = true; }); renderMem(); return; }
    var g = e.target.closest('[data-goto]'); if (g) { e.preventDefault(); go(g.dataset.goto, g.dataset.head && /^raw/.test(g.dataset.goto) ? g.dataset.head : null); return; }
    var r = e.target.closest('tr[data-raw]'); if (r) { e.preventDefault(); go('raw' + r.dataset.raw, r.dataset.head); return; }
    var sh = e.target.closest('.msec-head'); if (sh) { var s = sh.parentElement; if (s.classList.contains('rules')) return; var k = s.dataset.sec; openSec[k] = !s.classList.contains('open'); renderMem(); }
  });

  /* ------------------------------------------------------------ skills */
  var SK = [
    { name: 'floor-basics', src: 'app', desc: 'How this floor works: outbox messages, handoff, memory Rules, the board and Ask me.', at: '8 Nov 15:00', kb: 4.1,
      files: ['SKILL.md'], from: 'Built into Agent Monitor', locked: true,
      md: '---\nname: floor-basics\ndescription: How this floor works: outbox messages, handoff, memory Rules, the board and Ask me.\n---\n\n# Floor basics\n\n- Send a message by writing **one** JSON file to your `outbox\\`.\n- Update your `handoff.md` section before you stop.\n- Durable rules go under `## 📏 Rules (never moved)`.' },
    { name: 'rust-testing', src: 'folder', desc: 'Table-driven tests, property tests with proptest, and how to name test cases.', at: '10 Nov 11:42', kb: 9.8,
      files: ['SKILL.md', 'checklist.md', 'examples\\', '  table_test.rs', '  proptest_money.rs'], from: 'D:\\Skills\\rust-testing', changed: '12 Nov 09:15',
      md: '---\nname: rust-testing\ndescription: Table-driven tests, property tests with proptest, and how to name test cases.\n---\n\n# Rust testing\n\n1. One table per behaviour, one row per case.\n2. Money: use `proptest` to check rounding never drifts.\n3. Name tests `does_x_when_y`.\n\nSee `checklist.md` before sending done.' },
    { name: 'sql-migrations', src: 'cat', desc: 'Writing safe, append-only Postgres migrations with sqlx.', at: '10 Nov 11:43', kb: 6.0,
      files: ['SKILL.md', 'template.sql'], from: 'Catalogue · library',
      md: '---\nname: sql-migrations\ndescription: Writing safe, append-only Postgres migrations with sqlx.\n---\n\n# SQL migrations\n\n- Never edit a merged migration.\n- Add columns as nullable or with a default, backfill, then tighten.\n- Run `sqlx migrate run` and `sqlx prepare`.' },
    { name: 'money-math', src: 'cat', desc: 'Decimal rounding rules for invoices: half-even, per line, two places.', at: '11 Nov 14:10', kb: 3.2,
      files: ['SKILL.md'], from: 'Catalogue · from ui-dev on this floor',
      md: '---\nname: money-math\ndescription: Decimal rounding rules for invoices: half-even, per line, two places.\n---\n\n# Money math\n\nRound **half-even** to two places on each line, then sum. Return strings, e.g. `"12.35"`.' },
    { name: 'api-style-guide', src: 'folder', desc: 'REST naming, error envelope and pagination rules for invoice-service.', at: 'today 10:20', kb: 5.5, pending: true,
      files: ['SKILL.md', 'errors.md', 'pagination.md'], from: 'D:\\Projects\\invoice-service\\docs\\skills\\api-style-guide',
      md: '---\nname: api-style-guide\ndescription: REST naming, error envelope and pagination rules for invoice-service.\n---\n\n# API style guide\n\n- Plural nouns: `/invoices`, `/customers`.\n- Errors: `{ "error": { "code", "message" } }`.\n- Pagination: cursor, `limit` default 50, max 200.' }
  ];
  var CAT = [
    ['library', 'sql-migrations', 'Writing safe, append-only Postgres migrations with sqlx.'],
    ['library', 'changelog-writer', 'Keeps CHANGELOG.md in the Keep a Changelog format.'],
    ['library', 'openapi-check', 'Checks routes against openapi.yaml and lists drift.'],
    ['library', 'dep-audit', 'Runs cargo audit / npm audit and reports by severity.'],
    ['ui-dev', 'money-math', 'Decimal rounding rules for invoices: half-even, per line, two places.'],
    ['ui-dev', 'a11y-check', 'Keyboard and contrast checks for the web UI.'],
    ['qa', 'e2e-playwright', 'Writes and runs end-to-end tests with Playwright.']
  ];
  var skSel = 1, skFrom = 'folder', folderState = 'ok';
  var SRC_TAG = { app: '<span class="mtag app">app</span>', folder: '<span class="mtag folder">folder</span>', cat: '<span class="mtag cat">catalogue</span>' };

  function renderSkills() {
    var q = $('sk-q').value.trim().toLowerCase();
    $('sk-tabcount').textContent = SK.length;
    if (skSel >= SK.length) skSel = SK.length - 1;
    $('sk-list').innerHTML = SK.map(function (s, i) {
      if (q && (s.name + ' ' + s.desc).toLowerCase().indexOf(q) < 0) return '';
      return '<div class="sk-item' + (i === skSel ? ' selected' : '') + '" data-i="' + i + '"><div class="row"><span class="nm grow">' + s.name + '</span>' + SRC_TAG[s.src] +
        (s.pending ? '<span class="mtag load" title="Installed after the session started">next start</span>' : '') + (s.changed ? '<span class="mtag out" title="The source folder changed after install">update</span>' : '') + '</div>' +
        '<span class="muted small ellipsis">' + esc(s.desc) + '</span></div>';
    }).join('') || '<div class="empty">No skills match.</div>';
    var s = SK[skSel]; if (!s) { $('sk-head').innerHTML = ''; $('sk-body').innerHTML = '<div class="empty">No skills installed.<button class="btn primary" onclick="document.getElementById(\'sk-install\').click()">＋ Install…</button></div>'; return; }
    $('sk-head').innerHTML = '<div class="col grow" style="gap:2px;min-width:0"><div class="row"><h2 class="mono">' + s.name + '</h2>' + SRC_TAG[s.src] + '</div><span class="faint xs ellipsis">' + esc(s.desc) + '</span></div>' +
      (s.changed ? '<button class="btn sm" id="sk-update">Update from source</button>' : '') +
      '<button class="btn sm">Open folder</button>' +
      (s.locked ? '<button class="btn sm" disabled title="Added by Agent Monitor to every agent">Remove</button>' : '<button class="btn sm danger" id="sk-remove">Remove…</button>');
    var c = '';
    if (s.locked) c += '<div class="callout"><span>🔒</span><span>Added by Agent Monitor to every agent so it knows the floor rules. It cannot be removed here and is refreshed when the app updates.</span></div>';
    if (s.pending) c += '<div class="callout warn"><span>!</span><span><b>Installed after this session started.</b> Claude Code loads skills at session start, so api-dev uses it after its next start or clear. <a href="#" id="sk-clearnow">Clear api-dev now…</a></span></div>';
    if (s.changed) c += '<div class="callout info"><span>i</span><span>The source folder changed on ' + s.changed + ' (2 files). The installed copy is from ' + s.at + '. "Update from source" copies it again.</span></div>';
    $('sk-body').innerHTML = c +
      '<div class="grid-2" style="align-items:start">' +
        '<div class="panel"><div class="panel-head"><b>Details</b></div><div class="panel-body"><dl class="kv">' +
          '<dt>Name</dt><dd class="mono">' + s.name + '</dd><dt>Source</dt><dd class="mono small" style="word-break:break-all">' + esc(s.from) + '</dd>' +
          '<dt>Installed</dt><dd>' + s.at + '</dd><dt>Size</dt><dd>' + s.kb + ' KB · ' + s.files.filter(function (f) { return !/\\$/.test(f); }).length + ' files</dd>' +
          '<dt>Path</dt><dd class="mono xs" style="word-break:break-all">.agentmonitor\\agents\\api-dev\\.claude\\skills\\' + s.name + '\\</dd>' +
          '<dt>Loaded by</dt><dd>Claude Code · ' + (s.pending ? '<span style="color:var(--warn)">not yet, next start</span>' : '<span style="color:var(--ok)">loaded in this session</span>') + '</dd></dl></div></div>' +
        '<div class="panel"><div class="panel-head"><b>Files</b></div><div class="panel-body tree">' + s.files.map(function (f) { return '<span class="' + (/\\$/.test(f) ? 'd' : '') + '">' + (/^ /.test(f) ? '&nbsp;&nbsp;└ ' + esc(f.trim()) : esc(f)) + '</span>'; }).join('') + '</div></div>' +
      '</div>' +
      '<div class="panel"><div class="panel-head"><b class="mono">SKILL.md</b><span class="grow"></span><span class="faint xs">front matter: name and description are required</span></div><div class="panel-body"><div class="src-text">' + esc(s.md) + '</div></div></div>';
  }
  $('sk-list').addEventListener('click', function (e) { var it = e.target.closest('.sk-item'); if (it) { skSel = +it.dataset.i; renderSkills(); } });
  $('sk-q').addEventListener('input', renderSkills);
  document.querySelector('[data-panel="skills"]').addEventListener('click', function (e) {
    if (e.target.closest('#sk-remove')) {
      var s = SK[skSel];
      $('skrm-title').textContent = 'Remove ' + s.name + ' from api-dev?';
      $('skrm-body').innerHTML = '<span>Deletes <span class="mono small">.claude\\skills\\' + s.name + '\\</span> (' + s.files.filter(function (f) { return !/\\$/.test(f); }).length + ' files, ' + s.kb + ' KB) from api-dev\'s folder.</span>' +
        '<div class="checks"><span class="ok">✓ The source is not touched: <span class="mono xs">' + esc(s.from) + '</span></span><span class="ok">✓ Other agents keep their own copy</span><span class="warn">! api-dev\'s current session may still remember it until its next start or clear</span></div>';
      $('skrm-modal').hidden = false; return;
    }
    if (e.target.closest('#sk-update')) { delete SK[skSel].changed; SK[skSel].at = 'today 11:05'; renderSkills(); return; }
    if (e.target.closest('#sk-clearnow')) { e.preventDefault(); openClear('confirm'); }
  });
  $('skrm-do').onclick = function () { SK.splice(skSel, 1); skSel = Math.max(0, skSel - 1); $('skrm-modal').hidden = true; renderSkills(); };

  function renderInstall() {
    document.querySelectorAll('#sk-from button').forEach(function (b) { b.classList.toggle('on', b.dataset.f === skFrom); });
    var have = SK.map(function (s) { return s.name; });
    if (skFrom === 'folder') {
      var ok = folderState === 'ok', clash = folderState === 'clash', bad = folderState === 'bad';
      $('sk-from-body').innerHTML =
        '<div class="field"><label>Skill folder</label><div class="row"><input class="input mono grow" value="' + (bad ? 'D:\\Skills\\notes' : clash ? 'D:\\Skills\\rust-testing' : 'D:\\Skills\\openapi-check') + '"><button class="btn">Browse…</button></div>' +
        '<span class="hint">A folder with a SKILL.md at its top. The whole folder is copied; the original stays where it is.</span></div>' +
        '<div class="seg" title="Mockup only: pick a result" id="sk-fs"><button data-s="ok" class="' + (ok ? 'on' : '') + '">Valid</button><button data-s="clash" class="' + (clash ? 'on' : '') + '">Name taken</button><button data-s="bad" class="' + (bad ? 'on' : '') + '">No SKILL.md</button></div>' +
        '<div class="panel"><div class="panel-head"><b>Check</b></div><div class="panel-body checks">' +
          (bad ? '<span class="bad">✕ No SKILL.md in this folder or its top level</span><span class="faint">Pick the folder that holds SKILL.md, not its parent.</span>'
               : '<span class="ok">✓ SKILL.md found</span><span class="ok">✓ name: <span class="mono">' + (clash ? 'rust-testing' : 'openapi-check') + '</span></span><span class="ok">✓ description: ' + (clash ? 'Table-driven tests, property tests…' : 'Checks routes against openapi.yaml and lists drift.') + '</span><span class="ok">✓ ' + (clash ? '5 files · 11.2 KB' : '3 files · 7.4 KB') + ' (limit 5 MB)</span>' +
                 (clash ? '<span class="warn">! api-dev already has <b>rust-testing</b> (installed 10 Nov 11:42)</span><label class="row small" style="margin-left:16px"><span class="check on">✓</span>Replace the installed copy</label>' : '')) +
        '</div></div>' +
        '<label class="row small"><span class="check"></span>Also add it to the catalogue library so other agents can install it</label>';
      $('sk-do').disabled = bad; $('sk-do').textContent = clash ? 'Replace' : 'Install';
    } else {
      $('sk-from-body').innerHTML = '<input class="input" placeholder="Search the catalogue">' +
        '<div class="panel">' + ['library', 'floor'].map(function (g) {
          var rows = CAT.filter(function (c) { return g === 'library' ? c[0] === 'library' : c[0] !== 'library'; });
          return '<div class="panel-head"><span class="section-label">' + (g === 'library' ? 'Library · %APPDATA%\\AgentMonitor\\skills\\' : 'On this floor · other agents\' skills') + '</span></div>' +
            rows.map(function (c) {
              var got = have.indexOf(c[1]) >= 0;
              return '<div class="cat-row' + (got ? ' dim' : '') + '"><span class="check' + (c[1] === 'openapi-check' ? ' on' : '') + '"' + (got ? ' style="visibility:hidden"' : '') + '>' + (c[1] === 'openapi-check' ? '✓' : '') + '</span>' +
                '<div class="col grow" style="gap:0"><span class="mono">' + c[1] + (c[0] !== 'library' ? ' <span class="faint xs">· ' + c[0] + '</span>' : '') + '</span><span class="muted xs">' + esc(c[2]) + '</span></div>' +
                (got ? '<span class="mtag new">installed</span>' : '') + '</div>';
            }).join('');
        }).join('') + '</div>';
      $('sk-do').disabled = false; $('sk-do').textContent = 'Install selected';
    }
    $('sk-from-hint').textContent = 'Loads at api-dev\'s next start or clear.';
  }
  $('sk-install').onclick = function () { folderState = 'ok'; renderInstall(); $('sk-modal').hidden = false; };
  $('sk-from').addEventListener('click', function (e) { var b = e.target.closest('button'); if (b) { skFrom = b.dataset.f; renderInstall(); } });
  $('sk-from-body').addEventListener('click', function (e) { var b = e.target.closest('#sk-fs button'); if (b) { folderState = b.dataset.s; renderInstall(); } });
  $('sk-do').onclick = function () {
    if (skFrom === 'folder' && folderState === 'clash') { SK[1].at = 'today 11:06'; delete SK[1].changed; SK[1].pending = true; skSel = 1; }
    else if (!SK.some(function (s) { return s.name === 'openapi-check'; })) {
      SK.push({ name: 'openapi-check', src: skFrom === 'folder' ? 'folder' : 'cat', desc: 'Checks routes against openapi.yaml and lists drift.', at: 'today 11:06', kb: 7.4, pending: true,
        files: ['SKILL.md', 'rules.md', 'drift.sh'], from: skFrom === 'folder' ? 'D:\\Skills\\openapi-check' : 'Catalogue · library',
        md: '---\nname: openapi-check\ndescription: Checks routes against openapi.yaml and lists drift.\n---\n\n# OpenAPI check\n\nCompare every route in `src/routes/` with `openapi.yaml`. List missing, extra and changed operations.' });
      skSel = SK.length - 1;
    }
    $('sk-modal').hidden = true; renderSkills();
  };

  /* ------------------------------------------------------------ clear flow */
  var clTimer = null, clTimeout = false, onFail = 'keep';
  function stepHtml(n, cls, title, desc, st) {
    return '<div class="step ' + cls + '"><span class="n">' + (cls === 'ok' ? '✓' : cls === 'fail' ? '!' : n) + '</span><div class="col grow" style="gap:2px"><div class="row"><b>' + title + '</b><span class="st">' + st + '</span></div><span class="muted small">' + desc + '</span></div></div>';
  }
  function steps(phase) {
    // phase: confirm | s1 | s2 | s3 | done | timeout
    var order = ['s1', 's2', 's3', 'done'], at = order.indexOf(phase);
    function cls(i) { if (phase === 'confirm') return ''; if (phase === 'timeout') return i === 0 ? 'fail' : 'skip'; return at > i ? 'ok' : at === i ? 'run' : ''; }
    function st(i, run, ok) { var c = cls(i); return c === 'ok' ? ok : c === 'run' ? run : c === 'fail' ? 'no end of turn in 3 min' : c === 'skip' ? 'not run' : ''; }
    return '<div class="steps">' +
      stepHtml(1, cls(0), 'Save a summary', phase === 's1' || phase === 'timeout'
        ? 'Typed: <span class="mono xs">Update your handoff.md and memory.md now.</span> Waiting for the end of the turn (up to 3 min).'
        : at > 0 ? 'handoff.md: <b>INV-16</b> section updated · memory.md: +1.2 KB under “2026-11-12 | INV-16 pagination”' : 'The app asks api-dev to update handoff.md and memory.md, then waits for the end of its turn (up to 3 min).',
        st(0, 'waiting · 0:' + (phase === 's1' ? '42' : '00') + ' of 3:00', 'saved · 10:59 · 1:08')) +
      stepHtml(2, cls(1), 'Reset the context', 'The app types <span class="mono xs">/clear</span>. Context goes back to the start brief only.', st(1, 'typing /clear…', 'done · context 71% → 2%')) +
      stepHtml(3, cls(2), 'Start brief', 'The app types the start brief: read handoff.md and the Rules part of memory.md. Ready once the brief is confirmed (hook or .ack file).', st(2, 'waiting for confirmation…', 'confirmed · hook · 11:00')) +
      '</div>';
  }
  function setHeader(phase) {
    var b = $('agent-badge');
    if (phase === 's1' || phase === 's2' || phase === 's3') { b.className = 'badge state-paused'; b.innerHTML = '<span class="dot"></span>clearing · step ' + phase[1] + ' of 3'; }
    else if (phase === 'done') { b.className = 'badge state-idle'; b.innerHTML = '<span class="dot"></span>idle · just cleared'; $('ctx-fill').style.width = '4%'; $('ctx-fill').className = 'fill'; $('ctx-text').textContent = '4% of 200k'; }
    else { b.className = 'badge state-active'; b.innerHTML = '<span class="dot"></span>active · 14 min'; $('ctx-fill').style.width = '71%'; $('ctx-fill').className = 'fill warn'; $('ctx-text').textContent = '71% of 200k'; }
  }
  function openClear(phase) {
    clearTimeout(clTimer); $('clear-modal').hidden = false; setHeader(phase);
    var body = '', foot = '';
    if (phase === 'confirm') {
      $('cl-title').textContent = 'Clear api-dev?';
      body = '<span>Saves a summary first, then resets the context. memory.md, handoff.md, the inbox and the queue are kept.</span>' +
        '<dl class="kv"><dt>Context now</dt><dd>71% of 200k · 96.1k tokens</dd><dt>State</dt><dd>active · turn running 14 min</dd><dt>When</dt><dd>At the end of the current turn. The clear goes to the <b>front</b> of the queue; the 3 waiting items follow after the brief.</dd></dl>' +
        steps('confirm') +
        '<div class="field"><label>If the summary is not saved within 3 minutes</label><div class="radio-row">' +
          '<div class="radio-card' + (onFail === 'keep' ? ' checked' : '') + '" data-of="keep"><div class="t">Stop and keep the context</div><div class="d">Nothing is reset. You decide what to do next.</div></div>' +
          '<div class="radio-card' + (onFail === 'force' ? ' checked' : '') + '" data-of="force"><div class="t">Clear anyway</div><div class="d">Resets without a fresh summary. Unsaved work in the context is lost.</div></div>' +
        '</div></div>';
      foot = '<span class="faint xs grow">Logged as <span class="mono">clear</span> in log.jsonl. lead can start the same flow.</span><button class="btn" data-close>Cancel</button><button class="btn primary" id="cl-go">Clear api-dev</button>';
    } else if (phase === 'timeout') {
      $('cl-title').textContent = 'Clear stopped: no summary';
      body = '<div class="callout warn"><span>!</span><span><b>api-dev did not finish its turn within 3 minutes.</b> Nothing was reset; the context (71%) is kept. handoff.md and memory.md did not change since 10:38.</span></div>' + steps('timeout') +
        '<span class="muted small">It may be stuck on a permission prompt or a long command. Check the Terminal tab first.</span>';
      foot = '<button class="btn" id="cl-term">Open terminal</button><span class="grow"></span><button class="btn" data-close>Close</button><button class="btn" id="cl-wait">Wait 3 more minutes</button><button class="btn danger" id="cl-force">Clear without summary</button>';
    } else if (phase === 'done') {
      $('cl-title').textContent = 'api-dev cleared';
      body = '<div class="callout" style="border-color:var(--ok)"><span style="color:var(--ok)">✓</span><span><b>Cleared at 11:00 in 1 min 31 s.</b> Summary saved before the reset; context 71% → 4% after the brief. The 3 queued items now go in one per turn.</span></div>' + steps('done');
      foot = '<a href="#" id="cl-view">View handoff.md</a><span class="grow"></span><button class="btn primary" data-close>Close</button>';
    } else {
      $('cl-title').textContent = 'Clearing api-dev…';
      body = steps(phase) + '<span class="faint xs">You can close this window; progress shows on the agent row and in the header.</span>';
      foot = (phase === 's1' ? '<button class="btn" id="cl-cancel">Cancel clear</button>' : '<button class="btn" disabled title="The reset has started">Cancel clear</button>') + '<span class="grow"></span><button class="btn" data-close>Hide</button>';
      if (phase === 's1' && clTimeout) clTimer = setTimeout(function () { openClear(onFail === 'force' ? 's2' : 'timeout'); }, 1500);
      else clTimer = setTimeout(function () { openClear({ s1: 's2', s2: 's3', s3: 'done' }[phase]); }, phase === 's1' ? 1800 : 1100);
    }
    $('cl-body').innerHTML = body; $('cl-foot').innerHTML = foot;
  }
  $('btn-clear').onclick = function () { clTimeout = false; openClear('confirm'); };
  $('clear-modal').addEventListener('click', function (e) {
    var rc = e.target.closest('[data-of]'); if (rc) { onFail = rc.dataset.of; return; }
    if (e.target.closest('#cl-go')) { openClear('s1'); return; }
    if (e.target.closest('#cl-cancel')) { clearTimeout(clTimer); setHeader('confirm'); $('clear-modal').hidden = true; return; }
    if (e.target.closest('#cl-wait')) { clTimeout = false; openClear('s1'); return; }
    if (e.target.closest('#cl-force')) { clTimeout = false; openClear('s2'); return; }
    if (e.target.closest('#cl-term')) { $('clear-modal').hidden = true; document.querySelector('.tab[data-tab="terminal"]').click(); return; }
    if (e.target.closest('#cl-view')) { e.preventDefault(); $('clear-modal').hidden = true; document.querySelector('.tab[data-tab="memory"]').click(); go('handoff'); }
  });

  /* ------------------------------------------------------------ shared: close dialogs, toolbar, hash */
  document.addEventListener('click', function (e) {
    if (e.target.closest('[data-close]') || e.target.classList.contains('modal-layer')) {
      var m = e.target.closest('.modal-layer'); if (m) m.hidden = true;
    }
  });
  $('m4-toolbar').addEventListener('click', function (e) {
    var b = e.target.closest('[data-m4]'); if (!b) return;
    var a = b.dataset.m4;
    if (/^mem-/.test(a)) { scn = { 'mem-normal': 'normal', 'mem-moved': 'moved', 'mem-empty': 'empty' }[a]; openSec = {}; document.querySelector('.tab[data-tab="memory"]').click(); go('memory'); }
    else if (a === 'clear') { clTimeout = false; openClear('confirm'); }
    else if (a === 'clear-timeout') { clTimeout = true; openClear('confirm'); }
  });
  renderMem(); renderSkills();
  if (location.hash === '#memory') document.querySelector('.tab[data-tab="memory"]').click();
  if (location.hash === '#skills') document.querySelector('.tab[data-tab="skills"]').click();
  if (location.hash === '#clear') openClear('confirm');
})();
