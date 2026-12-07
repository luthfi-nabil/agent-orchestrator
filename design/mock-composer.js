// Mockup-only: the composer of milestone 6 (Feature 16, plan.md section 3.10).
// None of this is a spec for Iced code; it lets reviewers click through every state.
//   amComposer.html(state)             markup of one composer (static state gallery)
//   amComposer.mount(el, state, opts)  live composer; the state object is the per-agent draft,
//                                      so mounting another agent's state and coming back loses nothing
//   amComposer.state(patch)            a fresh state
//   amComposer.chip / rowChips / promptText / SAMPLES / LIM  shared with the Queue tab
(function () {
  var LIM = { count: 10, fileMb: 25, msgMb: 100 };

  // How a Steer reaches a busy agent, per provider (spike-steer.md). Anything not listed interrupts.
  var METHOD = {
    claude:      { m: 'join',      t: 'joins the running turn', done: 'joined the running turn · 0.4 s' },
    antigravity: { m: 'join',      t: 'joins the running turn (Enter, then Alt+M)', done: 'Enter, then Alt+M · taken in 2.1 s, the running command kept going' },
    interrupt:   { m: 'interrupt', t: 'interrupts the turn first (Esc)', done: 'Esc, idle after 1.8 s, then typed' }
  };
  function method(s) { return METHOD[s.provider] || METHOD.interrupt; }

  // Queue pause reasons that block everything: a Steer is refused at once.
  var PAUSE = {
    'budget':          { why: 'is paused by its token budget', act: 'Open Guardrails', href: 'guardrails.html#budgets' },
    'limit':           { why: 'is paused by a usage limit (5-hour window at 96%, resets 14:10)', act: 'Open Guardrails', href: 'guardrails.html#limits' },
    'breaker-stop':    { why: 'was stopped by the circuit breaker', act: 'Open Guardrails', href: 'guardrails.html#breaker' },
    'user':            { why: 'has its queue paused by you', act: 'Resume queue', cmd: 'resume' },
    'delivery-failed': { why: 'has its queue paused after a failed delivery', act: 'Open Queue tab', href: 'agent-detail.html#queue' }
  };
  // Agent states in which nothing can be sent, Send or Steer.
  var OFF = {
    'archived':    { t: 'is archived', act: 'Restore' },
    'stopped':     { t: 'is stopped (its process ended)', act: 'Restart' },
    'not-started': { t: 'is not started (provider not logged in)', act: 'Log in…' },
    'brief':       { t: 'has not confirmed its brief', act: 'Resend brief' }
  };

  var SAMPLES = {
    image:  { kind: 'image',  name: 'totals-wrong.png',    mb: 0.17, src: 'C:\\Users\\you\\Pictures\\totals-wrong.png', color: '#3f6f8f' },
    pasted: { kind: 'image',  name: 'pasted-104512.png',   mb: 0.41, src: null, color: '#6b5aa6' },
    file:   { kind: 'file',   name: 'invoice-spec-v3.pdf', mb: 1.8,  src: 'D:\\Docs\\invoice-spec-v3.pdf' },
    log:    { kind: 'file',   name: 'cargo-test.log',      mb: 0.04, src: 'D:\\Projects\\invoice-service\\target\\cargo-test.log' },
    folder: { kind: 'folder', name: 'docs\\api',           mb: null, src: 'D:\\Projects\\invoice-service\\docs\\api' },
    big:    { kind: 'file',   name: 'db-dump.sql',         mb: 61,   src: 'D:\\Backups\\db-dump.sql' },
    video:  { kind: 'file',   name: 'screen-recording.mp4', mb: 24,  src: 'C:\\Users\\you\\Videos\\screen-recording.mp4' },
    gone:   { kind: 'folder', name: 'old-exports',         mb: null, src: 'D:\\Projects\\old-exports', missing: true }
  };
  function copy(c) { var o = {}; for (var k in c) o[k] = c[k]; return o; }
  function esc(s) { return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;'); }
  function size(mb) {
    if (mb == null) return 'path only';
    if (mb < 1) return Math.max(1, Math.round(mb * 1024)) + ' KB';
    return (mb >= 10 ? Math.round(mb) : mb.toFixed(1)) + ' MB';
  }
  function okChips(s) { return s.chips.filter(function (c) { return !c.bad; }); }
  function totalMb(list) { return list.reduce(function (a, c) { return a + (c.mb || 0); }, 0); }

  // Limits (settings): 10 attachments, 25 MB per file, 100 MB per message. A refused chip is never sent.
  function validate(s) {
    var n = 0, tot = 0;
    s.chips.forEach(function (c) {
      c.bad = null;
      if (c.missing) c.bad = 'folder not found';
      else if (c.mb > LIM.fileMb) c.bad = 'over ' + LIM.fileMb + ' MB';
      else if (n >= LIM.count) c.bad = 'more than ' + LIM.count + ' attachments';
      else if (tot + (c.mb || 0) > LIM.msgMb) c.bad = 'message over ' + LIM.msgMb + ' MB';
      else { n++; tot += c.mb || 0; }
    });
  }

  // o.ro: no remove button (queue rows, history); o.mini: small form; o.i: index for the remove button
  function chip(c, o) {
    o = o || {};
    var ext = c.kind === 'folder' ? 'DIR' : (c.name.split('.').pop() || '').slice(0, 3).toUpperCase();
    var lead = c.kind === 'image' ? '<span class="th" style="background:' + (c.color || '#3f6f8f') + '"></span>' : '<span class="kd">' + esc(ext) + '</span>';
    return '<span class="cmp-chip ' + c.kind + (c.bad ? ' bad' : '') + (o.ro ? ' ro' : '') + (o.mini ? ' mini' : '') + '" title="' +
      esc(c.kind + ' · ' + (c.src || 'pasted from the clipboard') + (c.kind === 'folder' ? ' · passed as a path, not copied' : ' · copied into the floor when sent')) + '">' +
      lead + '<span class="nm">' + esc(c.name) + '</span>' + (o.mini ? '' : '<span class="sz">' + size(c.mb) + '</span>') +
      (c.bad ? '<span class="why">' + c.bad + '</span>' : '') +
      (o.ro ? '' : '<button class="cmp-x" data-cmp="rm" data-i="' + o.i + '" title="Remove">✕</button>') + '</span>';
  }
  // Queue row: up to 2 chips, a count when there are more.
  function rowChips(list) {
    if (!list || !list.length) return '';
    var names = list.map(function (c) { return c.name; }).join(', ');
    if (list.length > 2) return '<span class="q-att" title="' + esc(names) + '"><span class="n">▤ ' + list.length + ' attachments</span></span>';
    return '<span class="q-att">' + list.map(function (c) { return chip(c, { ro: true, mini: true }); }).join('') + '</span>';
  }
  // What the agent gets: the paths after the message text (F16.4b).
  function promptText(text, list, agent, owner) {
    var base = 'D:\\Projects\\invoice-service\\.agentmonitor\\agents\\' + agent + '\\attachments\\' + (owner || 'q-0042') + '\\';
    var t = text;
    if (list.length) {
      t += (t ? '\n\n' : '') + 'Attachments (read them from these paths):';
      list.forEach(function (c) {
        t += '\n- ' + c.kind + ': ' + (c.kind === 'folder' ? c.src + ' (folder, not copied)' : base + c.name + ' (' + size(c.mb) + ')');
      });
    }
    return t;
  }

  function state(p) {
    var s = { agent: 'api-dev', lead: false, provider: 'claude', busy: true, queued: 3, mode: 'send', text: '', chips: [],
      copying: null, copyFailed: false, drag: false, off: null, pause: null, held: null, failed: false, sent: null, picks: 0 };
    for (var k in (p || {})) s[k] = p[k];
    return s;
  }
  function canSend(s) {
    var steer = s.mode === 'steer';
    return !!(s.text.trim() || okChips(s).length) && !s.off && !s.copying && !s.held && !(steer && s.pause);
  }
  function whyNot(s) {
    if (s.off) return s.agent + ' ' + OFF[s.off].t;
    if (s.copying) return 'Attachments are being copied';
    if (s.held) return 'A Steer is waiting';
    if (s.mode === 'steer' && s.pause) return 'Steer refused: ' + s.agent + ' ' + PAUSE[s.pause].why;
    return 'Write a message or attach something first';
  }

  function html(s) {
    validate(s);
    var steer = s.mode === 'steer', ok = okChips(s), tot = totalMb(ok), m = method(s), who = s.agent + (s.lead ? ' (orchestrator)' : '');
    var locked = s.copying || s.held;
    var h = '<div class="cmp-wrap"><div class="cmp' + (steer ? ' steer' : '') + (s.drag ? ' drag' : '') + (s.off ? ' off' : '') + (locked ? ' locked' : '') + '">';
    if (s.drag) h += '<div class="cmp-drop">↓ Drop to attach to the message for ' + esc(s.agent) + '<span class="faint xs" style="font-weight:400">files and images are copied when you send · a folder is passed as a path</span></div>';
    if (s.chips.length) {
      h += '<div class="cmp-chips">' + s.chips.map(function (c, i) { return chip(c, { i: i, ro: !!locked }); }).join('') +
        '<span class="cmp-total' + (ok.length >= LIM.count || tot > LIM.msgMb * 0.9 ? ' over' : '') + '">' + ok.length + ' of ' + LIM.count + ' · ' + size(tot || 0.001).replace('1 KB', '0 KB') + ' of ' + LIM.msgMb + ' MB</span></div>';
    }
    if (s.copying) {
      h += '<div class="cmp-prog"><span class="qstate delivering">attaching ' + s.copying.done + ' of ' + s.copying.total + '</span>' +
        '<div class="track"><div class="fill" style="width:' + Math.round(100 * s.copying.done / s.copying.total) + '%"></div></div>' +
        '<span class="faint xs">copying into the floor · the message is queued when every copy is finished</span></div>';
    }
    h += '<textarea class="cmp-text" rows="1"' + (locked ? ' readonly' : '') + ' placeholder="' +
      (steer ? 'Steer ' + esc(who) + ' now. Enter sends, Shift+Enter adds a line.'
             : 'Message ' + esc(who) + '. Enter sends, Shift+Enter adds a line; paste an image or drop files to attach.') + '">' + esc(s.text) + '</textarea>';
    var label = steer
      ? '<b>delivers now</b> · ' + (s.busy ? m.t : 'idle, typed at once')
      : '<b>delivers when idle</b>' + (s.off ? '' : s.pause ? ' · queue paused, it waits' : s.busy ? ' · busy, ' + s.queued + ' ahead' : s.queued ? ' · ' + s.queued + ' ahead' : ' · idle, goes in next');
    var can = canSend(s);
    h += '<div class="cmp-bar">' +
      '<button class="cmp-add" data-cmp="add-file" title="Pick files or images (several at once)"' + (locked ? ' disabled' : '') + '>＋ File or image</button>' +
      '<button class="cmp-add" data-cmp="add-folder" title="Pick a folder: passed as a path, not copied"' + (locked ? ' disabled' : '') + '>＋ Folder</button>' +
      '<span class="grow"></span>' +
      '<span class="cmp-label">' + label + '</span>' +
      '<div class="cmp-mode" title="Send waits for idle. Steer is typed now."><button data-cmp="mode-send" class="' + (steer ? '' : 'on') + '">Send</button><button data-cmp="mode-steer" class="' + (steer ? 'on' : '') + '">Steer</button></div>' +
      '<button class="btn primary cmp-send" data-cmp="send"' + (can ? '' : ' disabled title="' + esc(whyNot(s)) + '"') + '>' +
        (s.copying ? 'Attaching…' : s.held ? 'Waiting…' : steer ? '↯ Steer now' : '➤ Send') + '</button>' +
      '</div></div>';

    // notices: one line each, under the box
    if (s.off) {
      h += '<div class="cmp-line"><span class="t"><b>Cannot send:</b> ' + esc(s.agent) + ' ' + OFF[s.off].t + '.</span><button class="btn sm">' + OFF[s.off].act + '</button><span class="faint xs">Your draft is kept.</span></div>';
    } else if (s.pause && steer) {
      var p = PAUSE[s.pause];
      h += '<div class="cmp-line refused"><span class="t"><b>Steer refused:</b> ' + esc(s.agent) + ' ' + p.why + '.</span>' +
        (p.href ? '<a class="btn sm" href="' + p.href + '">' + p.act + '</a>' : '<button class="btn sm" data-cmp="' + p.cmd + '">' + p.act + '</button>') +
        '<button class="btn sm" data-cmp="mode-send">Use Send instead</button></div>';
    } else if (s.pause) {
      h += '<div class="cmp-line"><span>' + esc(s.agent) + ' ' + PAUSE[s.pause].why + '. A Send waits in the queue until it resumes.</span></div>';
    }
    if (s.held === 'permission') {
      h += '<div class="cmp-line held"><span class="t"><b>Steer waiting:</b> permission prompt on screen · 12 s of 60 s. It is typed when the prompt is answered.</span><button class="btn sm" data-cmp="cancel-steer">Cancel Steer</button></div>';
    } else if (s.held === 'typing') {
      h += '<div class="cmp-line held"><span class="t"><b>Steer waiting:</b> you typed in this terminal less than 2 s ago.</span><button class="btn sm" data-cmp="cancel-steer">Cancel Steer</button></div>';
    }
    if (s.failed) {
      h += '<div class="cmp-line failed"><span class="t"><b>Steer failed:</b> not typed within 60 s (the permission prompt stayed on screen). Nothing was sent; the text is back in the box. The queue keeps running.</span>' +
        '<button class="btn sm" data-cmp="retry-steer">Retry Steer</button><button class="btn sm" data-cmp="to-send">Send when idle instead</button></div>';
    }
    if (s.copyFailed) {
      h += '<div class="cmp-line failed"><span class="t"><b>Not queued:</b> could not copy invoice-spec-v3.pdf (open in another program). The partial copies were removed.</span><button class="btn sm" data-cmp="retry-copy">Try again</button></div>';
    }
    if (s.sent) h += '<div class="cmp-line ok"><span class="t">' + s.sent + '</span></div>';
    return h + '</div>';
  }

  function fit(root) {
    (root || document).querySelectorAll('.cmp-text').forEach(function (ta) {
      ta.style.height = 'auto';
      ta.style.height = Math.min(ta.scrollHeight, 124) + 'px'; // 6 lines, then it scrolls
    });
  }

  var PICKS = ['file', 'image', 'log', 'big', 'video'];
  function mount(el, s, o) {
    el._cmp = { s: s, o: o || {} };
    function cur() { return el._cmp; }
    function draw(focus) {
      var c = cur();
      el.innerHTML = html(c.s);
      fit(el);
      if (focus) { var ta = el.querySelector('.cmp-text'); ta.focus(); ta.setSelectionRange(ta.value.length, ta.value.length); }
      if (c.o.onChange) c.o.onChange(c.s);
    }
    function finish(item) {
      var c = cur(), s = c.s, steer = item.mode === 'steer', m = method(s);
      s.copying = null;
      if (!steer) s.queued = (s.queued || 0) + 1;
      s.sent = steer
        ? '<b>Steered</b> · ' + (s.busy ? m.done : 'typed at once, ahead of the queue') + '. The switch is back on Send.'
        : '<b>Queued</b> as item ' + s.queued + ' · delivers when ' + esc(s.agent) + ' is idle. <a href="agent-detail.html#queue">Queue tab</a>';
      s.text = ''; s.chips = []; s.mode = 'send'; // after a Steer the switch goes back to Send
      if (c.o.onSend) c.o.onSend(item);
      draw(true);
    }
    function send() {
      var c = cur(), s = c.s;
      if (!canSend(s)) return;
      var list = okChips(s);
      var item = { mode: s.mode, text: s.text.trim(), chips: list, method: s.mode === 'steer' ? (s.busy ? method(s).m : 'idle') : null };
      var files = list.filter(function (x) { return x.kind !== 'folder'; }).length;
      s.sent = null; s.failed = false; s.copyFailed = false;
      s.chips = list; // refused chips are dropped, never sent
      if (!files) return finish(item);
      s.copying = { done: 0, total: files }; draw();
      var t = setInterval(function () {
        if (cur().s !== s) { clearInterval(t); s.copying = null; return; }
        s.copying.done++;
        if (s.copying.done >= files) { clearInterval(t); finish(item); } else draw();
      }, 450);
    }
    function add(c) { var s = cur().s; s.chips.push(copy(c)); s.sent = null; draw(true); }

    if (!el._cmpBound) {
      el._cmpBound = true;
      el.addEventListener('input', function (e) {
        if (!e.target.classList.contains('cmp-text')) return;
        var c = cur(); c.s.text = e.target.value; fit(el);
        var b = el.querySelector('.cmp-send'); b.disabled = !canSend(c.s);
        var okl = el.querySelector('.cmp-line.ok'); if (okl) { okl.remove(); c.s.sent = null; }
        if (c.o.onChange) c.o.onChange(c.s);
      });
      el.addEventListener('keydown', function (e) {
        if (e.target.classList.contains('cmp-text') && e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); send(); }
      });
      el.addEventListener('click', function (e) {
        var b = e.target.closest('[data-cmp]'); if (!b) return;
        var s = cur().s, a = b.dataset.cmp;
        if (a === 'mode-send') { s.mode = 'send'; draw(true); }
        else if (a === 'mode-steer') { s.mode = 'steer'; s.sent = null; draw(true); }
        else if (a === 'add-file') { var k = PICKS[s.picks++ % PICKS.length]; add(SAMPLES[k]); }
        else if (a === 'add-folder') add(SAMPLES.folder);
        else if (a === 'rm') { s.chips.splice(+b.dataset.i, 1); draw(true); }
        else if (a === 'send') send();
        else if (a === 'cancel-steer') { s.held = null; draw(true); }
        else if (a === 'retry-steer') { s.failed = false; s.mode = 'steer'; send(); }
        else if (a === 'to-send') { s.failed = false; s.mode = 'send'; send(); }
        else if (a === 'retry-copy') { s.copyFailed = false; send(); }
        else if (a === 'resume') { s.pause = null; draw(true); }
      });
      // drag: the box is outlined while something is dragged over it
      el.addEventListener('dragover', function (e) { e.preventDefault(); var s = cur().s; if (!s.drag && !s.copying && !s.held) { s.drag = true; draw(); } });
      el.addEventListener('dragleave', function (e) { if (el.contains(e.relatedTarget)) return; var s = cur().s; if (s.drag) { s.drag = false; draw(); } });
      el.addEventListener('drop', function (e) {
        e.preventDefault(); var s = cur().s; s.drag = false;
        var fl = e.dataTransfer && e.dataTransfer.files;
        if (fl && fl.length) for (var i = 0; i < fl.length; i++) s.chips.push({ kind: /^image\//.test(fl[i].type) ? 'image' : 'file', name: fl[i].name, mb: fl[i].size / 1048576, src: fl[i].name });
        else s.chips.push(copy(SAMPLES.file));
        draw(true);
      });
      // paste: an image on the clipboard becomes pasted-<time>.png
      el.addEventListener('paste', function (e) {
        var its = (e.clipboardData && e.clipboardData.items) || [];
        for (var i = 0; i < its.length; i++) if (/^image\//.test(its[i].type)) {
          var f = its[i].getAsFile(), d = new Date(), p = function (n) { return (n < 10 ? '0' : '') + n; };
          e.preventDefault();
          return add({ kind: 'image', name: 'pasted-' + p(d.getHours()) + p(d.getMinutes()) + p(d.getSeconds()) + '.png', mb: f ? f.size / 1048576 : 0.3, src: null, color: '#6b5aa6' });
        }
      });
    }
    draw();
    return { draw: draw, send: send, focus: function () { draw(true); } };
  }

  window.amComposer = { html: html, mount: mount, state: state, chip: chip, rowChips: rowChips, promptText: promptText, fit: fit, size: size,
    validate: validate, SAMPLES: SAMPLES, LIM: LIM, PAUSE: PAUSE, OFF: OFF, METHOD: METHOD, copy: copy };
})();
