// Mockup-only: the Chat of milestone 7 (Feature 17, docs/plan-m7.md). Not a spec for Iced code.
// Load after mock.js, mock-tabs.js, mock-md.js, mock-board-data.js and mock-composer.js.
//   amChat.seed()                      sample posts, oldest first (a reply carries `thread`)
//   amChat.inYou(p) / inReports(p)     which box shows a post (worked out, never saved)
//   amChat.postHtml(p, o)              one post row; o.box 'you' | 'rep' | 'first' | 'reply', o.replies, o.sel, o.still
//   amChat.cstate / composerHtml / mountComposer   the milestone 6 composer in chat mode (address chips, no Send and Steer switch)
//   amChat.floorDialogHtml / floorDialog           the whole-floor confirmation
//   amChat.tabUnread(id, n)            the "unread" badge on a folder tab (mock-tabs.js is not changed)
(function () {
  var C = window.amComposer, AG = window.AM_AGENTS || {}, CARDS = window.AM_CARDS || [];
  function esc(s) { return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;'); }
  function cardQ(id) { var c = CARDS.filter(function (x) { return x.id === id; })[0]; return c && c.humanQA.length ? c.humanQA[c.humanQA.length - 1].q : ''; }

  // Every agent that is not archived can be addressed, temps included. "Whole floor" = all of them.
  var FLOOR = [
    { id: 'lead',      state: 'active' },
    { id: 'api-dev',   state: 'active' },
    { id: 'ui-dev',    state: 'idle' },
    { id: 'qa',        state: 'idle',    note: 'queue paused by you · the message waits' },
    { id: 'reviewer',  state: 'active' },
    { id: 'researcher', state: 'stopped', note: 'stopped · the message waits in its queue' },
    { id: 'temp-7f3a', state: 'active' }
  ];
  var cfg = { confirmFloor: true }; // setting chatConfirmFloorPost

  function seed() {
    var S = C.SAMPLES, c = C.copy;
    return [
      { id: 'd1', day: 'Yesterday', t: '15:10', from: 'planner', gone: 'archived', to: ['lead'], tag: 'done', work: 'INV-8', subject: 'Build plan drafted',
        body: 'The plan is in `docs/plan.md`: 4 milestones, 14 tasks. Open point: the currency of EU invoices.' },
      { id: 'y2', day: 'Yesterday', t: '15:20', from: 'reviewer', to: ['user'], tag: 'question', work: 'INV-13', ask: { card: 'INV-13' },
        body: 'Banker\'s rounding or half-up for totals?', q: 'answered',
        ans: { text: 'Half-even (banker\'s), same as the accounting export.', t: '15:31', via: 'Ask me', dl: 'delivered' } },
      { id: 'y2a', thread: 'y2', day: 'Yesterday', t: '15:31', from: 'user', to: ['reviewer'], tag: 'post', via: 'Ask me',
        body: 'Half-even (banker\'s), same as the accounting export.', dl: [{ a: 'reviewer', s: 'delivered' }] },
      { id: 'y1', day: 'Yesterday', t: '16:40', from: 'user', to: [], tag: 'post',
        body: 'Plan the VAT work for this week. Keep the migration separate from the UI change.', dl: [{ a: 'lead', s: 'delivered' }] },
      { id: 'y1a', thread: 'y1', day: 'Yesterday', t: '16:52', from: 'lead', to: ['user'], tag: 'report',
        body: 'Planned. Three cards are on the board:\n\n- **INV-16** migration and backfill (a temp, own worktree)\n- **INV-15** VAT on the invoice list (ui-dev, after INV-16)\n- **INV-13** review of rounding (reviewer)' },
      { id: 'd2', day: 'Yesterday', t: '18:22', from: 'api-dev', to: ['lead'], tag: 'done', work: 'INV-14', subject: 'Invoice totals endpoint',
        body: '`GET /invoices/{id}/totals` returns net, vat and gross per rate.\n\n- 42 tests pass\n- half-even rounding, as decided on INV-13', att: [c(S.log)] },

      { id: 'd3', day: 'Today', t: '08:50', from: 'ui-dev', to: ['lead'], tag: 'done', work: 'INV-9', subject: 'Line items table',
        body: 'Table with sideways scroll under 700 px, as answered on the card.' },
      { id: 'p3', day: 'Today', t: '09:12', from: 'user', to: ['api-dev', 'ui-dev'], tag: 'post', work: 'INV-13',
        body: 'The gross total is off by **0.01** for invoices with more than one VAT rate, see the screenshot. Compare with the PDF spec, page 4.',
        att: [c(S.image), c(S.file)], dl: [{ a: 'api-dev', s: 'delivered' }, { a: 'ui-dev', s: 'delivered' }] },
      { id: 'p3a', thread: 'p3', day: 'Today', t: '09:20', from: 'api-dev', to: ['user'], tag: 'report', work: 'INV-13',
        body: 'Found it: rounding is applied per line and again on the sum. Fix is in `src/totals.rs`, one test added for mixed rates.' },
      { id: 'p3b', thread: 'p3', day: 'Today', t: '09:24', from: 'user', to: ['api-dev'], tag: 'post', body: 'Good. Keep half-even.', dl: [{ a: 'api-dev', s: 'delivered' }] },
      { id: 'p3c', thread: 'p3', day: 'Today', t: '10:55', from: 'ui-dev', to: ['user'], tag: 'report', work: 'INV-13', unread: true,
        body: 'The list shows the fixed totals now. Screenshot attached.', att: [c(S.pasted)] },
      { id: 'p4', day: 'Today', t: '09:40', from: 'researcher', to: ['user'], tag: 'report', work: 'INV-17', subject: 'PDF libraries compared',
        body: '## Three candidates for the PDF export\n\n1. **printpdf**: pure Rust, no system packages, tables by hand.\n2. **typst as a library**: best layout, templates are text files, larger binary.\n3. **headless browser**: reuses the HTML invoice, needs a browser on the server.\n\n> My pick is typst: the invoice template can live next to the code and be reviewed like code.\n\n```toml\n[dependencies]\ntypst = "0.14"\ntypst-pdf = "0.14"\n```\n\nOpen points:\n\n- fonts must be bundled for the euro sign\n- page numbers need a second pass\n- the binary grows by about 18 MB\n\nFull notes are in [the research file](agent-detail.html). Nothing is blocked on this.',
        att: [c(S.file)] },
      { id: 'p5', day: 'Today', t: '10:02', from: 'api-dev', to: ['user'], tag: 'question', work: 'INV-12', ask: { card: 'INV-12' }, q: 'open',
        body: cardQ('INV-12'), opts: [{ l: 'Always EUR' }, { l: 'Customer setting', rec: true }, { l: 'Per invoice' }] },
      { id: 'p11', day: 'Today', t: '10:10', from: 'reviewer', to: ['user'], tag: 'question', work: 'INV-11', ask: { card: 'INV-11' }, q: 'open',
        body: cardQ('INV-11'), opts: [{ l: 'Keep the UUID suffix' }, { l: 'Gap-free counter per year' }] },
      { id: 'p6', day: 'Today', t: '10:20', from: 'temp-7f3a', to: ['user'], tag: 'question', work: 'INV-16', q: 'open',
        body: 'Quick one: may I drop the old `vat` column in the same migration, or keep it for one release?' },
      { id: 'p7', day: 'Today', t: '10:31', from: 'user', to: ['all'], tag: 'post',
        body: 'Freeze: no pushes to `main` until the release is tagged.',
        dl: [{ a: 'lead', s: 'delivered' }, { a: 'api-dev', s: 'delivered' }, { a: 'ui-dev', s: 'delivered' }, { a: 'qa', s: 'queued', why: 'queue paused by you' },
             { a: 'reviewer', s: 'cancelled', why: 'cancelled by you in the Queue tab' }, { a: 'researcher', s: 'queued', why: 'agent stopped; it waits in the queue' },
             { a: 'temp-7f3a', s: 'failed', why: 'queue full (50 items)' }] },
      { id: 'p8', day: 'Today', t: '10:48', from: 'temp-51c0', gone: 'temp ended', to: ['user'], tag: 'done', work: 'INV-7', subject: 'Schema for invoices and customers', unread: true,
        body: 'Both tables are in `migrations/0007_schema.sql`, with the foreign key and the two indexes. Branch `temp/51c0-schema` is ready to merge.' },
      { id: 'p9', day: 'Today', t: '11:05', from: 'lead', to: ['user'], tag: 'question', work: 'INV-20', ask: { card: 'INV-20' }, q: 'open', unread: true,
        body: cardQ('INV-20'), opts: [{ l: 'Yes, ship without it' }, { l: 'No, hold the release' }] },
      { id: 'd5', day: 'Today', t: '11:20', from: 'temp-7f3a', to: ['lead'], tag: 'done', work: 'INV-16', subject: 'vat_rate column with migration and backfill', unread: true,
        body: 'Done in worktree `temp/7f3a-vat`.\n\n- migration `0008_vat_rate.sql` adds the column, default 21.00\n- backfill ran on the dev copy: 18 402 rows, 0 errors\n- `cargo test` 44 passed\n- the old `vat` column is kept for one release, as you answered\n- down migration tested once\n- ui-dev can start INV-15 now\n\nBranch is ready to merge; nothing pushed.' },
      { id: 'd6', day: 'Today', t: '11:26', from: 'qa', to: ['api-dev'], tag: 'done', work: 'INV-13', subject: 'Retest of totals passed', unread: true,
        body: 'All 6 mixed-rate invoices match the PDF to the cent.' }
    ];
  }
  function inYou(p) { return p.from === 'user' || p.to.indexOf('user') >= 0 || p.tag === 'question'; }
  function inReports(p) { return p.tag === 'done'; }

  function who(p) {
    if (p.from === 'user') return { name: 'you', av: 'ME', cls: 'me', tag: '' };
    if (p.from === 'app') return { name: 'Agent Monitor', av: 'AM', cls: 'app', tag: '<span class="tag ms">app</span>' };
    var a = AG[p.from] || { av: '?', cls: '' };
    return { name: p.from, av: a.av, cls: a.cls,
      tag: a.cls === 'lead' ? '<span class="tag lead">orchestrator</span>' : a.cls === 'temp' ? '<span class="tag temp">temp</span>' : '' };
  }
  function rcp(d) {
    return '<span class="ch-rcp' + (d.s === 'failed' ? ' bad' : '') + '" title="' + esc(d.why || d.s) + '">' + esc(d.a) +
      '<span class="qstate ' + d.s + '">' + d.s + (d.s === 'failed' && d.why ? ' · ' + esc(d.why) : '') + '</span></span>';
  }
  function att(x, expired) {
    if (expired) return '<span class="ch-att expired">' + C.chip(x, { ro: true }) + '<span>expired · the copy was removed after 30 days</span></span>';
    return '<span class="ch-att">' + C.chip(x, { ro: true }) + '<button class="ch-lnk" data-ch="open">Open</button><button class="ch-lnk" data-ch="show">Show in folder</button></span>';
  }
  function lines(md) { return md.split('\n').length + Math.floor(md.length / 90); }

  // the question part of a post: options, answer, or how it was closed
  function qpart(p, o) {
    var card = p.ask && p.ask.card, h = '';
    var links = card ? '<a class="ch-lnk" href="board.html#' + card + '">Card ' + card + ' ↗</a><a class="ch-lnk" href="ask-me.html#' + card + '">Ask me ↗</a>'
                     : '<span>no card</span><a class="ch-lnk" href="ask-me.html">Ask me ↗</a>';
    if (p.q === 'open') {
      if (p.opts) {
        h += '<div class="ch-opts">' + p.opts.map(function (x, i) {
          return '<button class="ch-opt' + (x.rec ? ' rec' : '') + (x.on ? ' on' : '') + '" data-ch="opt" data-i="' + i + '">' +
            (p.multi ? '<span class="check' + (x.on ? ' on' : '') + '">' + (x.on ? '✓' : '') + '</span>' : '') + esc(x.l) + (x.rec ? '<span class="r">recommended</span>' : '') + '</button>';
        }).join('') + (p.multi ? '<button class="btn primary sm" data-ch="opt-send"' + (p.opts.some(function (x) { return x.on; }) ? '' : ' disabled') + '>Send answer</button>' : '') + '</div>';
      }
      h += '<div class="ch-foot"><button class="btn sm' + (p.opts ? '' : ' primary') + '" data-ch="answer">' + (p.opts ? 'Write an answer' : 'Answer') + '</button>' +
        (card ? '' : '<button class="btn sm ghost" data-ch="dismiss" title="Closes the question. Nothing is sent to ' + esc(p.from) + '.">Dismiss</button>') +
        '<span class="grow"></span>' + links + '</div>';
    } else if (p.q === 'answered') {
      h += '<div class="ch-ans"><div class="hd"><b style="color:var(--text)">Your answer</b><span>· ' + p.ans.t + (p.ans.via ? ' · given on ' + p.ans.via : '') + '</span><span class="grow"></span>' +
        '<span class="qstate ' + (p.ans.dl || 'delivered') + '">' + (p.ans.dl || 'delivered') + '</span></div><div>' + esc(p.ans.text) + '</div>' +
        '<div class="hd">' + (card ? '<span>saved on ' + card + ' in tasks.json</span>' : '<span>sent to ' + esc(p.from) + ' as a reply</span>') + '<span class="grow"></span>' + links + '</div></div>';
    } else if (p.q === 'dismissed') {
      h += '<div class="ch-foot"><span class="ch-closed">Dismissed by you · ' + (p.closedAt || '10:34') + '. Nothing was sent to ' + esc(p.from) + '.</span><span class="grow"></span>' + links + '</div>';
    } else if (p.q === 'card-answered') {
      h += '<div class="ch-foot"><span class="ch-closed">Answered on the card (changed in tasks.json) · closed at the next board scan.</span><span class="grow"></span>' + links + '</div>';
    } else if (p.q === 'card-removed') {
      h += '<div class="ch-foot"><span class="ch-closed">Card ' + card + ' was removed · the question is closed.</span></div>';
    }
    return h;
  }

  function postHtml(p, o) {
    o = o || {};
    var w = who(p), box = o.box || 'you', row = box === 'you' || box === 'rep', me = p.from === 'user';
    var cut = row && !p.full && lines(p.body) > (box === 'rep' ? 6 : 12);
    var cls = 'ch-post' + (row && !o.still ? ' click' : '') + (o.sel ? ' selected' : '') + (p.q === 'open' ? ' q-open' : '') + (p.gone ? ' gone' : '') + (box === 'reply' ? ' reply' : '');
    var h = '<div class="' + cls + '" data-post="' + p.id + '">' +
      '<span class="avatar ' + w.cls + '">' + w.av + '</span><div class="ch-col">' +
      '<div class="ch-hd"><span class="ch-name">' + esc(w.name) + '</span>' + w.tag +
      (p.gone ? '<span class="faint xs">' + esc(p.gone) + '</span>' : '') +
      '<span class="ch-time">' + p.t + '</span>' + (p.unread ? '<span class="ch-dot" title="unread"></span>' : '') +
      (p.tag !== 'post' ? '<span class="ch-tag ' + p.tag + '">' + p.tag + '</span>' : '') +
      (p.work ? '<a class="ch-work" href="board.html#' + p.work + '" title="Open the card">' + p.work + '</a>' : '') +
      (box === 'rep' && p.to[0] ? '<span class="faint xs">to ' + esc(p.to[0] === 'user' ? 'you' : p.to[0]) + '</span>' : '') +
      (p.via ? '<span class="faint xs">answered on ' + p.via + '</span>' : '') +
      (p.q === 'open' ? '<span class="grow"></span><span class="qflag">? open</span>' : p.q === 'answered' ? '<span class="grow"></span><span class="qflag answered">✓ answered</span>' : '') + '</div>';
    if (p.subject) h += '<div class="ch-subj">' + esc(p.subject) + '</div>';
    h += '<div class="md ch-body' + (cut ? (box === 'rep' ? ' cut6' : ' cut') : '') + '">' + amMarkdown(p.body) + '</div>';
    if (cut) h += '<button class="ch-lnk" data-ch="more">more ▾</button>';
    if (p.att && p.att.length) h += '<div class="ch-atts">' + p.att.map(function (x) { return att(x, p.expired); }).join('') + '</div>';
    if (me && p.dl) {
      var floor = p.to[0] === 'all';
      h += '<div class="ch-rcps"><span>' + (floor ? 'whole floor (' + p.dl.length + ')' : p.to.length ? 'to' : 'to the orchestrator') + '</span>' + p.dl.map(rcp).join('') + '</div>';
    }
    if (p.tag === 'question') h += qpart(p, o);
    var n = o.replies || 0;
    if (row && (n || p.q !== 'open')) { // an open question with no reply has "Answer" instead of "Reply"
      h += '<div class="ch-foot"><button class="ch-lnk" data-ch="thread">' + (n ? 'Open thread' : 'Reply') + '</button>' +
        (n ? '<span class="n">' + n + (n === 1 ? ' reply' : ' replies') + (o.newReply ? '<span class="ch-dot" title="unread reply"></span>' : '') + '</span>' : '') + '</div>';
    }
    return h + '</div></div>';
  }

  // ---------- chat composer ----------
  function cstate(p) {
    var s = { to: [], floor: false, text: '', chips: [], copying: null, copyFailed: false, refused: null, drag: false, pick: false, pq: '', picks: 0, thread: false, replyTo: null, sent: null };
    for (var k in (p || {})) s[k] = p[k];
    return s;
  }
  function ok(s) { return s.chips.filter(function (x) { return !x.bad; }); }
  function canPost(s) { return !!(s.text.trim() || ok(s).length) && !s.copying; }
  function av(id) { var a = AG[id] || { av: '?', cls: '' }; return '<span class="avatar ' + a.cls + '" style="width:18px;height:18px;font-size:9px">' + a.av + '</span>'; }
  function pickHtml(s, still) {
    var q = (s.pq || '').toLowerCase();
    var rows = FLOOR.filter(function (a) { return !q || (a.id + ' ' + (AG[a.id] || {}).role).toLowerCase().indexOf(q) >= 0; }).map(function (a) {
      var on = s.to.indexOf(a.id) >= 0, st = a.state === 'stopped' ? 'state-archived' : 'state-' + a.state;
      return '<div class="mi' + (on ? ' on' : '') + '" data-ch="pick-a" data-a="' + a.id + '" title="' + esc(a.note || '') + '">' + av(a.id) + '<span class="grow ellipsis">' + a.id +
        ' <span class="faint xs">' + esc((AG[a.id] || {}).role || '') + '</span></span><span class="badge ' + st + '"><span class="dot"></span>' + a.state + '</span>' + (on ? '<b>✓</b>' : '') + '</div>';
    }).join('');
    return '<div class="ch-pick' + (still ? ' still' : '') + '"><input class="input" data-ch="pick-q" placeholder="Search agents" value="' + esc(s.pq || '') + '">' +
      (rows || '<div class="mi faint">No agent matches</div>') +
      '<div class="mi" data-ch="floor"><span class="grow"><b>Whole floor</b> <span class="faint xs">every agent that is not archived</span></span><span class="tag">' + FLOOR.length + '</span></div>' +
      '<div class="ft">Archived agents are not offered. A stopped or paused agent can be addressed: the message waits in its queue.</div></div>';
  }
  function composerHtml(s, o) {
    o = o || {};
    C.validate(s);
    var good = ok(s), tot = good.reduce(function (a, x) { return a + (x.mb || 0); }, 0);
    var h = '<div class="cmp-wrap"><div class="cmp' + (s.drag ? ' drag' : '') + (s.copying ? ' locked' : '') + '">';
    if (s.drag) h += '<div class="cmp-drop">↓ Drop to attach to this post<span class="faint xs" style="font-weight:400">files and images are copied once for all addressed agents · a folder is passed as a path</span></div>';
    // address row
    h += '<div class="ch-addr"><span class="faint xs">To</span>';
    if (s.floor) h += '<span class="ch-to floor">Whole floor · ' + FLOOR.length + ' agents<button class="cmp-x" data-ch="unfloor" title="Remove">✕</button></span>';
    else if (s.to.length) h += s.to.map(function (id, i) { return '<span class="ch-to">' + av(id) + esc(id) + '<button class="cmp-x" data-ch="rm-to" data-i="' + i + '" title="Remove">✕</button></span>'; }).join('');
    else h += '<span class="ch-to none">the orchestrator <span class="faint xs">· no address chosen</span></span>';
    if (!s.floor) h += '<button class="cmp-add" data-ch="pick" title="Address one or several agents">＋ Agent</button><button class="cmp-add" data-ch="floor" title="Every agent that is not archived">Whole floor</button>';
    if (s.pick) h += pickHtml(s, o.still);
    h += '</div>';
    if (s.chips.length) {
      h += '<div class="cmp-chips">' + s.chips.map(function (x, i) { return C.chip(x, { i: i, ro: !!s.copying }); }).join('') +
        '<span class="cmp-total' + (good.length >= C.LIM.count || tot > C.LIM.msgMb * 0.9 ? ' over' : '') + '">' + good.length + ' of ' + C.LIM.count + ' · ' + C.size(tot || 0.001).replace('1 KB', '0 KB') + ' of ' + C.LIM.msgMb + ' MB</span></div>';
    }
    if (s.copying) h += '<div class="cmp-prog"><span class="qstate delivering">attaching ' + s.copying.done + ' of ' + s.copying.total + '</span><div class="track"><div class="fill" style="width:' +
      Math.round(100 * s.copying.done / s.copying.total) + '%"></div></div><span class="faint xs">copying into the chat folder · posted when every copy is finished</span></div>';
    h += '<textarea class="cmp-text" rows="1"' + (s.copying ? ' readonly' : '') + ' placeholder="' +
      (s.thread ? 'Reply in this thread. Enter sends, Shift+Enter adds a line.' : 'Write to the floor. Enter sends, Shift+Enter adds a line; paste an image or drop files to attach.') + '">' + esc(s.text) + '</textarea>';
    var label = '<b>delivers when idle</b> · ' + (s.floor ? 'wakes ' + FLOOR.length + ' agents'
      : s.to.length > 1 ? 'each of the ' + s.to.length + ' gets its own message'
      : s.to.length ? 'through ' + esc(s.to[0]) + '\'s queue' : 'to the orchestrator');
    h += '<div class="cmp-bar"><button class="cmp-add" data-ch="add-file" title="Pick files or images (several at once)"' + (s.copying ? ' disabled' : '') + '>＋ File or image</button>' +
      '<button class="cmp-add" data-ch="add-folder" title="Pick a folder: passed as a path, not copied"' + (s.copying ? ' disabled' : '') + '>＋ Folder</button><span class="grow"></span>' +
      '<span class="cmp-label">' + label + '</span>' +
      '<button class="btn primary cmp-send" data-ch="post"' + (canPost(s) ? '' : ' disabled title="' + (s.copying ? 'Attachments are being copied' : 'Write something or attach something first') + '"') + '>' +
      (s.copying ? 'Attaching…' : s.thread ? '➤ Reply' : '➤ Post') + '</button></div></div>';
    if (s.refused) h += '<div class="cmp-line refused"><span class="t"><b>Not posted:</b> ' + s.refused + '</span></div>';
    if (s.copyFailed) h += '<div class="cmp-line failed"><span class="t"><b>Not posted:</b> could not copy invoice-spec-v3.pdf (open in another program). Nothing was delivered; the partial copies were removed.</span><button class="btn sm" data-ch="retry">Try again</button></div>';
    if (s.sent) h += '<div class="cmp-line ok"><span class="t">' + s.sent + '</span></div>';
    return h + '</div>';
  }

  function floorDialogHtml() {
    var busy = FLOOR.filter(function (a) { return a.state === 'active'; }).length;
    return '<div class="dialog" style="width:500px" role="dialog"><div class="dialog-head"><h2>Post to the whole floor?</h2></div>' +
      '<div class="dialog-body"><span>This post goes to <b>' + FLOOR.length + ' agents</b>: every agent on invoice-service that is not archived, the orchestrator and temps included.</span>' +
      '<div class="callout warn"><span>⚠</span><span>Each of them is woken and uses tokens to read and answer it. ' + busy + ' are busy now and get it when their turn ends; ' +
      '2 are stopped or paused and get it when they run again.</span></div>' +
      '<div class="row small"><span class="check" data-ch="noask"></span><span>Do not ask again <span class="faint">(Settings · Chat · confirm a whole-floor post)</span></span></div></div>' +
      '<div class="dialog-foot"><span class="grow"></span><button class="btn" data-dismiss>Cancel</button><button class="btn primary" data-ok>Post to ' + FLOOR.length + ' agents</button></div></div>';
  }
  function floorDialog(onOk) {
    var m = document.createElement('div'); m.className = 'modal-layer'; m.style.zIndex = 60; m.id = 'floor-dialog'; m.innerHTML = floorDialogHtml();
    document.body.appendChild(m);
    m.addEventListener('click', function (e) {
      if (e.target === m || e.target.closest('[data-dismiss]')) { m.remove(); return; }
      if (e.target.closest('[data-ok]')) { if (m.querySelector('.check.on')) cfg.confirmFloor = false; m.remove(); onOk(); }
    });
  }

  var PICKS = ['file', 'image', 'log', 'big'];
  function mountComposer(el, s, o) {
    el._ch = { s: s, o: o || {} };
    function cur() { return el._ch.s; }
    function draw(focus) {
      el.innerHTML = composerHtml(cur()); C.fit(el);
      var q = el.querySelector('[data-ch="pick-q"]'), ta = el.querySelector('.cmp-text');
      if (cur().pick && q) { q.focus(); q.setSelectionRange(q.value.length, q.value.length); }
      else if (focus) { ta.focus(); ta.setSelectionRange(ta.value.length, ta.value.length); }
    }
    function finish(item) {
      var s = cur(); s.copying = null;
      var names = item.floor ? 'the whole floor (' + FLOOR.length + ')' : item.to.length ? item.to.join(', ') : 'the orchestrator';
      s.sent = '<b>Posted</b> · queued for ' + esc(names) + '. Each one gets it when idle.';
      s.text = ''; s.chips = []; s.pick = false;
      if (!s.thread) { s.to = []; s.floor = false; }
      if (el._ch.o.onPost) el._ch.o.onPost(item);
      if (el._ch.s === s) draw(true);
    }
    function go() {
      var s = cur(), list = ok(s), item = { to: s.to.slice(), floor: s.floor, text: s.text.trim(), chips: list };
      var files = list.filter(function (x) { return x.kind !== 'folder'; }).length;
      s.sent = null; s.copyFailed = false; s.refused = null; s.chips = list;
      if (!files) return finish(item);
      s.copying = { done: 0, total: files }; draw();
      var t = setInterval(function () {
        if (el._ch.s !== s) { clearInterval(t); s.copying = null; return; }
        s.copying.done++;
        if (s.copying.done >= files) { clearInterval(t); finish(item); } else draw();
      }, 450);
    }
    function send() {
      var s = cur(); if (!canPost(s)) return;
      if (s.floor && cfg.confirmFloor) floorDialog(go); else go();
    }
    if (!el._chBound) {
      el._chBound = true;
      el.addEventListener('input', function (e) {
        var s = cur();
        if (e.target.dataset.ch === 'pick-q') { s.pq = e.target.value; draw(); return; }
        if (!e.target.classList.contains('cmp-text')) return;
        s.text = e.target.value; C.fit(el);
        el.querySelector('.cmp-send').disabled = !canPost(s);
        var okl = el.querySelector('.cmp-line.ok'); if (okl) { okl.remove(); s.sent = null; }
      });
      el.addEventListener('keydown', function (e) {
        if (e.target.classList.contains('cmp-text') && e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); send(); }
        if (e.key === 'Escape' && cur().pick) { cur().pick = false; draw(true); }
      });
      el.addEventListener('click', function (e) {
        var rm = e.target.closest('[data-cmp="rm"]'), s = cur();
        if (rm) { s.chips.splice(+rm.dataset.i, 1); draw(true); return; }
        var b = e.target.closest('[data-ch]'); if (!b) return;
        var a = b.dataset.ch;
        if (a === 'pick') { s.pick = !s.pick; s.pq = ''; draw(); }
        else if (a === 'pick-a') { var i = s.to.indexOf(b.dataset.a); if (i >= 0) s.to.splice(i, 1); else s.to.push(b.dataset.a); draw(); }
        else if (a === 'floor') { s.floor = true; s.pick = false; draw(true); }
        else if (a === 'unfloor') { s.floor = false; draw(true); }
        else if (a === 'rm-to') { s.to.splice(+b.dataset.i, 1); draw(true); }
        else if (a === 'add-file') { s.chips.push(C.copy(C.SAMPLES[PICKS[s.picks++ % PICKS.length]])); s.sent = null; draw(true); }
        else if (a === 'add-folder') { s.chips.push(C.copy(C.SAMPLES.folder)); s.sent = null; draw(true); }
        else if (a === 'post' || a === 'retry') send();
      });
      el.addEventListener('dragover', function (e) { e.preventDefault(); var s = cur(); if (!s.drag && !s.copying) { s.drag = true; draw(); } });
      el.addEventListener('dragleave', function (e) { if (el.contains(e.relatedTarget)) return; var s = cur(); if (s.drag) { s.drag = false; draw(); } });
      el.addEventListener('drop', function (e) {
        e.preventDefault(); var s = cur(); s.drag = false;
        var fl = e.dataTransfer && e.dataTransfer.files;
        if (fl && fl.length) for (var i = 0; i < fl.length; i++) s.chips.push({ kind: /^image\//.test(fl[i].type) ? 'image' : 'file', name: fl[i].name, mb: fl[i].size / 1048576, src: fl[i].name });
        else s.chips.push(C.copy(C.SAMPLES.file));
        draw(true);
      });
      el.addEventListener('paste', function (e) {
        var its = (e.clipboardData && e.clipboardData.items) || [];
        for (var i = 0; i < its.length; i++) if (/^image\//.test(its[i].type)) {
          var f = its[i].getAsFile(); e.preventDefault();
          cur().chips.push({ kind: 'image', name: 'pasted-' + String(Date.now()).slice(-6) + '.png', mb: f ? f.size / 1048576 : 0.3, src: null, color: '#6b5aa6' });
          return draw(true);
        }
      });
    }
    draw();
    return { draw: draw, focus: function () { draw(true); } };
  }

  // ---------- "unread" badge on a folder tab (You count only). mock-tabs.js draws the bar; this adds to it. ----------
  var tabN = {}, obs = null;
  function paintTabs() {
    var bar = document.getElementById('foldertabs'); if (!bar) return;
    if (obs) obs.disconnect();
    bar.querySelectorAll('.ftab').forEach(function (t) {
      var old = t.querySelector('.tb.unread'); if (old) old.remove();
      var n = tabN[t.dataset.id]; if (!n) return;
      var b = document.createElement('span'); b.className = 'tb unread'; b.title = n + ' unread in the You box of this floor\'s Chat'; b.textContent = '✉ ' + n;
      t.insertBefore(b, t.querySelector('.tb.ask') || t.querySelector('.tb.fail') || t.querySelector('.ftab-x'));
    });
    if (!obs) obs = new MutationObserver(paintTabs);
    obs.observe(bar, { childList: true });
  }
  function tabUnread(id, n) { tabN[id] = n; paintTabs(); }

  window.amChat = { seed: seed, inYou: inYou, inReports: inReports, postHtml: postHtml, cstate: cstate, composerHtml: composerHtml, mountComposer: mountComposer,
    pickHtml: pickHtml, floorDialogHtml: floorDialogHtml, floorDialog: floorDialog, tabUnread: tabUnread, FLOOR: FLOOR, cfg: cfg, av: av, esc: esc };
})();
