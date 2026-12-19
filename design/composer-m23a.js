// M23a mockup script (AMN-72): responsive composer (wide/medium/narrow), Chat & Popout parity,
// Cancel button & post-cancel states, and Providers cancel-key editor.
// Mockup-only; not Iced code. Uses theme.rs / styles.css tokens.
(function () {
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;')
      .replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  // Provider metadata matching providers.rs + M23.7 (G4: Claude & agy verified; others untested)
  var PROVIDERS = {
    claude: {
      id: 'claude', name: 'Claude Code', cmd: 'claude', ver: '2.1.352',
      mid: 'join', sendKey: '', steerMark: 'verified · v2.1.352', steerOk: true,
      cancelKey: 'esc', cancelTested: true, cancelMark: 'verified · v2.1.352',
      cancelNote: 'Stops a running turn in < 1 s. Sends no Stop hook; the app tracks cancel itself and checks that the input box is empty.'
    },
    antigravity: {
      id: 'antigravity', name: 'Antigravity', cmd: 'agy', ver: '1.6.0',
      mid: 'join', sendKey: 'alt+m', steerMark: 'verified · v1.6.0', steerOk: true,
      cancelKey: 'esc', cancelTested: true, cancelMark: 'verified · v1.6.0',
      cancelNote: 'Pressed once only. Two Esc at idle open "Rewind Conversation", so the app never sends a second Esc without re-reading the screen.'
    },
    opencode: {
      id: 'opencode', name: 'OpenCode', cmd: 'opencode', ver: '2.1.3',
      mid: 'interrupt', sendKey: '', steerMark: 'unverified · not tried on this PC', steerOk: false,
      cancelKey: '', cancelTested: false, cancelMark: 'untested · Cancel button off',
      cancelNote: 'Screen text says "esc interrupt", not yet verified by key test. Cancel stays disabled in the composer until tested or set.'
    },
    gemini: {
      id: 'gemini', name: 'Gemini CLI', cmd: 'gemini', ver: '0.68.0',
      mid: 'interrupt', sendKey: '', steerMark: 'unverified · not tried on this PC', steerOk: false,
      cancelKey: '', cancelTested: false, cancelMark: 'untested · Cancel button off',
      cancelNote: 'Screen text names Esc, not yet verified by key test. Cancel stays disabled until tested.'
    },
    codex: {
      id: 'codex', name: 'Codex', cmd: 'codex', ver: null,
      mid: 'interrupt', sendKey: '', steerMark: 'unverified · not installed', steerOk: false,
      cancelKey: '', cancelTested: false, cancelMark: 'untested · Cancel button off',
      cancelNote: 'Not installed on this PC. Cancel key is editable; Cancel stays off until tested.'
    },
    cursor: {
      id: 'cursor', name: 'Cursor Agent', cmd: 'cursor-agent', ver: null,
      mid: 'interrupt', sendKey: '', steerMark: 'unverified · not installed', steerOk: false,
      cancelKey: '', cancelTested: false, cancelMark: 'untested · Cancel button off',
      cancelNote: 'Screen text names Esc and Ctrl+C, not yet verified by key test. Cancel stays off until tested.'
    },
    custom: {
      id: 'custom', name: 'Custom command', cmd: '', ver: 'n/a',
      mid: 'interrupt', sendKey: '', steerMark: 'your setting', steerOk: false,
      cancelKey: 'ctrl+c', cancelTested: true, cancelMark: 'custom · user key',
      cancelNote: 'Set the key your CLI expects (for example esc or ctrl+c). Empty turns the Cancel button off.'
    }
  };

  function keyLabel(k) {
    if (!k) return 'none';
    return k.split('+').map(function (p) {
      return p ? p[0].toUpperCase() + p.slice(1) : '';
    }).join('+');
  }

  // Choose Iced layout class by pane width (G14: Fill spacer inside .wrap() fails in Iced 0.14)
  function layoutForWidth(w, isChat) {
    if (isChat) {
      if (w >= 580) return 'w-wide';
      if (w >= 410) return 'w-med';
      return 'w-narrow';
    }
    if (w >= 760) return 'w-wide';
    if (w >= 460) return 'w-med';
    return 'w-narrow';
  }

  function state(patch) {
    var s = {
      agent: 'api-dev',
      provider: 'claude',
      agentState: 'working', // working | idle | sleeping | permission | stopped | archived
      mode: 'send',          // send | steer
      text: '',
      queued: 2,
      voice: true,
      width: 820,
      layoutOverride: null,  // null | 'w-wide' | 'w-med' | 'w-narrow' | 'w-broken'
      pause: null,           // null | 'after-cancel' | 'user' | 'delivery-failed' | 'limit'
      cancelPhase: null,     // null | 'cancelling' | 'cancelled' | 'stuck' | 'leftover'
      cancelledText: 'Fix rounding on mixed-VAT invoices and rerun cargo test.',
      cancelOutcome: 'clean',// clean | stuck | leftover (for live demo)
      sent: null,
      showCancelTip: false,
      showSendTip: false
    };
    for (var k in (patch || {})) s[k] = patch[k];
    return s;
  }

  function cancelInfo(s) {
    var p = PROVIDERS[s.provider] || PROVIDERS.claude;
    if (s.cancelPhase === 'cancelling') {
      return {
        enabled: false, busy: true, label: '■ Cancelling…',
        tip: 'Sent ' + keyLabel(p.cancelKey) + ' once. Waiting for the turn to end (will not press it again).'
      };
    }
    if (!p.cancelTested || !p.cancelKey) {
      return {
        enabled: false, busy: false, label: '■ Cancel',
        tip: 'Cancel is off for ' + p.name + ': cancel key not tested yet. Edit or test it in Providers.'
      };
    }
    if (s.agentState === 'sleeping') {
      return {
        enabled: false, busy: false, label: '■ Cancel',
        tip: 'Cannot cancel while ' + s.agent + ' is sleeping.'
      };
    }
    if (s.agentState === 'idle') {
      return {
        enabled: false, busy: false, label: '■ Cancel',
        tip: 'Nothing to cancel: ' + s.agent + ' is idle.'
      };
    }
    if (s.agentState === 'permission') {
      return {
        enabled: false, busy: false, label: '■ Cancel',
        tip: 'Permission prompt on screen — answer it in the terminal instead.'
      };
    }
    if (s.agentState === 'stopped' || s.agentState === 'archived') {
      return {
        enabled: false, busy: false, label: '■ Cancel',
        tip: 'Cannot cancel: ' + s.agent + ' is ' + s.agentState + '.'
      };
    }
    return {
      enabled: true, busy: false, label: '■ Cancel',
      tip: 'Stop the running turn (sends ' + keyLabel(p.cancelKey) + ' once to ' + s.agent + ').'
    };
  }

  function steerBlocked(s) {
    // G16: after-cancel pause is lifted by user Send or Steer, so it does NOT block Steer!
    if (s.pause === 'user') return 'the queue is paused by you';
    if (s.pause === 'delivery-failed') return 'the queue is paused after a failed delivery';
    if (s.pause === 'limit') return 'the agent is paused by a usage limit';
    return null;
  }

  function isOff(s) {
    return s.agentState === 'stopped' || s.agentState === 'archived';
  }

  function canSend(s) {
    if (isOff(s) || s.cancelPhase === 'cancelling') return false;
    if (!s.text.trim()) return false;
    if (s.mode === 'steer' && steerBlocked(s)) return false;
    return true;
  }

  function effectHtml(s) {
    var p = PROVIDERS[s.provider] || PROVIDERS.claude;
    var steer = s.mode === 'steer';
    var busy = s.agentState === 'working' || s.agentState === 'permission';
    if (steer) {
      var how;
      if (s.agentState === 'sleeping') {
        how = 'sleeping · wakes and delivers as a normal message';
      } else if (!busy) {
        how = s.pause === 'after-cancel'
          ? 'idle, typed at once · resumes queue after cancel'
          : 'idle, typed at once';
      } else if (p.mid === 'join') {
        how = p.sendKey
          ? 'joins the running turn, then ' + keyLabel(p.sendKey)
          : 'joins the running turn';
      } else {
        how = 'interrupts (Esc), then types';
      }
      return '<b>delivers now</b> · ' + esc(how);
    }
    var more = '';
    if (isOff(s)) more = '';
    else if (s.pause === 'after-cancel') more = ' · queue paused after cancel (your Send resumes it)';
    else if (s.pause) more = ' · queue paused, it waits';
    else if (s.agentState === 'sleeping') more = ' · sleeping, wakes on send';
    else if (busy) more = ' · busy, ' + s.queued + ' ahead';
    else if (s.queued > 0) more = ' · ' + s.queued + ' ahead';
    else more = ' · idle, goes in next';
    return '<b>delivers when idle</b>' + esc(more);
  }

  function noticesHtml(s) {
    var p = PROVIDERS[s.provider] || PROVIDERS.claude;
    var k = keyLabel(p.cancelKey || 'esc');
    var h = '';

    if (s.cancelPhase === 'cancelling') {
      h += '<div class="cmp-line held"><span class="t"><b>Cancelling…</b> sent ' + esc(k) + ' once to ' + esc(s.agent) + '; waiting for the turn to end and the input box to clear.</span></div>';
    } else if (s.cancelPhase === 'cancelled') {
      h += '<div class="cmp-line cancel-ok wrap-acts"><span class="t"><b>Turn cancelled.</b> Queue paused after cancel (' + s.queued + ' waiting) — your next Send or Steer resumes it, or press Resume. ' +
        '<span class="quote" title="' + esc(s.cancelledText) + '">"' + esc(s.cancelledText) + '"</span></span>' +
        '<button class="btn sm" data-m23="send-again">Send again</button>' +
        '<button class="btn sm" data-m23="resume">Resume queue</button></div>';
    } else if (s.cancelPhase === 'stuck') {
      h += '<div class="cmp-line failed wrap-acts"><span class="t"><b>Cancel did not end the turn.</b> ' + esc(k) + ' was sent once, but ' + esc(s.agent) + ' is still working. Check the terminal before trying again.</span>' +
        '<button class="btn sm danger" data-m23="cancel">Try cancel again</button></div>';
    } else if (s.cancelPhase === 'leftover') {
      h += '<div class="cmp-line held wrap-acts"><span class="t"><b>Turn cancelled, but text is left in the terminal input box.</b> Queue stays paused until the input box is cleared. ' +
        '<span class="quote" title="' + esc(s.cancelledText) + '">"' + esc(s.cancelledText) + '"</span></span>' +
        '<button class="btn sm" data-m23="send-again">Send again</button>' +
        '<button class="btn sm" data-m23="resume">Resume anyway</button></div>';
    }

    if (isOff(s)) {
      h += '<div class="cmp-line wrap-acts"><span class="t"><b>Cannot send:</b> ' + esc(s.agent) + ' is ' + esc(s.agentState) + '. Your draft is kept.</span>' +
        '<button class="btn sm">' + (s.agentState === 'archived' ? 'Restore' : 'Restart') + '</button></div>';
    } else if (s.mode === 'steer' && steerBlocked(s)) {
      h += '<div class="cmp-line refused wrap-acts"><span class="t"><b>Steer refused:</b> ' + esc(s.agent) + ' · ' + esc(steerBlocked(s)) + '.</span>' +
        '<button class="btn sm" data-m23="resume">Resume queue</button>' +
        '<button class="btn sm" data-m23="mode-send">Use Send instead</button></div>';
    } else if (s.pause && s.pause !== 'after-cancel' && s.mode === 'send') {
      h += '<div class="cmp-line"><span class="t">' + esc(s.agent) + ' queue is paused. A Send waits in the queue until it resumes.</span></div>';
    }

    if (s.sent) {
      h += '<div class="cmp-line ok"><span class="t">' + s.sent + '</span></div>';
    }
    return h;
  }

  function composerHtml(s) {
    var steer = s.mode === 'steer';
    var off = isOff(s);
    var locked = s.cancelPhase === 'cancelling';
    var cls = s.layoutOverride || layoutForWidth(s.width, false);
    var ci = cancelInfo(s);
    var can = canSend(s);
    var sendLabel = steer ? '↯ Steer now' : '➤ Send';
    var sendWhy = off ? 'This agent cannot receive messages now'
      : (steer && steerBlocked(s)) ? 'Steer refused: ' + steerBlocked(s)
      : locked ? 'Waiting for cancel to finish'
      : 'Write a message or attach something first';

    var tools =
      '<button class="cmp-add" data-m23="noop"' + (off || locked ? ' disabled' : '') + '>＋ File or image</button>' +
      '<button class="cmp-add" data-m23="noop"' + (off || locked ? ' disabled' : '') + '>＋ Folder</button>' +
      '<button class="cmp-add" data-m23="noop"' + (off || locked ? ' disabled' : '') + '>↺ History</button>' +
      (s.voice ? '<span class="m23-voice"><button class="mt-mic' + (off || locked ? ' off' : '') + '" type="button">◉ Voice</button><span class="m23-ptt">Alt + Space</span></span>' : '');

    var cancelBtn =
      '<span class="tip-wrap' + (s.showCancelTip ? ' show-tip' : '') + '">' +
      '<button class="m23-cancel' + (ci.busy ? ' busy' : '') + (!ci.enabled && !ci.busy ? ' disabled' : '') + '"' +
      ' type="button" data-m23="cancel"' + (ci.enabled ? '' : ' aria-disabled="true"') + '>' +
      esc(ci.label) + '</button>' +
      '<span class="tip-box">' + esc(ci.tip) + '</span></span>';

    var modeSwitch =
      '<div class="cmp-mode" title="Send waits for idle. Steer is typed now.">' +
      '<button type="button" data-m23="mode-send" class="' + (steer ? '' : 'on') + '"' + (locked ? ' disabled' : '') + '>Send</button>' +
      '<button type="button" data-m23="mode-steer" class="' + (steer ? 'on' : '') + '"' + (locked ? ' disabled' : '') + '>Steer</button>' +
      '</div>';

    var sendBtn =
      '<span class="tip-wrap' + (s.showSendTip && !can ? ' show-tip' : '') + '">' +
      '<button class="btn primary cmp-send m23-send" type="button" data-m23="send"' + (can ? '' : ' disabled') + '>' +
      esc(sendLabel) + '</button>' +
      (!can ? '<span class="tip-box">' + esc(sendWhy) + '</span>' : '') + '</span>';

    var ph = steer
      ? 'Steer ' + s.agent + ' now. Enter sends, Shift+Enter adds a line.'
      : 'Message ' + s.agent + '. Enter sends, Shift+Enter adds a line; paste an image or drop files to attach.';

    return '<div class="cmp-wrap"><div class="cmp' + (steer ? ' steer' : '') + (off ? ' off' : '') + (locked ? ' locked' : '') + '">' +
      '<div class="cmp-grip" title="Drag to resize; double-click to reset"></div>' +
      '<textarea class="cmp-text" rows="1"' + (locked ? ' readonly' : '') + ' placeholder="' + esc(ph) + '">' + esc(s.text) + '</textarea>' +
      '<div class="m23-bar ' + cls + '">' +
        '<div class="m23-tools">' + tools + '</div>' +
        '<div class="m23-controls">' + cancelBtn + modeSwitch + sendBtn + '</div>' +
      '</div>' +
      '<div class="m23-effect">' + effectHtml(s) + '</div>' +
      '</div>' + noticesHtml(s) + '</div>';
  }

  function chatHtml(opts) {
    opts = opts || {};
    var w = opts.width || 820;
    var thread = !!opts.thread;
    var text = opts.text == null ? '' : opts.text;
    var cls = opts.layoutOverride || layoutForWidth(w, true);
    var tools =
      '<button class="cmp-add" type="button">＋ File or image</button>' +
      '<button class="cmp-add" type="button">＋ Folder</button>' +
      '<button class="cmp-add" type="button">↺ History</button>' +
      '<span class="m23-voice"><button class="mt-mic" type="button">◉ Voice</button><span class="m23-ptt">Alt + Space</span></span>';
    var btnText = thread ? '➤ Reply' : '➤ Post';
    var ph = thread
      ? 'Reply in the thread. Enter posts, Shift+Enter adds a line.'
      : 'Write to the orchestrator, or pick agents. Enter posts, Shift+Enter adds a line; paste an image or drop files to attach.';
    return '<div class="cmp-wrap">' +
      (thread ? '' : '<div class="chat-to"><span>To:</span><span class="chat-chip">lead (orchestrator)</span><span class="faint">Click agents to add</span></div>') +
      '<div class="cmp">' +
        '<textarea class="cmp-text" rows="1" placeholder="' + esc(ph) + '">' + esc(text) + '</textarea>' +
        '<div class="m23-bar ' + cls + '">' +
          '<div class="m23-tools">' + tools + '</div>' +
          '<div class="m23-controls"><button class="btn primary m23-send" type="button"' + (text.trim() ? '' : ' disabled') + '>' + btnText + '</button></div>' +
        '</div>' +
        '<div class="m23-effect"><b>delivers when idle</b></div>' +
      '</div></div>';
  }

  function popoutHtml(opts) {
    opts = opts || {};
    var w = opts.width || 780;
    var s = state({ width: w, text: opts.text || 'Run cargo test -p am-app after fixing the layout.', agentState: 'working', queued: 1 });
    return '<div class="popout-win" style="width:' + w + 'px">' +
      '<div class="popout-title"><span>AM</span><b>api-dev — Agent Monitor</b><span class="grow"></span><span class="faint">Popout window · ' + w + ' px</span></div>' +
      '<div class="term-bar">' +
        '<span class="avatar" style="width:20px;height:20px">AD</span><b>api-dev</b>' +
        '<span class="badge state-active"><span class="dot"></span>active</span>' +
        '<span class="faint mono xs ellipsis grow">D:\\Projects\\invoice-service</span>' +
        '<span class="faint xs">' + (w > 500 ? '118×28' : '48×24') + '</span>' +
        '<button class="btn primary sm" type="button">⇲ Dock back</button>' +
      '</div>' +
      '<div class="terminal"><span class="c5">⏺ Bash</span>(cargo test -p am-app)\n  <span class="c8">⎿</span> compiling am-app v0.1.0\n<span class="c3">✻ Working…</span> <span class="c8">(esc to interrupt · 62.4k tokens)</span>\n<span class="c6">&gt;</span> <span class="cursor"></span></div>' +
      '<div class="term-foot"><span class="ellipsis">○ Click the terminal to type into it</span><span class="grow"></span><span>Drag to select · right-click copies</span></div>' +
      composerHtml(s) +
      '</div>';
  }

  function fit(root) {
    (root || document).querySelectorAll('.cmp-text').forEach(function (ta) {
      ta.style.height = 'auto';
      ta.style.height = Math.min(Math.max(ta.scrollHeight, 24), 124) + 'px';
    });
  }

  // ---------- Mount live stage ----------
  function initLive() {
    var host = document.getElementById('live-cmp');
    if (!host) return;
    var live = state({ text: '' });
    var timer = null;

    function renderTerm() {
      var el = document.getElementById('live-term');
      var badge = document.getElementById('live-badge');
      var prov = document.getElementById('live-prov');
      var p = PROVIDERS[live.provider];
      prov.textContent = p.name + ' · ' + (p.ver ? 'v' + p.ver : 'not installed') + ' · cancel: ' + (p.cancelTested && p.cancelKey ? keyLabel(p.cancelKey) : 'off (untested)');

      var html;
      if (live.cancelPhase === 'cancelling') {
        html = '<span class="c5">⏺ Bash</span>(cargo test -p invoice-api)\n  <span class="c8">⎿</span> running 42 tests…\n<span class="c3">✻ Working…</span> <span class="c8">[sending ' + esc(keyLabel(p.cancelKey)) + ' once…]</span>';
      } else if (live.cancelPhase === 'cancelled') {
        html = '<span class="c5">⏺ Bash</span>(cargo test -p invoice-api)\n  <span class="c1">Interrupted</span> <span class="c8">(turn cancelled · logged "interrupted" · not re-queued)</span>\n<span class="c6">&gt;</span> <span class="cursor"></span>';
      } else if (live.cancelPhase === 'leftover') {
        html = '<span class="c5">⏺ Prompt</span>\n  <span class="c1">Interrupted</span> <span class="c8">(Esc arrived 0.6 s after Enter — CLI put prompt text back in input box)</span>\n<span class="c6">&gt;</span> Fix rounding on mixed-VAT invoices<span class="cursor"></span>';
      } else if (live.cancelPhase === 'stuck') {
        html = '<span class="c5">⏺ Bash</span>(cargo test -p invoice-api)\n  <span class="c8">⎿</span> Esc sent once · still running after 10 s (app did not press Esc again)\n<span class="c3">✻ Working…</span> <span class="c8">(42s)</span>';
      } else if (live.agentState === 'sleeping') {
        html = '<span class="c8">Agent sleeping (process stopped · session &amp; queue kept).\nWakes automatically on your next message.</span>';
      } else if (live.agentState === 'stopped') {
        html = '<span class="c8">Process ended. Restart to start it again.</span>';
      } else if (live.agentState === 'permission') {
        html = '<span class="c5">⏺ Bash</span>(cargo sqlx migrate run)\n\n<span class="c3">? Allow</span> Bash(cargo sqlx migrate run)?  <span class="c15">[y]</span> yes  <span class="c15">[a]</span> always  <span class="c15">[n]</span> no\n<span class="c6">&gt;</span> <span class="cursor"></span>';
      } else if (live.agentState === 'idle') {
        html = '<span class="c15">●</span> Done. 42 passed; 0 failed.\n<span class="c6">&gt;</span> <span class="cursor"></span>';
      } else {
        html = '<span class="c5">⏺ Bash</span>(cargo test -p invoice-api)\n  <span class="c8">⎿</span> running 42 tests\n  test totals::rounds_half_even ... <span class="c2">ok</span>\n<span class="c3">✻ Working…</span> <span class="c8">(esc to interrupt · 96.1k tokens)</span>\n<span class="c6">&gt;</span> <span class="cursor"></span>';
      }
      el.innerHTML = html;

      var st = live.agentState === 'sleeping' ? ['state-sleeping', 'sleeping']
        : live.agentState === 'stopped' ? ['state-archived', 'stopped']
        : live.pause ? ['state-paused', 'paused · ' + live.pause.replace('-', ' ')]
        : live.agentState === 'idle' ? ['state-idle', 'idle']
        : ['state-active', 'active'];
      badge.className = 'badge ' + st[0];
      badge.innerHTML = '<span class="dot"></span>' + st[1];
    }

    function syncCtl() {
      document.querySelectorAll('#live-ctl .seg').forEach(function (g) {
        var k = g.dataset.k;
        var val = k === 'width' ? String(live.width) : String(live[k] || '');
        g.querySelectorAll('button').forEach(function (b) {
          b.classList.toggle('on', b.dataset.v === val);
        });
      });
    }

    function draw() {
      var frame = document.getElementById('live-frame');
      frame.style.width = live.width + 'px';
      document.getElementById('live-w-readout').textContent = live.width + ' px · ' + layoutForWidth(live.width, false).replace('w-', '');
      host.innerHTML = composerHtml(live);
      fit(host);
      renderTerm();
      syncCtl();
    }

    function triggerCancel() {
      var ci = cancelInfo(live);
      if (!ci.enabled) return;
      clearTimeout(timer);
      live.sent = null;
      live.cancelPhase = 'cancelling';
      draw();
      timer = setTimeout(function () {
        if (live.cancelOutcome === 'stuck') {
          live.cancelPhase = 'stuck';
          live.agentState = 'working';
        } else if (live.cancelOutcome === 'leftover') {
          live.cancelPhase = 'leftover';
          live.agentState = 'idle';
          live.pause = 'after-cancel';
        } else {
          live.cancelPhase = 'cancelled';
          live.agentState = 'idle';
          live.pause = 'after-cancel';
        }
        draw();
      }, 1100);
    }

    function doSend() {
      if (!canSend(live)) return;
      var lifted = live.pause === 'after-cancel';
      var wasSteer = live.mode === 'steer';
      if (lifted) {
        live.pause = null;
        live.cancelPhase = null;
      }
      if (!wasSteer) live.queued += 1;
      live.sent = (wasSteer ? '<b>Steered</b> · sent now' : '<b>Queued</b> as item ' + live.queued) +
        (lifted ? ' · lifted after-cancel pause.' : '.');
      live.text = '';
      live.mode = 'send';
      live.agentState = 'working';
      draw();
    }

    host.addEventListener('input', function (e) {
      if (!e.target.classList.contains('cmp-text')) return;
      live.text = e.target.value;
      live.sent = null;
      fit(host);
      var btn = host.querySelector('[data-m23="send"]');
      if (btn) btn.disabled = !canSend(live);
    });
    host.addEventListener('keydown', function (e) {
      if (e.target.classList.contains('cmp-text') && e.key === 'Enter' && !e.shiftKey) {
        e.preventDefault(); doSend();
      }
    });
    host.addEventListener('click', function (e) {
      var b = e.target.closest('[data-m23]');
      if (!b) return;
      var act = b.dataset.m23;
      if (act === 'cancel') triggerCancel();
      else if (act === 'send') doSend();
      else if (act === 'mode-send') { live.mode = 'send'; draw(); }
      else if (act === 'mode-steer') { live.mode = 'steer'; draw(); }
      else if (act === 'resume') { live.pause = null; live.cancelPhase = null; live.sent = '<b>Queue resumed</b> · next waiting item will deliver.'; draw(); }
      else if (act === 'send-again') {
        live.text = live.cancelledText;
        live.pause = null;
        live.cancelPhase = null;
        live.sent = '<b>Loaded cancelled message</b> into the box (or send directly to re-queue and resume).';
        draw();
      }
    });

    document.getElementById('live-ctl').addEventListener('click', function (e) {
      var b = e.target.closest('.seg button');
      if (!b) return;
      clearTimeout(timer);
      var k = b.parentElement.dataset.k, v = b.dataset.v;
      if (k === 'width') live.width = parseInt(v, 10);
      else if (k === 'agentState') {
        live.agentState = v;
        if (v !== 'idle') live.cancelPhase = null;
      } else if (k === 'provider') {
        live.provider = v;
      } else if (k === 'mode') {
        live.mode = v;
      } else if (k === 'cancelOutcome') {
        live.cancelOutcome = v;
      } else if (k === 'pause') {
        live.pause = v || null;
        if (v === 'after-cancel') { live.cancelPhase = 'cancelled'; live.agentState = 'idle'; }
        else if (live.cancelPhase === 'cancelled') live.cancelPhase = null;
      }
      live.sent = null;
      draw();
    });

    document.getElementById('live-reset').onclick = function () {
      clearTimeout(timer);
      live = state({ text: '' });
      draw();
    };
    draw();
  }

  // ---------- Interactive width tester (M23.4) ----------
  function initWidthTester() {
    var slider = document.getElementById('w-slider');
    if (!slider) return;
    var kind = 'agent';
    var w = 820;

    function draw() {
      var box = document.getElementById('w-live-pane');
      var readout = document.getElementById('w-readout');
      var lay = layoutForWidth(w, kind === 'chat');
      box.style.width = w + 'px';
      readout.textContent = w + ' px  ·  layout: ' + (lay === 'w-wide' ? 'Wide (1 row, Space::Fill between groups)' : lay === 'w-med' ? 'Medium (tools row 1, controls right-aligned row 2)' : 'Narrow (tools & controls wrap cleanly)');
      if (kind === 'chat') {
        box.innerHTML = '<div class="w-pane-head"><b>Chat composer</b><span>' + w + ' px</span><span class="grow"></span><span class="faint">screens/chat.rs</span></div>' +
          chatHtml({ width: w, text: 'Please check the totals rounding test.' });
      } else if (kind === 'popout') {
        box.innerHTML = popoutHtml({ width: w });
      } else {
        box.innerHTML = '<div class="w-pane-head"><b>Agent composer (Floor / Detail)</b><span>' + w + ' px</span><span class="grow"></span><span class="faint">screens/composer.rs</span></div>' +
          composerHtml(state({ width: w, text: 'Add an index on invoices(customer_id) and rerun tests.' }));
      }
      fit(box);
      document.querySelectorAll('[data-w-preset]').forEach(function (b) {
        b.classList.toggle('on', parseInt(b.dataset.wPreset, 10) === w);
      });
      document.querySelectorAll('[data-w-kind]').forEach(function (b) {
        b.classList.toggle('on', b.dataset.wKind === kind);
      });
    }

    slider.addEventListener('input', function () { w = parseInt(slider.value, 10); draw(); });
    document.querySelectorAll('[data-w-preset]').forEach(function (b) {
      b.onclick = function () { w = parseInt(b.dataset.wPreset, 10); slider.value = w; draw(); };
    });
    document.querySelectorAll('[data-w-kind]').forEach(function (b) {
      b.onclick = function () { kind = b.dataset.wKind; draw(); };
    });
    draw();
  }

  // ---------- Static responsive matrices (Wide / Medium / Narrow) ----------
  function initMatrices() {
    var agentEl = document.getElementById('matrix-agent');
    if (agentEl) {
      agentEl.innerHTML =
        '<div class="w-pane" style="width:820px">' +
          '<div class="w-pane-head"><span class="tag m23-tag-old">BEFORE (broken today)</span><b>Wide · 820 px</b><span>Two shrink groups in .wrap() pack left, leaving dead space on the right</span></div>' +
          composerHtml(state({ width: 820, layoutOverride: 'w-broken', text: 'Add an index on invoices(customer_id) and rerun tests.' })) +
        '</div>' +
        '<div class="w-pane" style="width:820px">' +
          '<div class="w-pane-head"><span class="tag m23-tag-new">M23a</span><b>Wide · 820 px</b><span>Tools flush left, Cancel + Send/Steer flush right on one row, no empty gap</span></div>' +
          composerHtml(state({ width: 820, text: 'Add an index on invoices(customer_id) and rerun tests.' })) +
        '</div>' +
        '<div class="w-grid">' +
          '<div class="w-pane" style="width:540px">' +
            '<div class="w-pane-head"><span class="tag m23-tag-new">M23a</span><b>Medium · 540 px</b><span>Tools full width on row 1; controls flush right on row 2</span></div>' +
            composerHtml(state({ width: 540, text: 'Add an index on invoices(customer_id).' })) +
          '</div>' +
          '<div class="w-pane" style="width:340px">' +
            '<div class="w-pane-head"><span class="tag m23-tag-new">M23a</span><b>Narrow · 340 px</b><span>Wrapped cleanly; nothing clipped or crushed</span></div>' +
            composerHtml(state({ width: 340, text: 'Add an index on invoices(customer_id).' })) +
          '</div>' +
        '</div>';
      fit(agentEl);
    }

    var chatEl = document.getElementById('matrix-chat');
    if (chatEl) {
      chatEl.innerHTML =
        '<div class="w-pane" style="width:820px">' +
          '<div class="w-pane-head"><span class="tag m23-tag-new">M23a</span><b>Chat composer · Wide · 820 px</b><span>Tools flush left, Post flush right on one row</span></div>' +
          chatHtml({ width: 820, text: 'Start with M23a and show the mockups first.' }) +
        '</div>' +
        '<div class="w-grid">' +
          '<div class="w-pane" style="width:540px">' +
            '<div class="w-pane-head"><span class="tag m23-tag-new">M23a</span><b>Chat · Medium · 540 px</b><span>Tools row 1, Post flush right on row 2</span></div>' +
            chatHtml({ width: 540, text: 'Start with M23a.' }) +
          '</div>' +
          '<div class="w-pane" style="width:340px">' +
            '<div class="w-pane-head"><span class="tag m23-tag-new">M23a</span><b>Chat · Narrow · 340 px</b><span>Thread reply · wrapped, Post intact</span></div>' +
            chatHtml({ width: 340, thread: true, text: 'Looks good.' }) +
          '</div>' +
        '</div>';
      fit(chatEl);
    }

    var popEl = document.getElementById('matrix-popout');
    if (popEl) {
      popEl.innerHTML =
        '<div class="w-grid">' +
          popoutHtml({ width: 780 }) +
          popoutHtml({ width: 360, text: 'Check narrow popout.' }) +
        '</div>';
      fit(popEl);
    }
  }

  // ---------- Cancel states gallery (M23.7) ----------
  function initCancelGallery() {
    var g = document.getElementById('cancel-gallery');
    if (!g) return;
    var SHOTS = [
      ['1 · Enabled while agent works', 'Claude Code · Esc verified', {
        agentState: 'working', provider: 'claude', text: '', showCancelTip: true
      }],
      ['2 · Disabled: agent is idle', 'tooltip explains why', {
        agentState: 'idle', provider: 'claude', text: '', queued: 0, showCancelTip: true
      }],
      ['3 · Disabled: agent is sleeping', 'M23c compatible · Cancel stays off', {
        agentState: 'sleeping', provider: 'claude', text: '', queued: 0, showCancelTip: true
      }],
      ['4 · Disabled: provider cancel key untested', 'OpenCode · off until key test passes', {
        agentState: 'working', provider: 'opencode', text: '', showCancelTip: true
      }],
      ['5 · Disabled: permission prompt on screen', 'G4 · never press Esc into a dialog', {
        agentState: 'permission', provider: 'claude', text: '', showCancelTip: true
      }],
      ['6 · Cancelling… (in flight)', 'Esc sent once; button locked against double-Esc', {
        agentState: 'working', provider: 'claude', cancelPhase: 'cancelling', text: ''
      }],
      ['7 · Cancelled · queue paused + Send again', 'Decision 5 default · not re-queued automatically', {
        agentState: 'idle', provider: 'claude', pause: 'after-cancel', cancelPhase: 'cancelled', queued: 2, text: ''
      }],
      ['8 · After cancel · user switches to Steer', 'G16 · user Send or Steer lifts after-cancel pause', {
        agentState: 'idle', provider: 'claude', mode: 'steer', pause: 'after-cancel', cancelPhase: 'cancelled', queued: 2,
        text: 'Try a smaller query instead.'
      }],
      ['9 · Cancel did not end the turn', 'Timeout after 1 Esc · user checks terminal first', {
        agentState: 'working', provider: 'antigravity', cancelPhase: 'stuck', text: ''
      }],
      ['10 · Cancelled, leftover text in input box', 'G4 · queue waits until terminal input is empty', {
        agentState: 'idle', provider: 'claude', pause: 'after-cancel', cancelPhase: 'leftover', queued: 2, text: ''
      }]
    ];
    g.innerHTML = SHOTS.map(function (item) {
      var st = state(item[2]);
      st.width = 560; // medium-wide gallery card
      return '<div class="m23-shot"><div class="cap"><b>' + esc(item[0]) + '</b><span class="grow"></span><span class="faint xs">' + esc(item[1]) + '</span></div>' +
        composerHtml(st) + '</div>';
    }).join('');
    fit(g);
  }

  // ---------- Providers settings Cancel key section ----------
  function initProviders() {
    var listEl = document.getElementById('pv-list');
    var detailEl = document.getElementById('pv-detail');
    if (!listEl || !detailEl) return;
    var keys = ['claude', 'antigravity', 'opencode', 'gemini', 'codex', 'cursor', 'custom'];
    var sel = 'claude';
    var edited = {};

    function draw() {
      listEl.innerHTML = keys.map(function (id) {
        var p = PROVIDERS[id];
        var curKey = edited[id] != null ? edited[id] : p.cancelKey;
        var stCls = p.cancelTested && curKey ? 'ok' : (!p.cancelTested ? 'warn' : 'none');
        var stTxt = p.cancelTested && curKey ? keyLabel(curKey) : (!p.cancelTested ? 'untested · off' : 'off');
        return '<div class="pv-row' + (id === sel ? ' selected' : '') + '" data-pv="' + id + '">' +
          '<b class="grow">' + esc(p.name) + '</b>' +
          '<span class="pstat ' + stCls + '">' + esc(stTxt) + '</span></div>';
      }).join('');

      var p = PROVIDERS[sel];
      var curKey = edited[sel] != null ? edited[sel] : p.cancelKey;
      var dirty = edited[sel] != null && edited[sel] !== p.cancelKey;
      var cancelOk = p.cancelTested && !!curKey;
      var badgeCls = dirty ? 'warn' : (cancelOk ? 'ok' : (p.cancelTested ? 'none' : 'warn'));
      var badgeTxt = dirty ? 'unsaved · changed by you' : p.cancelMark;

      detailEl.innerHTML =
        '<div class="col gap-4">' +
          '<div class="row"><h3>' + esc(p.name) + '</h3>' +
            '<span class="faint mono xs">' + (p.ver ? (p.ver === 'n/a' ? 'custom' : 'v' + p.ver) : 'not installed') + '</span>' +
            '<span class="grow"></span>' +
            (dirty ? '<span class="tag" style="color:var(--warn);border-color:var(--warn)">unsaved changes</span>' : '') +
          '</div>' +
          // Existing Steer subpanel (for placement context)
          '<div class="pv-subpanel">' +
            '<div class="panel-head"><h3 class="grow">During a turn (Steer)</h3><span class="pstat ' + (p.steerOk ? 'ok' : 'warn') + '">' + esc(p.steerMark) + '</span></div>' +
            '<div class="panel-body">' +
              '<div class="row"><div class="seg"><button class="' + (p.mid === 'join' ? 'on' : '') + '" type="button">Join the running turn</button><button class="' + (p.mid !== 'join' ? 'on' : '') + '" type="button">Interrupt first</button></div>' +
              (p.mid === 'join' ? '<span class="faint xs">Key sent after Enter: <span class="mono">' + esc(p.sendKey || 'none') + '</span></span>' : '') + '</div>' +
              '<span class="hint">Existing M6 panel in Launch settings (<span class="mono">screens/providers.rs::steer_panel</span>).</span>' +
            '</div>' +
          '</div>' +
          // NEW M23.7 Cancel key subpanel directly underneath
          '<div class="pv-subpanel" style="border-color:var(--accent)">' +
            '<div class="panel-head"><h3 class="grow">Cancel a running turn <span class="tag m23-tag-new" style="margin-left:6px">NEW · M23a</span></h3><span class="pstat ' + badgeCls + '">' + esc(badgeTxt) + '</span></div>' +
            '<div class="panel-body">' +
              '<div class="field">' +
                '<label>Cancel key</label>' +
                '<div class="pv-key-row">' +
                  '<input class="input mono" id="pv-cancel-in" value="' + esc(curKey) + '" placeholder="none (Cancel button off)">' +
                  '<button class="btn sm" type="button" data-pv-quick="esc">esc</button>' +
                  '<button class="btn sm" type="button" data-pv-quick="ctrl+c">ctrl+c</button>' +
                  '<button class="btn ghost sm" type="button" data-pv-quick="">Clear</button>' +
                '</div>' +
                '<span class="hint">Key sent <b>once</b> when you press Cancel while an agent is working (e.g. <span class="mono">esc</span>, <span class="mono">ctrl+c</span>). Empty disables the Cancel button. Never pressed twice automatically.</span>' +
              '</div>' +
              (!p.cancelTested
                ? '<div class="callout warn"><span>!</span><span><b>Cancel button is off for ' + esc(p.name) + '.</b> ' + esc(p.cancelNote) + '</span></div>'
                : '<div class="callout info"><span>i</span><span>' + esc(p.cancelNote) + '</span></div>') +
              '<div class="row">' +
                '<span class="faint xs grow">Saved in <span class="mono">app.json</span> with the provider (Save button at bottom of Launch).</span>' +
                '<button class="btn sm" type="button" data-pv-act="discard"' + (dirty ? '' : ' disabled') + '>Discard</button>' +
                '<button class="btn primary sm" type="button" data-pv-act="save"' + (dirty ? '' : ' disabled') + '>Save</button>' +
              '</div>' +
            '</div>' +
          '</div>' +
        '</div>';

      var inp = document.getElementById('pv-cancel-in');
      if (inp) {
        inp.addEventListener('input', function () {
          edited[sel] = inp.value;
          // Update dirty badge without losing focus
          var saveBtn = detailEl.querySelector('[data-pv-act="save"]');
          var discBtn = detailEl.querySelector('[data-pv-act="discard"]');
          var isDirty = edited[sel] !== p.cancelKey;
          if (saveBtn) saveBtn.disabled = !isDirty;
          if (discBtn) discBtn.disabled = !isDirty;
        });
      }
    }

    listEl.addEventListener('click', function (e) {
      var r = e.target.closest('[data-pv]');
      if (!r) return;
      sel = r.dataset.pv;
      draw();
    });
    detailEl.addEventListener('click', function (e) {
      var q = e.target.closest('[data-pv-quick]');
      if (q) { edited[sel] = q.dataset.pvQuick; draw(); return; }
      var a = e.target.closest('[data-pv-act]');
      if (!a) return;
      if (a.dataset.pvAct === 'discard') { delete edited[sel]; draw(); }
      else if (a.dataset.pvAct === 'save') {
        PROVIDERS[sel].cancelKey = (edited[sel] || '').trim();
        if (PROVIDERS[sel].cancelKey && sel === 'custom') PROVIDERS[sel].cancelTested = true;
        delete edited[sel];
        draw();
      }
    });
    draw();
  }

  initLive();
  initWidthTester();
  initMatrices();
  initCancelGallery();
  initProviders();
})();
