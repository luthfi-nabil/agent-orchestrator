// Milestone 11 (meeting assist, Realtime) sample data and shared builders.
// Load after mock.js, mock-tabs.js and mock-meetings.js. Everything hangs off window.amAssist.
// Nothing here shows tokens, cost or a count of turns (plan-m11.md, F19.6b).
(function () {
  var M = window.amMeet, esc = M.esc, clock = M.clock;

  // ---------- sample data: the "Weekly sync" meeting of invoice-service, 12 minutes in ----------
  var AIS = [
    { id: 'orc', name: 'Claude Code · Fable 5.2', who: 'Anthropic (Claude Code)', def: true },
    { id: 'son', name: 'Claude Code · Sonnet 5.5', who: 'Anthropic (Claude Code)' },
    { id: 'agy', name: 'Antigravity · Claude Sonnet 4.6', who: 'Google (Antigravity)' },
    { id: 'gem', name: 'Gemini CLI · Gemini Pro', who: 'Google (Gemini CLI)' },
    { id: 'none', name: 'None: live transcript only', who: '' }
  ];
  var LIVE = [
    { t: 724, who: 'others', lang: 'id', text: 'Lanjut ke rilis minggu depan. Kita masih harus cek halaman login dulu, kan?' },
    { t: 733, who: 'you', lang: 'en', text: 'I think login is finished, let me confirm.' },
    { t: 741, who: 'others', lang: 'en', text: 'And who is working on the PDF export screen right now?' },
    { t: 752, who: 'you', lang: 'en', text: 'One of the agents picked it up this morning.' },
    { t: 764, who: 'others', lang: 'id', text: 'Oke. Pembulatan pajak per baris bisa ikut rilis Jumat?' },
    { t: 772, who: 'you', lang: 'id', text: 'Sebentar, saya cek dulu statusnya.' },
    { t: 786, who: 'others', lang: 'en', text: 'Also the PDF export timed out twice on staging last night. Can somebody send the logs?' },
    { t: 797, who: 'you', lang: 'en', text: 'Yes, I will make sure they get sent today.' }
  ];
  var SUGS = [
    { id: 's1', t: 741, kind: 'info', text: 'INV-12 (login page) is already done: api-dev finished it on 14 Nov. No need to check it.', cards: ['INV-12'], agents: ['api-dev'], quote: 'Kita masih harus cek halaman login dulu, kan?' },
    { id: 's2', t: 759, kind: 'info', text: 'INV-13 (PDF export screen) is with ui-dev, active now. It went to review this morning.', cards: ['INV-13'], agents: ['ui-dev'], quote: 'who is working on the PDF export screen' },
    { id: 's3', t: 781, kind: 'warn', text: 'INV-21 (pembulatan pajak per baris) masih blocked: menunggu jawaban Anda di Ask me. Belum bisa rilis Jumat.', cards: ['INV-21'], agents: [], quote: 'Pembulatan pajak per baris bisa ikut rilis Jumat?' },
    { id: 's4', t: 783, kind: 'suggest', text: 'Ask whether the client also wants per-line rounding on credit notes. INV-21 does not say.', cards: ['INV-21'], agents: [], quote: '' },
    { id: 's5', t: 806, kind: 'action', text: 'Send the staging logs of the two PDF export timeouts to api-dev today (you said you would).', cards: [], agents: ['api-dev'], quote: 'I will make sure they get sent today' }
  ];
  var ANSWER = { id: 's6', t: 818, kind: 'answer', text: 'Yes. INV-12 (login page) is in Done since 14 Nov; the Tester passed it the same day.', cards: ['INV-12'], agents: [], quote: 'you asked: is the login page done?' };
  var TOPICS = ['Opening the meeting; agenda not clear yet.', 'Planning next week\'s release; checking which cards are still open.', 'Can tax rounding (INV-21) ship on Friday? It is blocked.', 'Follow-ups: staging logs for the PDF export timeouts.'];

  // ---------- suggestion rows ----------
  var KINDS = { info: ['i', 'From the floor'], suggest: ['→', 'Say or ask'], warn: ['▲', 'Does not match'], action: ['✓', 'Follow-up'], answer: ['?', 'Answer'] };
  function cardLinks(text, cards) {
    var h = esc(text);
    (cards || []).forEach(function (k) { h = h.split(k).join('<a class="as-card" href="board.html" title="Open this card">' + k + '</a>'); });
    return h;
  }
  // o.overlay = the compact row of the overlay window
  function sug(s, o) {
    o = o || {}; var k = KINDS[s.kind] || KINDS.info, kc = KINDS[s.kind] ? s.kind : 'info';
    if (o.overlay) return '<div class="as-ovrow k-' + kc + (s.pinned ? ' pinned' : '') + '" data-sug="' + s.id + '"><span class="as-kind k-' + kc + '" title="' + k[1] + '">' + k[0] + '</span>' +
      '<span class="tx">' + cardLinks(s.text, s.cards) + '</span><span class="ac"><button data-sa="pin" title="Pin: keep it for the summary">' + (s.pinned ? '★' : '☆') + '</button><button data-sa="dismiss" title="Dismiss">✕</button></span></div>';
    return '<div class="as-sug' + (s.pinned ? ' pinned' : '') + '" data-sug="' + s.id + '"><div class="hd"><span class="as-kind k-' + kc + '">' + k[0] + '</span><b class="kn k-' + kc + '">' + k[1] + '</b>' +
      '<span class="t">' + clock(s.t) + '</span>' + (s.pinned ? '<span class="as-pin">★ pinned</span>' : '') + '<span class="grow"></span>' +
      '<button class="btn ghost sm" data-sa="pin" title="Keep it for the summary of this meeting">' + (s.pinned ? 'Unpin' : 'Pin') + '</button><button class="btn ghost sm" data-sa="copy">Copy</button><button class="btn ghost sm" data-sa="dismiss">Dismiss</button></div>' +
      '<div class="tx">' + cardLinks(s.text, s.cards) + '</div>' + (s.quote ? '<div class="q">heard: “' + esc(s.quote) + '”</div>' : '') + '</div>';
  }

  // ---------- the state line (plan 2.9) ----------
  var STATES = {
    starting: ['run', '◌', 'Assistant starting', 'It signs in and reads the board, the chat and the agents of this folder.'],
    listening: ['ok', '●', 'Listening', 'Waiting for new speech.'],
    reading: ['run', '◌', 'Assistant is reading', 'It has the new lines. Suggestions follow.'],
    'catching-up': ['run', '↻', 'Assistant is catching up', 'A long meeting: its memory was cleared and it was briefed again. Nothing is shown twice.'],
    paused: ['pause', 'Ⅱ', 'Suggestions paused', 'Nothing is sent to the assistant. The live text goes on.', 'Resume'],
    off: ['off', '○', 'Live transcript only', 'No assistant in this meeting. Nothing leaves this PC.']
  };
  var STALLED = {
    login: ['The assistant is not logged in', 'Claude Code asks for a login. Log in under Providers, then start the assistant again.'],
    brief: ['The assistant did not confirm its brief', 'It started, but there is no proof that it read its instructions.'],
    ended: ['The assistant stopped', 'Its terminal closed by itself.'],
    prompt: ['The assistant is waiting at a permission prompt', 'Answer the prompt in its terminal, or start it again.', 'Open its terminal'],
    silent: ['The assistant stopped answering', 'No answer for 3 minutes.'],
    storm: ['The assistant was stopped by the guardrails', 'Many errors in a row.'],
    limit: ['Claude Code has reached its usage limit', 'It resets at 14:20. No suggestions until then, unless you start the assistant on another AI.', 'Pick another AI…'],
    backup: ['Claude Code has reached its usage limit (resets at 14:20)', 'The backup, Antigravity · Claude Sonnet 4.6, is starting by itself. This happens once.']
  };
  function stateLine(state, reason) {
    if (state === 'stalled') {
      var r = STALLED[reason] || STALLED.silent, soft = reason === 'backup';
      return '<div class="as-state ' + (soft ? 'run' : 'bad') + '" data-state="stalled"><span class="ic">' + (soft ? '◌' : '!') + '</span><div class="tx"><b>' + r[0] + '</b><span>' + r[1] + ' The recording and the live text go on.</span></div>' +
        (r[2] ? '<button class="btn sm" data-as="alt">' + r[2] + '</button>' : '') + (soft ? '' : '<button class="btn sm" data-as="restart">Start again</button>') + '</div>';
    }
    var s = STATES[state] || STATES.listening;
    return '<div class="as-state ' + s[0] + '" data-state="' + state + '"><span class="ic">' + s[1] + '</span><div class="tx"><b>' + s[2] + '</b><span>' + s[3] + '</span></div>' +
      (s[4] ? '<button class="btn sm primary" data-as="resume">' + s[4] + '</button>' : '') + '</div>';
  }

  // ---------- left side: the live text ----------
  // o: lines, behind (seconds), skip ([from, to] seconds), mutedSince (seconds), fresh (number of newest lines to mark)
  function live(o) {
    o = o || {}; var lines = o.lines || [], last = null, lastWho = null;
    var h = '<div class="panel"><div class="mt-trhead"><b>Live text</b><span class="mt-legend"><i style="background:var(--accent)"></i><b>You</b></span>' +
      '<span class="mt-legend"><i style="background:var(--kind-temp)"></i><b>Others</b></span><span class="grow"></span><span class="faint xs">made on this PC · a whole sentence at a time</span></div><div class="as-scroll" data-livescroll>';
    if (!lines.length) h += '<div class="as-none"><b>Nothing said yet</b><span>Lines show here a few seconds after they are said, marked You (your microphone) or Others (the sound of this PC).</span></div>';
    lines.forEach(function (s, i) {
      if (o.skip && s.t > o.skip[1] && (i === 0 || lines[i - 1].t <= o.skip[1])) h += '<div class="as-skip">[' + clock(o.skip[0]) + ' to ' + clock(o.skip[1]) + ' not transcribed live; it is in the final transcript]</div>';
      h += '<div class="mt-seg' + (s.who !== lastWho ? ' par' : '') + (o.fresh && i >= lines.length - o.fresh ? ' as-new' : '') + '"><span class="t">' + clock(s.t) + '</span><span class="mt-who ' + s.who + '">' + (s.who !== lastWho ? (s.who === 'you' ? 'You' : 'Others') : '') + '</span>' +
        (s.lang !== last ? '<span class="mt-lang">' + s.lang + '</span>' : '<span></span>') + '<span>' + esc(s.text) + '</span></div>';
      last = s.lang; lastWho = s.who;
    });
    if (o.mutedSince) h += '<div class="mt-mutedline">microphone muted since ' + clock(o.mutedSince) + ' · your side is not transcribed</div>';
    h += '</div><div class="as-livefoot">' + (o.behind ? '<span class="as-behind">▲ The live text is ' + o.behind + ' seconds behind.</span><span>The speech model is busy; the recording is complete.</span>' :
      '<span>The exact transcript is made again after the meeting and replaces this text.</span>') + '</div></div>';
    return h;
  }

  // ---------- right side: topic, state, suggestions, ask ----------
  // o: ai (index into AIS), state, reason, topic, sugs, asked (a question on its way), paused, detached, locked
  function side(o) {
    o = o || {}; var ai = AIS[o.ai || 0], sugs = o.sugs || [], off = o.state === 'off';
    var h = '<div class="panel"><div class="panel-head"><h3>Suggestions</h3>' + (sugs.length ? '<span class="faint xs">' + sugs.length + '</span>' : '') + '<span class="grow"></span>';
    if (!off) h += (o.state === 'paused' ? '' : '<button class="btn ghost sm" data-as="pause" title="Stops sending the text to the assistant. The live text goes on.">Pause suggestions</button>') +
      '<button class="btn ghost sm" data-as="clear"' + (sugs.length ? '' : ' disabled') + ' title="Dismisses what is shown. Pinned ones stay.">Clear all</button>' +
      (o.detached ? '<button class="btn sm" data-as="attach">Attach back</button>' : '<button class="btn sm" data-as="detach" title="Opens the suggestions in a small window that stays above other apps">Detach ↗</button>');
    h += '</div>';
    if (off) return h + '<div class="as-none"><b>Live transcript only</b><span>This meeting has no assistant, so there are no suggestions. Nothing leaves this PC.</span>' +
      '<span class="faint">You chose this in the start dialog. It cannot be changed while the meeting records.</span></div></div>';
    h += '<div class="as-topic"><span class="k">Now</span><span class="v' + (o.topic ? '' : ' none') + '" data-topic>' + (o.topic ? esc(o.topic) : 'The assistant has not named a topic yet.') + '</span></div>';
    h += stateLine(o.state || 'listening', o.reason);
    if (o.locked) h += '<div class="as-state off"><span class="ic">🔒</span><div class="tx"><b>The suggestions window is locked</b><span>Clicks pass through it to the app below.</span></div><button class="btn sm" data-as="unlock">Unlock</button></div>';
    h += '<div class="as-scroll as-list" data-suglist>' + (sugs.length ? sugs.slice().reverse().map(function (s) { return sug(s); }).join('') :
      '<div class="as-none"><b>No suggestion yet</b><span>The assistant writes one only when it has something useful: a card that is already done, who is on a task, a plan that does not match the board.</span></div>') + '</div>';
    if (o.asked) h += '<div class="as-asked"><span class="faint xs">you asked</span><span class="grow">' + esc(o.asked) + '</span><span class="faint xs">◌ on its way</span></div>';
    h += '<div class="as-ask"><input class="input" data-askbox placeholder="Ask the assistant, e.g. is the login page done?"><button class="btn" data-as="ask">Ask</button></div>' +
      '<div class="as-foot">Assistant: ' + esc(ai.name) + ' · it only suggests: it changes no card and messages no agent.</div></div>';
    return h;
  }
  function panel(o) { return '<div class="as-panel">' + live(o) + side(o) + '</div>'; }

  // ---------- the recording bar of milestone 10 with the chip and Detach ----------
  // o: as amMeet.recbar, plus news (count), detached, locked, noassist
  function recbar(o) {
    var h = M.recbar(o), add = '';
    if (!o.noassist) add += '<a class="as-chip' + (o.news ? '' : ' zero') + '" href="meeting-live.html" data-rec="sugs" title="Opens the meeting\'s page">' + (o.news ? o.news + ' new suggestion' + (o.news === 1 ? '' : 's') : 'no new suggestions') + '</a>';
    if (o.locked) add += '<button class="btn sm" data-rec="unlock" title="The suggestions window lets clicks pass through. Unlock it here.">🔒 Unlock window</button>';
    if (!o.noassist) add += '<button class="btn sm" data-rec="detach">' + (o.detached ? 'Attach back' : 'Detach ↗') + '</button>';
    var i = h.indexOf('<button');
    return h.slice(0, i) + add + h.slice(i);
  }

  // ---------- the overlay window ----------
  // o: secs, topic, sugs (newest first, already cut to the number shown), level (40..100), hidden (bool), locked, solid, liveLine, size ('sm' | 'lg'), ended, cls
  function overlay(o) {
    o = o || {}; var lvl = o.level == null ? 85 : o.level;
    var h = '<div class="as-ov' + (o.locked ? ' locked' : '') + (o.solid ? ' solid' : '') + (o.size ? ' ' + o.size : '') + (o.cls ? ' ' + o.cls : '') + '" style="--ov-a:' + (o.solid ? 1 : lvl / 100) + '" data-ov>';
    h += '<div class="as-ovhead"><span class="dot" data-recdot></span><span class="tm" data-ovtime>' + clock(o.secs == null ? 806 : o.secs) + '</span>' +
      '<span class="hid' + (o.hidden ? ' on' : '') + '" data-ovhid title="' + (o.hidden ? 'Left out of screen sharing and recordings' : 'People you share your whole screen with can see this window') + '">' + (o.hidden ? '⦸ hidden from sharing' : '◉ visible in sharing') + '</span><span class="grow" style="flex:1"></span>';
    if (o.locked) h += '<span class="hid">🔒 locked</span>';
    else if (!o.ended) h += (o.solid ? '' : '<input type="range" min="40" max="100" value="' + lvl + '" data-ovlvl title="See-through level">') + '<button data-ov-a="lock" title="Lock: clicks pass through to the app below">Lock</button><button data-ov-a="attach" title="Close this window; the suggestions stay in the main window">Attach back</button>';
    h += '</div>';
    if (o.ended) return h + '<div class="as-ovmsg"><b style="color:var(--ov-text)">Meeting ended</b><br>The summary is in Agent Monitor. This window closes in 5 seconds.</div></div>';
    h += '<div class="as-ovtopic"><small>Now</small><span data-ovtopic>' + esc(o.topic || TOPICS[1]) + '</span></div>';
    var list = o.sugs || [];
    h += '<div data-ovlist style="display:flex;flex-direction:column;gap:6px">' + (list.length ? list.map(function (s) { return sug(s, { overlay: true }); }).join('') : '<div class="as-ovmsg">No suggestion yet</div>') + '</div>';
    if (o.liveLine) h += '<div class="as-ovlive"><b class="' + (o.liveLine.who === 'you' ? 'you' : '') + '">' + (o.liveLine.who === 'you' ? 'You' : 'Others') + '</b> ' + esc(o.liveLine.text) + '</div>';
    return h + '<span class="as-ovgrip" title="Drag to size"></span></div>';
  }

  // ---------- a picture of a desktop with a slide (reviewer aid) ----------
  // o: dark, short, share (text in the taskbar), inner (html placed over it)
  function desk(o) {
    o = o || {};
    return '<div class="as-desk' + (o.dark ? ' dark' : '') + (o.short ? ' short' : '') + '"' + (o.id ? ' id="' + o.id + '"' : '') + '><div class="as-slide"><h3>Q4 roadmap · invoice-service</h3>' +
      '<ul><li>Invoice export to PDF: release next week</li><li>Tax rounded per line item</li><li>Two currencies: owner to be decided</li></ul><div class="as-bars"><i style="height:40%"></i><i style="height:65%"></i><i style="height:55%"></i><i style="height:90%"></i><i style="height:75%"></i></div></div>' +
      '<div class="as-taskbar"><i></i><i></i><i></i><i></i><span>Slides · Q4 roadmap</span>' + (o.share ? '<span class="share">' + o.share + '</span>' : '') + '</div>' + (o.inner || '') + '</div>';
  }

  // ---------- start dialog of milestone 10 with the Realtime part (the user picks the AI per meeting) ----------
  // o: as amMeet.dialog, plus assist ('after' | 'realtime'), ai (index into AIS), near (the 80 % note), cannot ('nogpu' | 'nomodel' | 'nobuild')
  var CANNOT = {
    nogpu: 'Not available: live text needs the graphics card with the speech model large-v3-turbo, and none was found. With the model "small" it also works on the processor.',
    nomodel: 'Not available: the speech model is not downloaded yet. Download it under Recording and speech.',
    nobuild: 'Not available: this copy of the app was built without recording.'
  };
  function rtField(o) {
    var rt = o.assist === 'realtime' && !o.cannot, ai = AIS[o.ai || 0], none = ai.id === 'none';
    var h = '<label>When to show the result</label><div class="radio-row">' +
      '<div class="radio-card' + (rt ? '' : ' checked') + '" data-dlg="as-after"><div class="t"><span class="radio"></span>After finished</div><div class="d">Transcript and summary when the recording stops.</div></div>' +
      '<div class="radio-card' + (rt ? ' checked' : '') + (o.cannot ? ' disabled' : '') + '" data-dlg="as-rt"><div class="t"><span class="radio"></span>Realtime</div><div class="d">' +
      (o.cannot ? '<span class="as-why">' + CANNOT[o.cannot] + '</span>' : 'Live text and suggestions during the meeting, from the work in this folder. The summary still comes at the end.') + '</div></div></div>';
    if (!rt) return h + (o.cannot ? '' : '<span class="hint">The choice you made last time is proposed again.</span>');
    h += '<div class="as-rt"><div class="row"><label class="label grow">Assistant for this meeting</label><span class="faint xs">default: this folder\'s orchestrator · <a href="media-settings.html#assist">change the default</a></span></div>' +
      '<select class="select" data-dlg="ai">' + AIS.map(function (a, i) { return '<option value="' + i + '"' + (a === ai ? ' selected' : '') + '>' + esc(a.name) + (a.def ? ' (default)' : '') + '</option>'; }).join('') + '</select>';
    if (none) h += '<div class="as-leave local"><span class="ic">✓</span><span><b>Nothing leaves this PC.</b> You get the live text during the meeting and no suggestions. No AI agent is started.</span></div>';
    else h += '<div class="as-leave"><span class="ic">↗</span><span><b>The meeting\'s text is sent to ' + esc(ai.who) + ' for the suggestions,</b> a few sentences at a time. The sound and the video are not sent. ' +
      'The assistant only suggests: it changes no card and messages no agent.</span></div>';
    if (o.near && !none) h += '<div class="callout warn"><span>▲</span><div><b>' + esc(ai.name.split(' · ')[0]) + ' is at 86 % of its 5-hour usage limit</b> (resets at 14:20). A long meeting can use up the rest, and the agents in this folder share that limit. Pick another assistant above, or go on.</div></div>';
    return h + '</div>';
  }
  function dialog(o) {
    o = o || {}; var box = document.createElement('div'); box.innerHTML = M.dialog(o);
    Array.prototype.forEach.call(box.querySelectorAll('.field'), function (f) {
      var l = f.querySelector('label'); if (l && l.textContent === 'When to show the result') f.innerHTML = rtField(o);
    });
    return box.innerHTML;
  }

  // ---------- past meeting: the Suggestions part, and the block in the summary ----------
  function past(list) {
    if (!list.length) return '<div class="as-none"><b>No suggestions</b><span>This meeting ran without an assistant, or the assistant had nothing to say.</span></div>';
    return '<table class="as-past">' + list.map(function (s) {
      var k = KINDS[s.kind];
      return '<tr><td class="t">' + clock(s.t) + '</td><td class="k"><span class="as-kind k-' + s.kind + '">' + k[0] + '</span> <span class="kn k-' + s.kind + ' xs">' + k[1] + '</span></td><td>' + cardLinks(s.text, s.cards) +
        (s.quote ? '<div class="faint xs" style="font-style:italic">heard: “' + esc(s.quote) + '”</div>' : '') + '</td><td class="k">' + (s.pinned ? '<span class="as-pin">★ pinned</span>' : '') + '</td><td class="k"><a href="#" class="small">Show in the transcript</a></td></tr>';
    }).join('') + '</table>';
  }
  function kept(list) {
    var p = list.filter(function (s) { return s.pinned; });
    return '<div class="panel"><div class="panel-head"><h3>Kept from the live suggestions</h3><span class="grow"></span><span class="faint xs">' + p.length + ' pinned</span></div><div class="panel-body">' +
      (p.length ? '<ul class="as-keptlist">' + p.map(function (s) { return '<li>' + cardLinks(s.text, s.cards) + ' <span class="faint xs mono">' + clock(s.t) + '</span></li>'; }).join('') + '</ul>' : '<span class="small muted">You pinned no suggestion in this meeting.</span>') + '</div></div>';
  }

  window.amAssist = { AIS: AIS, LIVE: LIVE, SUGS: SUGS, ANSWER: ANSWER, TOPICS: TOPICS, KINDS: KINDS, STALLED: STALLED, sug: sug, stateLine: stateLine, live: live, side: side, panel: panel,
    recbar: recbar, overlay: overlay, desk: desk, dialog: dialog, rtField: rtField, past: past, kept: kept, cardLinks: cardLinks };
})();
