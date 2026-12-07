// M10 mockup-only data and builders (meeting recorder, voice input). Not a spec for Iced code.
// Load after mock.js and mock-tabs.js. Everything hangs off window.amMeet:
//   amMeet.MEETINGS / SEGS / PROPS / SOURCES    invented sample data (project "invoice-service")
//   amMeet.recbar(o)      the red recording bar            amMeet.lvl(label, pct, o)  one level meter
//   amMeet.dialog(o)      the start dialog                 amMeet.confirm(kind)       delete and close questions
//   amMeet.statePanel(m)  the panel of one meeting state   amMeet.summary(m) / transcript(m) / notes(m)
//   amMeet.voice(o)       a composer with the microphone button in one state
//   amMeet.tabRec(id, t)  puts the recording mark on a folder tab (mock-tabs.js stays unchanged)
(function () {
  function esc(s) { return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;'); }
  function two(n) { return (n < 10 ? '0' : '') + n; }
  function clock(s) { s = Math.floor(s); return two(Math.floor(s / 3600)) + ':' + two(Math.floor(s / 60) % 60) + ':' + two(s % 60); }
  function mmss(s) { s = Math.floor(s); return Math.floor(s / 60) + ':' + two(s % 60); }
  function dur(s) { var h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60; return h ? h + ' h ' + two(m) + ' min' : m + ' min'; }

  // ---------- sample data ----------
  var MEETINGS = [
    { id: 'weekly', date: '2026-11-16', time: '10:00', title: 'Weekly sync', secs: 3611, mode: 'video', state: 'done', notes: 'done', cards: [1, 3], source: 'Window: Meet · Weekly sync (chrome.exe)', gb: 1.6 },
    { id: 'vendor', date: '2026-11-14', time: '14:30', title: 'Vendor call: payment gateway', secs: 2527, mode: 'audio', state: 'done', notes: 'off', cards: null, source: '', gb: 0.16 },
    { id: 'sprint', date: '2026-11-13', time: '09:15', title: 'Sprint planning', secs: 5500, mode: 'video', state: 'failed', failedStep: 'notes', notes: 'failed', cards: null, source: 'Display 1 (2560 × 1440)', gb: 2.3 },
    { id: 'design', date: '2026-11-12', time: '16:02', title: 'Design review', secs: 1635, mode: 'video', state: 'interrupted', cutAt: '16:29', notes: 'none', cards: null, source: 'Window: Figma · invoice screens (Figma.exe)', gb: 0.7 },
    { id: 'standup', date: '2026-11-11', time: '09:00', title: 'Standup', secs: 723, mode: 'audio', state: 'done', notes: 'done', cards: [0, 0], source: '', gb: 0, deleted: true }
  ];
  // t = seconds from the start; lang is shown only when it changes
  var SEGS = [
    { t: 4, who: 'others', lang: 'id', text: 'Oke, kita mulai ya. Agenda hari ini: status export invoice ke PDF, terus bug pembulatan pajak.' },
    { t: 15, who: 'you', lang: 'id', text: 'Siap. Untuk export PDF, API-nya sudah selesai kemarin, tinggal bagian UI.' },
    { t: 27, who: 'others', lang: 'en', text: 'Great. Is INV-13 merged, or is it still in review?' },
    { t: 33, who: 'you', lang: 'en', text: 'Still in review. The reviewer agent flagged one rounding case, I will check it today.' },
    { t: 62, who: 'others', lang: 'id', text: 'Soal pembulatan, klien minta dibulatkan per baris, bukan per total invoice.' },
    { t: 75, who: 'you', lang: 'id', text: 'Berarti kita ubah di tax module, per line item. Itu perlu test case baru juga.' },
    { t: 88, who: 'you', lang: 'id', text: 'Saya minta agent api-dev kerjakan, deadline-nya hari Rabu.' },
    { t: 101, who: 'others', lang: 'en', text: 'Wednesday works. One more thing: the PDF export timed out twice on the staging server last night.' },
    { muted: [730, 842] },
    { t: 848, who: 'you', lang: 'en', text: 'Sorry, I was on mute. The timeout is the renderer, not our code. A retry would cover it.' },
    { t: 861, who: 'others', lang: 'id', text: 'Setuju, tambahkan retry. Tapi maksimal tiga kali ya, jangan sampai looping.' },
    { t: 1120, who: 'others', lang: 'en', text: 'Do we support invoices with two currencies yet? The vendor asked about it.' },
    { t: 1131, who: 'you', lang: 'en', text: 'Not yet. Nobody has decided who owns that, so it is an open question.' },
    { t: 1885, who: 'others', lang: 'id', text: 'Oke, itu saja dari saya. Terima kasih semuanya.' }
  ];
  var PROPS = [
    { title: 'Round tax per line item, not per invoice total', detail: 'The client wants each line rounded, then summed. Change the tax module and add test cases for the new rule.', assignee: 'api-dev', priority: 'high', at: '00:01:02', card: 'INV-21' },
    { title: 'Retry the PDF export when the renderer times out', detail: 'Two timeouts on staging last night. Retry at most three times, then show the error.', assignee: 'api-dev', priority: 'medium', at: '00:14:21', card: null },
    { title: 'Decide who owns invoices with two currencies', detail: 'The vendor asked. No owner yet; write down what is needed before any build work.', assignee: '', priority: 'low', at: '00:18:40', card: null }
  ];
  var SOURCES = {
    displays: [{ name: 'Display 1', d: '2560 × 1440 · main', last: true }, { name: 'Display 2', d: '1920 × 1080' }],
    windows: [{ name: 'Meet · Weekly sync', d: 'chrome.exe' }, { name: 'Zoom Meeting', d: 'Zoom.exe' }, { name: 'invoice-service · Visual Studio Code', d: 'Code.exe' }, { name: 'Slides · Q4 roadmap', d: 'POWERPNT.EXE' }]
  };
  var SUMMARY = ['PDF export of invoices: the API part is finished, the screen part is left. INV-13 is still in review because of one rounding case.',
    'The client wants tax rounded per line, not per invoice total. This changes the tax module and needs new tests.',
    'The PDF export timed out twice on staging. The cause is the renderer; a retry (three times at most) was agreed.',
    'Invoices with two currencies are not supported and nobody owns the topic yet.'];
  var DECISIONS = ['Tax is rounded per line item, then summed.', 'The PDF export retries at most three times when the renderer times out.'];
  var ACTIONS = [['You', 'Check the rounding case the reviewer agent flagged on INV-13', 'today'], ['api-dev (agent)', 'Change the tax module to per-line rounding', 'Wednesday 18 Nov'], ['Others', 'Send the staging logs of the two timeouts', 'no date said']];

  // ---------- small parts ----------
  function lvl(label, pct, o) {
    o = o || {};
    return '<span class="mt-lvl' + (o.wide ? ' wide' : '') + (o.off ? ' off' : '') + '"' + (o.id ? ' data-lvl="' + o.id + '"' : '') + '>' + (label ? esc(label) : '') +
      '<span class="track"><span class="fill' + (pct > 85 ? ' hot' : '') + '" style="width:' + pct + '%;display:block"></span></span>' + (o.note ? '<span class="faint">' + o.note + '</span>' : '') + '</span>';
  }
  function st(m) {
    var t = { recording: 'recording', finishing: 'saving', transcribing: 'transcribing', 'writing-notes': 'writing notes', done: 'done', interrupted: 'interrupted' }[m.state] ||
      'failed · ' + ({ record: 'recording', transcribe: 'transcript', notes: 'notes' }[m.failedStep]);
    return '<span class="mt-st ' + m.state + '">' + t + '</span>';
  }

  // ---------- recording bar ----------
  // o: title, mode, source, secs, you, others, muted, hint (nomic | nosys | video | disk | device | max), elsewhere (name of the tab that records)
  var HINTS = {
    nomic: ['warn', 'no sound from the microphone for 30 s'], nosys: ['warn', 'no sound from the PC for 30 s'],
    video: ['warn', 'video stopped: the window was closed · sound still recording'], disk: ['bad', 'disk almost full: 640 MB left · stops at 300 MB'],
    device: ['warn', 'headset unplugged · now using Microphone Array'], max: ['warn', 'stops by itself in 10 min (4 hour limit)']
  };
  function recbar(o) {
    var h = '<div class="mt-recbar" data-recbar><span class="mt-recdot" data-recdot></span><span class="mt-reclabel">REC</span>' +
      '<span class="mt-rectitle">' + esc(o.title) + '</span>' +
      '<span class="muted mt-recsrc">' + (o.mode === 'video' ? 'video + audio · ' + esc(o.source || 'Display 1') : 'audio only') + '</span>' +
      (o.elsewhere ? '<span class="tag">in tab ' + esc(o.elsewhere) + '</span>' : '') +
      '<span class="mt-time" data-rectime>' + clock(o.secs || 0) + '</span>' +
      lvl('You', o.muted ? 0 : (o.you == null ? 46 : o.you), { id: 'you', off: o.muted, note: o.muted ? 'muted' : '' }) + lvl('Others', o.others == null ? 62 : o.others, { id: 'others' }) +
      '<span class="grow"></span>';
    if (o.hint) h += '<span class="mt-rhint ' + (HINTS[o.hint][0] === 'bad' ? 'bad' : '') + '">' + (HINTS[o.hint][0] === 'bad' ? '!' : '▲') + ' ' + HINTS[o.hint][1] + '</span>';
    if (o.elsewhere) h += '<button class="btn sm" data-rec="goto">Go to the meeting</button>';
    h += '<button class="btn sm' + (o.muted ? ' mt-muted' : '') + '" data-rec="mute" title="Writes silence on your track; marked in the transcript">' + (o.muted ? 'Microphone muted · Unmute' : 'Mute microphone') + '</button>' +
      '<button class="btn sm mt-stop" data-rec="stop" title="Stop and save, then transcribe">■ Stop</button></div>';
    return h;
  }

  // ---------- start dialog ----------
  // o: title, mode (video | audio), src (index into the list), notes (bool), first (first-use notice),
  //    variant: null | low | nospace | nomic | busy | nomodel
  function srcList(sel) {
    var i = 0, h = '<div class="mt-src"><div class="grp"><span class="grow">Whole screen</span></div>';
    SOURCES.displays.forEach(function (d) { h += '<div class="it' + (i === sel ? ' on' : '') + '" data-src="' + i++ + '"><span class="thumb"></span><span class="nm">' + d.name + '</span><span class="faint xs">' + d.d + '</span>' + (d.last ? '<span class="grow"></span><span class="tag">last used</span>' : '') + '</div>'; });
    h += '<div class="grp"><span class="grow">One app window</span></div>';
    SOURCES.windows.forEach(function (w) { h += '<div class="it' + (i === sel ? ' on' : '') + '" data-src="' + i++ + '"><span class="thumb win"></span><span class="nm">' + esc(w.name) + '</span><span class="faint xs mono">' + w.d + '</span></div>'; });
    return h + '</div>';
  }
  function srcName(i) { var d = SOURCES.displays, w = SOURCES.windows; return i < d.length ? d[i].name : 'Window: ' + w[i - d.length].name; }
  function dialog(o) {
    o = o || {}; var v = o.variant, video = o.mode !== 'audio', notes = o.notes !== false, src = o.src == null ? 0 : o.src;
    var refuse = v === 'nospace' || v === 'nomic' || v === 'busy';
    var h = '<div class="dialog mt-dialog"><div class="dialog-head"><h2>Start recording</h2><span class="grow"></span><span class="faint small">saved in <span class="mono">invoice-service\\meetings\\</span></span></div><div class="dialog-body">';
    if (o.first) h += '<div class="callout info"><span>ⓘ</span><div class="col gap-1"><b>Tell the others that you are recording</b><span>The app records your screen, the sound of this PC and your microphone. In many places the people in a meeting must be told, or must agree, before they are recorded. A red bar stays on screen for as long as a recording runs.</span><span class="faint">Shown once. You can read it again under Recording and speech.</span></div></div>';
    if (v === 'busy') h += '<div class="callout danger"><span>!</span><div><b>Another recording is running.</b> The tab <b>mobile-app</b> is recording "Release check" (00:21:07). Only one recording can run at a time: there is one microphone and one graphics card. Stop it first.</div></div>';
    h += '<div class="field"><label>Title</label><input class="input" data-dlg="title" value="' + esc(o.title == null ? 'Weekly sync' : o.title) + '" placeholder="meeting"><span class="hint">Folder: <span class="mono" data-dlg="folder">meetings\\2026-11-16_10-00_weekly-sync\\</span></span></div>';
    h += '<div class="field"><label>What to record</label><div class="radio-row">' +
      '<div class="radio-card' + (video ? ' checked' : '') + '" data-dlg="mode-video"><div class="t"><span class="radio"></span>Video + audio</div><div class="d">The screen or one app window, the sound of this PC and your microphone.</div></div>' +
      '<div class="radio-card' + (video ? '' : ' checked') + '" data-dlg="mode-audio"><div class="t"><span class="radio"></span>Audio only</div><div class="d">The sound of this PC and your microphone. The screen is never captured.</div></div></div></div>';
    if (video) h += '<div class="field"><div class="row"><label class="label grow">Which screen or app</label><button class="btn ghost sm" data-dlg="refresh">↻ Refresh the list</button></div>' + srcList(src) +
      '<span class="hint">15 pictures per second, same size as the source. A window that is closed ends the video; the sound keeps recording.</span></div>';
    h += '<div class="field"><label>When to show the result</label><div class="radio-row">' +
      '<div class="radio-card checked"><div class="t"><span class="radio"></span>After finished</div><div class="d">Transcript and summary when the recording stops.</div></div>' +
      '<div class="radio-card disabled"><div class="t"><span class="radio"></span>Realtime<span class="tag ms">milestone 11</span></div><div class="d">Live transcript and suggestions during the meeting. Not available yet.</div></div></div></div>';
    h += '<div class="mt-checkrow"><span class="check' + (notes ? ' on' : '') + '" data-dlg="notes">' + (notes ? '✓' : '') + '</span><div class="col gap-1"><b>Write notes with an agent</b>' +
      '<span class="small muted">A temp agent reads the transcript and writes the summary, decisions, action items and proposed cards. <b style="color:var(--text)">The transcript text is sent to that agent\'s provider (Claude Code, Anthropic). The sound and the video never leave this PC.</b> Without the tick, everything stays on this PC and you get the transcript only.</span></div></div>';
    h += '<div class="field"><div class="row"><label class="label grow">Sound</label><a class="small" href="media-settings.html#sound">Change devices</a></div><div class="mt-dev">';
    if (v === 'nomic') h += '<span class="k">Microphone (You)</span><span class="v bad">No microphone found</span><span class="faint xs">plug one in, then ↻</span>';
    else h += '<span class="k">Microphone (You)</span><span class="v">Headset Microphone (Jabra Evolve2 65)</span>' + lvl('', 38, { id: 'dyou' });
    h += '<span class="k">Sound of this PC (Others)</span><span class="v">Headset Earphone (Jabra Evolve2 65)</span>' + lvl('', 55, { id: 'dothers' }) + '</div>' +
      '<span class="hint">Both devices were opened as a test. Use headphones: with speakers your microphone also hears the others, and their words can show up twice.</span></div>';
    var est = video ? '1.4 GB' : '0.23 GB';
    if (v === 'low') h += '<div class="callout warn"><span>▲</span><div><b>Little space left.</b> About ' + est + ' per hour <span class="faint">(estimate)</span> · 2.1 GB free on D: · room for about 1 h 30 min. The recording stops by itself when less than 300 MB is left.</div></div>';
    else if (v === 'nospace') h += '<div class="callout danger"><span>!</span><div><b>Not enough space to start.</b> 410 MB free on D:. At least 500 MB is needed. Free some space or delete an old recording.</div></div>';
    else h += '<div class="mt-space"><span>About <b>' + est + '</b> per hour <span class="faint">(estimate)</span></span><span>·</span><span><b>212 GB</b> free on D:</span><span>·</span><span>stops by itself after 4 hours</span></div>';
    if (v === 'nomodel') h += '<div class="callout warn"><span>▲</span><div class="grow"><b>The speech model is not downloaded yet.</b> You can record now; the transcript is made when the download is finished (large-v3-turbo, 1.5 GB, one time).</div><a class="btn sm" href="media-settings.html#speech">Download…</a></div>';
    h += '</div><div class="dialog-foot"><span class="faint small">' + (refuse ? 'Start is not possible: see the red box above.' : 'Speech model: large-v3-turbo' + (v === 'nomodel' ? ' · not downloaded' : ' · on this PC')) + '</span><span class="grow"></span>' +
      '<button class="btn" data-dismiss>Cancel</button><button class="btn primary mt-stop" data-dlg="start"' + (refuse ? ' disabled' : '') + '>● Start recording</button></div></div>';
    return h;
  }

  // ---------- delete and close questions ----------
  function confirm(kind, m) {
    var t = esc((m && m.title) || 'Weekly sync'), head, body, foot;
    if (kind === 'delete') {
      head = 'Delete "' + t + '"'; body = '<div class="col gap-2">' +
        '<div class="radio-card checked" data-del="rec"><div class="t"><span class="radio"></span>Delete the recording, keep the notes</div><div class="d">Removes audio.wav and the video pieces (1.6 GB). The transcript and the notes stay. "Transcribe again" is no longer possible.</div></div>' +
        '<div class="radio-card" data-del="all"><div class="t"><span class="radio"></span>Delete everything</div><div class="d">Removes the whole meeting folder: recording, transcript and notes. Cards already created stay on the board.</div></div></div>';
      foot = '<button class="btn" data-dismiss>Cancel</button><button class="btn danger" data-del="next">Continue…</button>';
    } else if (kind === 'delete2') {
      head = 'Delete everything of "' + t + '"?'; body = '<div class="callout danger"><span>!</span><div>The folder <span class="mono">meetings\\2026-11-16_10-00_weekly-sync\\</span> is removed with all 11 files (1.6 GB). <b>This cannot be undone.</b></div></div>';
      foot = '<button class="btn" data-dismiss>Keep it</button><button class="btn danger" data-dismiss>Delete everything</button>';
    } else if (kind === 'delete2rec') {
      head = 'Delete the recording of "' + t + '"?'; body = '<div class="callout warn"><span>▲</span><div>audio.wav and 7 video pieces are removed (1.6 GB). transcript.md and notes.md stay. <b>This cannot be undone.</b></div></div>';
      foot = '<button class="btn" data-dismiss>Keep it</button><button class="btn danger" data-dismiss>Delete the recording</button>';
    } else {
      var app = kind === 'close-app';
      head = app ? 'Close Agent Monitor while recording?' : 'Close the tab while recording?';
      body = '<div class="callout danger"><span class="mt-recdot"></span><div><b>"' + t + '" is recording (00:12:41).</b> ' + (app ? 'Closing the app' : 'Closing this tab') + ' stops the recording and saves it. ' +
        (app ? 'The transcript is made the next time you start the app.' : 'The transcript is made when you open this folder again.') + '</div></div>' +
        (app ? '' : '<span class="small muted">3 agents are running in this tab. They are stopped as usual when the tab closes.</span>');
      foot = '<button class="btn" data-dismiss>Keep recording</button><button class="btn danger" data-dismiss>Stop, save and close</button>';
    }
    return '<div class="dialog"><div class="dialog-head"><h2>' + head + '</h2></div><div class="dialog-body">' + body + '</div><div class="dialog-foot"><span class="grow"></span>' + foot + '</div></div>';
  }

  // ---------- one meeting: steps and the state panel ----------
  // m.state: recording | finishing | transcribing | writing-notes | done | failed | interrupted
  // extras: pct, left, wait ('model' | 'paused'), failedStep, notes ('off')
  function steps(m) {
    var order = ['recording', 'finishing', 'transcribing', 'writing-notes', 'done'], at = order.indexOf(m.state), names = ['Record', 'Save', 'Transcribe', 'Write notes'];
    if (m.state === 'failed') at = { record: 0, transcribe: 2, notes: 3 }[m.failedStep];
    if (m.state === 'interrupted') at = 0;
    return '<div class="mt-steps">' + names.map(function (n, i) {
      var c = i < at ? 'ok' : i === at ? (m.state === 'failed' ? 'fail' : m.state === 'interrupted' ? 'warn' : 'run') : '';
      if (i === 3 && m.notes === 'off') c = 'skip';
      return (i ? '<span class="sep"></span>' : '') + '<span class="mt-stepi ' + c + '"><span class="n">' + (c === 'ok' ? '✓' : c === 'fail' ? '!' : i + 1) + '</span>' + n + '</span>';
    }).join('') + '</div>';
  }
  function prog(pct, text) { return '<div class="mt-prog"><span class="pct" data-pct>' + pct + ' %</span><div class="track"><div class="fill" data-fill style="width:' + pct + '%"></div></div><span class="muted" data-left>' + text + '</span></div>'; }
  function statePanel(m) {
    var h = '', s = m.state, cls = s;
    if (s === 'recording') {
      h = '<h3>Recording…</h3><span class="mt-kept">The sound is written to disk every 2 seconds, the video in pieces of 10 minutes. Stop with the red bar at the top, from any screen.</span>' +
        '<div class="acts"><button class="btn mt-stop" data-rec="stop">■ Stop</button><button class="btn" data-rec="mute">Mute microphone</button><span class="faint small">No pause in this version: muting writes silence on your track.</span></div>';
    } else if (s === 'finishing') {
      h = '<h3>Saving the recording</h3><span class="mt-kept">Closing the files and finishing the last video piece. This takes a few seconds.</span>';
    } else if (s === 'transcribing' && m.wait === 'model') {
      h = '<h3>Waiting for the speech model</h3>' + prog(41, 'downloading large-v3-turbo · 620 MB of 1.5 GB · about 4 min left') +
        '<span class="mt-kept">The recording is saved. Transcription starts by itself when the download is finished.</span><div class="acts"><a class="btn" href="media-settings.html#speech">Open the download</a></div>';
    } else if (s === 'transcribing') {
      h = '<h3>Transcribing on this PC</h3>' + prog(m.pct == null ? 38 : m.pct, m.left || 'about 6 min left (estimate) · large-v3-turbo on NVIDIA RTX 4060') +
        '<span class="mt-kept">Nothing is sent anywhere. You can keep using the app; another recording cannot start until this is finished.</span>' +
        '<div class="acts"><button class="btn" data-step="stop-tr">Stop transcribing</button><span class="faint small">Stopping throws away what was transcribed so far. The recording is kept.</span></div>';
    } else if (s === 'writing-notes' && m.wait === 'paused') {
      h = '<h3>Notes are waiting</h3><div class="callout warn"><span>▲</span><div>This floor is paused by its daily token budget, so the notes agent has not started. It starts when the floor resumes.</div><a class="btn sm" href="guardrails.html">Open Guardrails</a></div>' +
        '<span class="mt-kept">The transcript is ready: see the Transcript tab.</span>';
    } else if (s === 'writing-notes') {
      h = '<h3>Writing notes</h3><span class="mt-kept"><span class="tag temp">temp</span> <b>Meeting notes</b> is reading the transcript (9 420 words) and the board · running for 1 min 12 s · stops by itself after 20 min.</span>' +
        '<div class="acts"><a class="btn" href="agent-detail.html">▣ Watch its terminal</a><span class="faint small">It may read the board but cannot change it. Cards are only created when you click.</span></div>';
    } else if (s === 'failed' && m.failedStep === 'record') {
      h = '<h3>The recording stopped early</h3><div class="callout danger"><span>!</span><div><b>Reason:</b> the disk had less than 300 MB left at 00:47:12. The files were closed properly and can be played.</div></div>' +
        '<span class="mt-kept">Kept: audio.wav (47 min), 4 video pieces.</span><div class="acts"><button class="btn primary" data-step="transcribe">Transcribe what was recorded</button><button class="btn" data-open>Open folder</button></div>';
    } else if (s === 'failed' && m.failedStep === 'transcribe') {
      h = '<h3>The transcript could not be made</h3><div class="callout danger"><span>!</span><div><b>Reason:</b> the graphics card ran out of memory at 62 %. Nothing of the recording is lost.</div></div>' +
        '<span class="mt-kept">Kept: the whole recording. Tip: try the smaller model, or switch off "Use the graphics card".</span>' +
        '<div class="acts"><button class="btn primary" data-step="transcribe">Transcribe again</button><span class="small muted">with</span><select class="select" style="width:auto"><option>large-v3-turbo (same)</option><option>large-v3-turbo-q5_0 (smaller)</option><option>large-v3 (most exact, slower)</option></select></div>';
    } else if (s === 'failed') {
      h = '<h3>The notes could not be written</h3><div class="callout danger"><span>!</span><div><b>Reason:</b> the notes agent did not report done within 20 minutes and was stopped. <span class="faint">(Other reason you may see: "notes.md is missing the section Action items".)</span></div></div>' +
        '<span class="mt-kept">Kept: the recording and the transcript. A new temp agent is started when you try again.</span><div class="acts"><button class="btn primary" data-step="notes">Write notes again</button><a class="btn" href="event-log.html">Open the event log</a></div>';
    } else if (s === 'interrupted') {
      h = '<h3>This recording was cut off at ' + (m.cutAt || '16:29') + '</h3><span class="mt-kept">The app was closed or crashed while recording. The sound can be repaired (at most the last 2 seconds are missing). Finished video pieces are kept; the last piece is lost.</span>' +
        '<div class="acts"><button class="btn primary" data-step="repair">Repair and transcribe</button><button class="btn" data-open>Open folder</button><button class="btn danger" data-del-open>Delete…</button></div>';
    } else if (m.notes === 'off') {
      h = '<h3>Done · transcript only</h3><span class="mt-kept">Notes were switched off for this meeting, so nothing left this PC.</span>'; cls = 'done';
    } else { h = ''; }
    return '<div class="mt-state ' + cls + '">' + steps(m) + h + '</div>';
  }

  // ---------- summary, transcript, notes ----------
  function propRow(p, i) {
    return '<div class="mt-prop' + (p.card ? ' created' : '') + '"><div class="body"><span class="ttl">' + esc(p.title) + '</span><span class="dt">' + esc(p.detail) + '</span>' +
      '<span class="meta">' + (p.assignee ? '<span>for <b class="mono">' + p.assignee + '</b></span>' : '<span>no assignee</span>') + '<span class="prio ' + { high: 'p1', medium: 'p2', low: 'p3' }[p.priority] + '">● ' + p.priority + '</span><span>said at <a href="#" data-jump="' + p.at + '" class="mono">' + p.at + '</a></span></span></div>' +
      (p.card ? '<span class="col" style="align-items:flex-end;gap:2px"><a class="mt-key" href="board.html">' + p.card + ' ↗</a><span class="mt-st done">card created</span></span>'
              : '<button class="btn sm primary" data-create="' + i + '" title="Creates one To do card on the board. Nothing is created without this click.">＋ Create card</button>') + '</div>';
  }
  function props(list) { return '<div class="mt-props">' + list.map(propRow).join('') + '</div>'; }
  function files(m) {
    var del = m.deleted;
    return '<div class="mt-files"><button class="btn sm" data-open>Open folder</button><button class="btn sm"' + (m.notes === 'done' ? '' : ' disabled') + '>Open notes</button><button class="btn sm">Open transcript</button>' +
      '<button class="btn sm"' + (del ? ' disabled title="The recording was deleted"' : '') + '>▶ Play recording</button></div>';
  }
  function facts(m) {
    return '<dl class="mt-facts"><dt>Length</dt><dd>' + dur(m.secs) + '</dd><dt>Recorded</dt><dd>' + (m.deleted ? '<span class="faint">recording deleted · notes kept</span>' : m.mode === 'video' ? 'video + audio · ' + esc(m.source) : 'audio only') + '</dd>' +
      '<dt>Speech model</dt><dd>large-v3-turbo · graphics card · took 5 min 12 s</dd><dt>Language</dt><dd>Auto: Indonesian or English</dd>' +
      '<dt>Folder</dt><dd class="mono xs" style="word-break:break-all">meetings\\' + m.date + '_' + m.time.replace(':', '-') + '_' + m.title.toLowerCase().replace(/[^a-z0-9]+/g, '-').slice(0, 40) + '\\</dd>' +
      (m.deleted ? '' : '<dt>Size</dt><dd>' + m.gb + ' GB</dd>') + '</dl>';
  }
  function summary(m, list) {
    list = list || PROPS;
    if (m.notes !== 'done') {
      return '<div class="mt-sum"><div class="panel"><div class="panel-head"><h3>Start of the transcript</h3><span class="grow"></span><span class="faint xs">no notes for this meeting</span></div><div class="panel-body">' +
        SEGS.slice(0, 4).map(function (s) { return '<div class="mt-first"><b class="mt-who ' + s.who + '">' + (s.who === 'you' ? 'You' : 'Others') + '</b> ' + esc(s.text) + '</div>'; }).join('') +
        '<div class="row"><button class="btn primary" data-step="notes">Write notes</button><span class="small muted">Starts a temp agent. The transcript text is sent to its provider (Claude Code, Anthropic).</span></div></div></div>' +
        '<div class="panel"><div class="panel-head"><h3>This meeting</h3></div><div class="panel-body">' + facts(m) + files(m) + '</div></div></div>';
    }
    return '<div class="mt-sum"><div class="panel"><div class="panel-head"><h3>Summary</h3><span class="grow"></span><span class="faint xs">from notes.md · written by the temp "Meeting notes"</span></div><div class="panel-body md">' +
      '<ul>' + SUMMARY.map(function (x) { return '<li>' + x + '</li>'; }).join('') + '</ul><h3>Decisions</h3><ul>' + DECISIONS.map(function (x) { return '<li>' + x + '</li>'; }).join('') + '</ul>' +
      '<h3>Action items</h3><ul>' + ACTIONS.map(function (a) { return '<li><b>' + a[0] + ':</b> ' + a[1] + ' <span class="faint">· ' + a[2] + '</span></li>'; }).join('') + '</ul></div></div>' +
      '<div class="col gap-4"><div class="panel"><div class="panel-head"><h3>Proposed cards</h3><span class="grow"></span><span class="faint xs">' + list.filter(function (p) { return p.card; }).length + ' of ' + list.length + ' created</span></div>' +
      '<div class="panel-body">' + props(list) + '<span class="hint">The agent only proposes. A card exists after your click.</span></div></div>' +
      '<div class="panel"><div class="panel-head"><h3>This meeting</h3></div><div class="panel-body">' + facts(m) + files(m) + '</div></div></div></div>';
  }
  function transcript(m, n) {
    var last = null, lastWho = null, h = '<div class="panel"><div class="mt-trhead"><span class="mt-legend"><i style="background:var(--accent)"></i><b>You</b> = your microphone</span>' +
      '<span class="mt-legend"><i style="background:var(--kind-temp)"></i><b>Others</b> = the sound of this PC</span><span class="mt-lang" style="padding:0 4px">id</span><span class="faint xs">language, shown when it changes</span><span class="grow"></span>' +
      '<span class="faint xs" title="Dropped by the clean-up rules: 9 silent pieces, 3 repeated lines, 2 echo doubles">1 482 lines · 14 dropped ⓘ</span></div>';
    SEGS.slice(0, n || SEGS.length).forEach(function (s) {
      if (s.muted) { h += '<div class="mt-mutedline">microphone muted ' + clock(s.muted[0]) + ' to ' + clock(s.muted[1]) + '</div>'; lastWho = null; return; }
      h += '<div class="mt-seg' + (s.who !== lastWho ? ' par' : '') + '" data-t="' + clock(s.t) + '"><span class="t">' + clock(s.t) + '</span><span class="mt-who ' + s.who + '">' + (s.who !== lastWho ? (s.who === 'you' ? 'You' : 'Others') : '') + '</span>' +
        (s.lang !== last ? '<span class="mt-lang">' + s.lang + '</span>' : '<span></span>') + '<span>' + esc(s.text) + '</span></div>';
      last = s.lang; lastWho = s.who;
    });
    return h + '<div class="mt-more"><button class="btn sm">Load 200 more lines</button><span>showing 200 of 1 482</span></div></div>';
  }
  function notes(m, list) {
    list = list || PROPS; var made = list.filter(function (p) { return p.card; });
    return '<div class="panel"><div class="panel-head"><h3 class="mono">notes.md</h3><span class="faint xs">read only here · written by the temp "Meeting notes", then only the app adds "Cards created"</span><span class="grow"></span><button class="btn sm">Open in editor ↗</button></div>' +
      '<div class="panel-body md"><h1>' + esc(m.title) + '</h1><p class="muted">' + m.date + ' ' + m.time + ' · ' + dur(m.secs) + ' · speakers: You, Others</p>' +
      '<h2>Summary</h2><ul>' + SUMMARY.map(function (x) { return '<li>' + x + '</li>'; }).join('') + '</ul>' +
      '<h2>Decisions</h2><ul>' + DECISIONS.map(function (x) { return '<li>' + x + '</li>'; }).join('') + '</ul>' +
      '<h2>Action items</h2><ul>' + ACTIONS.map(function (a) { return '<li><b>' + a[0] + ':</b> ' + a[1] + ' (' + a[2] + ')</li>'; }).join('') + '</ul>' +
      '<h2>Proposed cards</h2>' + props(list) +
      '<h2>Links to cards and work</h2><ul><li><a href="board.html" class="mono">INV-13</a> PDF export: still in review, one rounding case open.</li><li><a href="board.html" class="mono">INV-9</a> Tax module: will change with the per-line rounding.</li></ul>' +
      '<h2>Open questions</h2><ul><li>Who owns invoices with two currencies?</li></ul>' +
      '<h2>Cards created</h2>' + (made.length ? '<ul>' + made.map(function (p) { return '<li><a href="board.html" class="mono">' + p.card + '</a>: ' + esc(p.title) + '</li>'; }).join('') + '</ul>' : '<p class="faint">None</p>') + '</div></div>';
  }

  // ---------- voice input in the composer ----------
  // o.v: idle | held | loading | busy | text | nothing | failed | nomodel | meeting ; o.secs, o.level, o.text, o.agent, o.chat
  var SAID = 'Tolong cek kenapa export PDF timeout di staging, and add a retry, three times at most.';
  function voice(o) {
    o = o || {}; var v = o.v || 'idle', who = o.agent || 'api-dev', text = o.text || '', chip = '', mic, hint = '', line = '';
    if (v === 'idle') mic = '<button class="mt-mic" data-voice title="Hold to talk (or hold Ctrl+Alt+Space). Click once to start, again to stop.">◉ Voice</button>', hint = '<span class="kbd">Ctrl+Alt+Space</span>';
    else if (v === 'held') mic = '<button class="mt-mic rec" data-voice>● ' + mmss(o.secs == null ? 7 : o.secs) + '</button>' + lvl('', o.level == null ? 58 : o.level, { id: 'voice' }), hint = '<span class="mt-voicehint">release to finish · <span class="kbd">Esc</span> cancels</span>';
    else if (v === 'loading') mic = '<button class="mt-mic busy">◌ loading the speech model…</button>', hint = '<span class="mt-voicehint">first use after 10 idle minutes, a few seconds</span>';
    else if (v === 'busy') mic = '<button class="mt-mic busy">◌ transcribing ' + mmss(o.secs == null ? 7 : o.secs) + '…</button>', hint = '<span class="mt-voicehint">on this PC</span>';
    else if (v === 'nomodel') mic = '<a class="mt-mic need" href="media-settings.html#speech" title="Voice input needs the speech model (1.5 GB, one time)">◉ download the speech model</a>';
    else if (v === 'meeting') mic = '<button class="mt-mic off" title="The microphone is in use by the recording">◉ Voice</button>', hint = '<span class="mt-voicehint">off: recording a meeting</span>';
    else mic = '<button class="mt-mic" data-voice>◉ Voice</button>', hint = '<span class="kbd">Ctrl+Alt+Space</span>';
    if (v === 'text') {
      text = text || SAID;
      chip = '<div class="cmp-chips"><span class="cmp-chip audio" title="audio · kept for you with the message · not passed to the agent"><span class="kd">WAV</span><span class="nm">voice ' + mmss(o.secs == null ? 7 : o.secs) + '</span><span class="sz">220 KB</span><button class="cmp-x" data-voice-rm title="Remove the sound file; the text stays">✕</button></span>' +
        '<span class="cmp-total">1 of 10 · kept for you, the agent gets the text</span></div>';
      line = '<div class="cmp-line ok"><span class="t">Text added from 0:0' + (o.secs == null ? 7 : o.secs) + ' of speech (Indonesian, English). Check it, then send. Nothing is sent by itself.</span></div>';
    }
    if (v === 'nothing') line = '<div class="cmp-line"><span class="t"><b>Nothing heard.</b> No speech was found in 0:03. No text was added and no file was kept.</span></div>';
    if (v === 'failed') line = '<div class="cmp-line failed"><span class="t"><b>Voice input failed:</b> the microphone "Headset Microphone (Jabra Evolve2 65)" could not be opened.</span><a class="btn sm" href="media-settings.html#sound">Choose a microphone</a></div>';
    return '<div class="cmp-wrap"><div class="cmp' + (v === 'held' ? ' voice' : '') + '">' + chip +
      '<textarea class="cmp-text" rows="' + (text.length > 70 ? 2 : 1) + '" placeholder="' + (v === 'held' ? 'Listening… speak now.' : (o.chat ? 'Write to the floor.' : 'Message ' + who + '.') + ' Enter sends, Shift+Enter adds a line; hold Ctrl+Alt+Space to talk.') + '">' + esc(text) + '</textarea>' +
      '<div class="cmp-bar"><button class="cmp-add"' + (v === 'held' ? ' disabled' : '') + '>＋ File or image</button><button class="cmp-add"' + (v === 'held' ? ' disabled' : '') + '>＋ Folder</button>' + mic + hint + '<span class="grow"></span>' +
      '<span class="cmp-label"><b>delivers when idle</b> · busy, 3 ahead</span>' +
      (o.chat ? '' : '<div class="cmp-mode"><button class="on">Send</button><button>Steer</button></div>') +
      '<button class="btn primary cmp-send"' + (text && v !== 'held' && v !== 'busy' ? '' : ' disabled') + '>➤ Send</button></div></div>' + line + '</div>';
  }

  // ---------- recording mark on a folder tab ----------
  var recTab = null;
  function paintTab() {
    var bar = document.getElementById('foldertabs'); if (!bar) return;
    var old = bar.querySelector('.tb.rec');
    if (!recTab) { if (old) old.remove(); return; }
    var tab = bar.querySelector('.ftab[data-id="' + recTab.id + '"]'); if (!tab) return;
    if (old && old.parentElement === tab) { if (old.textContent !== recTab.text) old.textContent = recTab.text; return; }
    if (old) old.remove();
    var b = document.createElement('span'); b.className = 'tb rec'; b.title = 'Recording a meeting in this tab'; b.textContent = recTab.text;
    tab.insertBefore(b, tab.querySelector('.fname').nextSibling);
  }
  function tabRec(id, text) {
    recTab = text ? { id: id, text: text } : null; paintTab();
    var bar = document.getElementById('foldertabs');
    if (bar && !bar.__mt) { bar.__mt = true; new MutationObserver(paintTab).observe(bar, { childList: true }); }
  }

  // ---------- sidebar of the milestone 10 pages; active: 'meetings' | 'media' | null; rec = a recording runs ----------
  function sidebar(active, rec) {
    function it(href, glyph, name, key, extra) { return '<a class="nav-item' + (active === key ? ' active' : '') + '" href="' + href + '"><span class="glyph">' + glyph + '</span><span class="grow">' + name + '</span>' + (extra || '') + '</a>'; }
    return '<div class="nav-label">Floor</div>' + it('floor.html', '▦', 'Agents', 'a', '<span class="faint xs">7</span>') + it('chat.html', '✉', 'Chat', 'c', '<span class="faint xs">3</span>') +
      it('board.html', '☰', 'Board', 'b', '<span class="faint xs">12</span>') + it('plan-board.html', '¶', 'Plan', 'p') + it('ask-me.html', '?', 'Ask me', 'q', '<span class="tb ask">? 4</span>') +
      it('meetings.html', '◉', 'Meetings', 'meetings', rec ? '<span class="tb rec" title="A recording is running">● rec</span>' : '<span class="faint xs">5</span>') +
      '<div class="nav-label">Control</div>' + it('guardrails.html', '⛨', 'Guardrails', 'g') + it('fleet.html', '◎', 'Fleet status', 'f') + it('event-log.html', '≡', 'Event log', 'e') +
      it('automations.html', '⏱', 'Automations', 'au') + it('connections.html', '⇄', 'Connections', 'co') +
      '<div class="nav-label">Settings</div>' + it('providers.html', '⚙', 'Providers', 's') + it('media-settings.html', '♪', 'Recording and speech', 'media') +
      '<div class="sidebar-foot">All states: <a href="meetings-states.html">meetings-states.html</a></div>';
  }

  window.amMeet = { sidebar: sidebar, MEETINGS: MEETINGS, SEGS: SEGS, PROPS: PROPS, SOURCES: SOURCES, SAID: SAID, esc: esc, clock: clock, mmss: mmss, dur: dur, lvl: lvl, st: st,
    recbar: recbar, dialog: dialog, srcName: srcName, confirm: confirm, steps: steps, statePanel: statePanel, props: props, summary: summary, transcript: transcript, notes: notes,
    voice: voice, tabRec: tabRec };
})();
