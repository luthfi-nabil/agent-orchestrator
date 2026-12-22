// M23c Agent Sleep & Wake interactive mockup script (Card AMN-111).
// Mockup-only; lets reviewers click through all Floor, Moved Window, Detail,
// Confirmation Modal, Composer, and Guardrails Sleep states in dark & light themes.
(function () {
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;')
      .replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  function clone(o) { return JSON.parse(JSON.stringify(o)); }

  // ---------- Scenario presets for Section 1 (Floor & Moved Floor Window) ----------
  var FLOOR_SCENARIOS = [
    {
      id: 'active-floor',
      label: '1 · Active floor (lead auto-slept + manual worker)',
      note: 'lead auto-slept after 30m idle (Claude Code, resumable); ui-dev was put to sleep manually (Antigravity); docs-bot is stopping non-blockingly (M23b); temp-7f3a never has a Sleep button. Header "▶ Start all (2)" excludes temps, active, idle, and stopping agents.',
      movedWindow: false,
      activeTab: 'invoice-service',
      selected: 'lead',
      tabs: [
        { id: 'invoice-service', name: 'invoice-service', state: 'work', activeCount: 2, sleepCount: 2 },
        { id: 'billing-web', name: 'billing-web', state: 'bg-sleep', activeCount: 0, sleepCount: 3 },
        { id: 'docs-portal', name: 'docs-portal', state: 'bg-sleep', activeCount: 0, sleepCount: 2 }
      ],
      agents: [
        { id: 'lead', av: 'LD', kind: 'lead', provider: 'Claude Code', model: 'claude-opus-5-5', resumable: true, state: 'sleeping', sleepReason: 'auto', sleepSub: 'asleep 18m', queue: 0, notesWaiting: 2, lastTool: 'SendMessage · 18m ago', ctx: 62 },
        { id: 'api-dev', av: 'AD', kind: 'worker', provider: 'Claude Code', model: 'claude-sonnet-5-5', resumable: true, state: 'active', sleepSub: '', queue: 1, notesWaiting: 0, lastTool: 'Edit invoice.rs · now', ctx: 48, blockReason: 'Cannot sleep api-dev: agent is currently active in a turn.' },
        { id: 'ui-dev', av: 'UD', kind: 'worker', provider: 'Antigravity', model: 'Gemini 4 Hydrogen (High)', resumable: false, state: 'sleeping', sleepReason: 'manual', sleepSub: 'asleep 42m', queue: 0, notesWaiting: 0, lastTool: 'Read theme.rs · 42m ago', ctx: null },
        { id: 'qa', av: 'QA', kind: 'worker', provider: 'Claude Code', model: 'claude-sonnet-5-5', resumable: true, state: 'idle', sleepSub: '', queue: 0, notesWaiting: 0, lastTool: 'Bash cargo test · 4m ago', ctx: 31 },
        { id: 'docs-bot', av: 'DB', kind: 'worker', provider: 'OpenCode', model: 'gemini-4-hydrogen', resumable: false, state: 'stopping', sleepSub: '', queue: 0, notesWaiting: 0, lastTool: 'Write README.md · 1m ago', ctx: null },
        { id: 'temp-7f3a', av: 'T', kind: 'temp', provider: 'Claude Code', model: 'claude-sonnet-5-5', resumable: true, state: 'active', sleepSub: '', queue: 0, notesWaiting: 0, lastTool: 'Edit migration.sql · now', ctx: 24 }
      ]
    },
    {
      id: 'bg-tab-start',
      label: '2 · Background tab at app start (Decision 4)',
      note: 'billing-web restored at app start with keep-background-tabs-asleep ON: 0 CLI processes spawned, Floor::tick() keeps running missions & webhooks, and agents show "☽ sleeping · background tab". Notice the folder tab shows a calm slate-blue "☽ 3" mark (never counted as failed!).',
      movedWindow: false,
      activeTab: 'billing-web',
      selected: 'lead',
      tabs: [
        { id: 'invoice-service', name: 'invoice-service', state: 'work', activeCount: 2, sleepCount: 2 },
        { id: 'billing-web', name: 'billing-web', state: 'bg-sleep', activeCount: 0, sleepCount: 3 },
        { id: 'docs-portal', name: 'docs-portal', state: 'bg-sleep', activeCount: 0, sleepCount: 2 }
      ],
      agents: [
        { id: 'lead', av: 'LD', kind: 'lead', provider: 'Claude Code', model: 'claude-opus-5-5', resumable: true, state: 'sleeping', sleepReason: 'bg', sleepSub: 'background tab', queue: 0, notesWaiting: 1, lastTool: 'Restored asleep · 0 processes', ctx: null },
        { id: 'checkout-dev', av: 'CD', kind: 'worker', provider: 'Claude Code', model: 'claude-sonnet-5-5', resumable: true, state: 'sleeping', sleepReason: 'bg', sleepSub: 'background tab', queue: 0, notesWaiting: 0, lastTool: 'Restored asleep · 0 processes', ctx: null },
        { id: 'stripe-qa', av: 'SQ', kind: 'worker', provider: 'Antigravity', model: 'Gemini 4 Hydrogen (High)', resumable: false, state: 'sleeping', sleepReason: 'bg', sleepSub: 'background tab', queue: 0, notesWaiting: 0, lastTool: 'Restored asleep · 0 processes', ctx: null },
        { id: 'legacy-migrator', av: 'LM', kind: 'worker', provider: 'Claude Code', model: 'claude-sonnet-5-5', resumable: true, state: 'paused', pauseLabel: 'paused · limit', sleepSub: '', queue: 1, notesWaiting: 0, lastTool: 'Paused by usage limit', ctx: null }
      ]
    },
    {
      id: 'moved-window',
      label: '3 · Moved Floor Window (M24b coordination)',
      note: 'Reduced floor window (screens/floor_win.rs) for billing-web: shows per-row ☽ Sleep / ▶ Start, header ▶ Start all (excluding temps & paused), and sleeping terminal placeholder + composer.',
      movedWindow: true,
      activeTab: 'billing-web',
      selected: 'checkout-dev',
      tabs: [],
      agents: [
        { id: 'lead', av: 'LD', kind: 'lead', provider: 'Claude Code', model: 'claude-opus-5-5', resumable: true, state: 'idle', sleepSub: '', queue: 0, notesWaiting: 0, lastTool: 'Read board.md · 2m ago', ctx: 38 },
        { id: 'checkout-dev', av: 'CD', kind: 'worker', provider: 'Claude Code', model: 'claude-sonnet-5-5', resumable: true, state: 'sleeping', sleepReason: 'manual', sleepSub: 'asleep 18m', queue: 0, notesWaiting: 0, lastTool: 'Edit cart.rs · 18m ago', ctx: 51 },
        { id: 'stripe-qa', av: 'SQ', kind: 'worker', provider: 'Antigravity', model: 'Gemini 4 Hydrogen (High)', resumable: false, state: 'sleeping', sleepReason: 'bg', sleepSub: 'background tab', queue: 0, notesWaiting: 0, lastTool: 'Restored asleep', ctx: null },
        { id: 'temp-9c12', av: 'T', kind: 'temp', provider: 'Claude Code', model: 'claude-sonnet-5-5', resumable: true, state: 'active', sleepSub: '', queue: 0, notesWaiting: 0, lastTool: 'Bash pytest · now', ctx: 19 }
      ]
    },
    {
      id: 'selective-wake',
      label: '4 · Selective wake on webhook in background tab',
      note: 'Inbound webhook "Stripe billing alert" arrived in background tab billing-web: Floor::tick() woke ONLY checkout-dev to handle the card while lead and stripe-qa remain asleep (background tab).',
      movedWindow: false,
      activeTab: 'billing-web',
      selected: 'checkout-dev',
      tabs: [
        { id: 'invoice-service', name: 'invoice-service', state: 'work', activeCount: 2, sleepCount: 2 },
        { id: 'billing-web', name: 'billing-web', state: 'work', activeCount: 1, sleepCount: 2 },
        { id: 'docs-portal', name: 'docs-portal', state: 'bg-sleep', activeCount: 0, sleepCount: 2 }
      ],
      agents: [
        { id: 'lead', av: 'LD', kind: 'lead', provider: 'Claude Code', model: 'claude-opus-5-5', resumable: true, state: 'sleeping', sleepReason: 'bg', sleepSub: 'background tab', queue: 0, notesWaiting: 1, lastTool: 'Still asleep · app note batched', ctx: null },
        { id: 'checkout-dev', av: 'CD', kind: 'worker', provider: 'Claude Code', model: 'claude-sonnet-5-5', resumable: true, state: 'active', sleepSub: '', queue: 0, notesWaiting: 0, lastTool: 'Woke on webhook · Edit webhook.rs', ctx: 44 },
        { id: 'stripe-qa', av: 'SQ', kind: 'worker', provider: 'Antigravity', model: 'Gemini 4 Hydrogen (High)', resumable: false, state: 'sleeping', sleepReason: 'bg', sleepSub: 'background tab', queue: 0, notesWaiting: 0, lastTool: 'Still asleep', ctx: null }
      ]
    },
    {
      id: 'failed-wake',
      label: '5 · Failed wake (no retry loop)',
      note: 'A chat message tried to wake ui-dev, but Antigravity is not logged in. The wake failed once, logged EventKind::Wake { outcome: "failed" }, and stopped retrying automatically. User clicks ▶ Retry start after logging in.',
      movedWindow: false,
      activeTab: 'invoice-service',
      selected: 'ui-dev',
      tabs: [
        { id: 'invoice-service', name: 'invoice-service', state: 'work', activeCount: 1, sleepCount: 1, failed: 1 },
        { id: 'billing-web', name: 'billing-web', state: 'bg-sleep', activeCount: 0, sleepCount: 3 }
      ],
      agents: [
        { id: 'lead', av: 'LD', kind: 'lead', provider: 'Claude Code', model: 'claude-opus-5-5', resumable: true, state: 'idle', sleepSub: '', queue: 0, notesWaiting: 0, lastTool: 'Read tasks.json · 3m ago', ctx: 55 },
        { id: 'api-dev', av: 'AD', kind: 'worker', provider: 'Claude Code', model: 'claude-sonnet-5-5', resumable: true, state: 'active', sleepSub: '', queue: 0, notesWaiting: 0, lastTool: 'Edit tax.rs · now', ctx: 42 },
        { id: 'ui-dev', av: 'UD', kind: 'worker', provider: 'Antigravity', model: 'Gemini 4 Hydrogen (High)', resumable: false, state: 'sleeping', sleepReason: 'manual', sleepSub: 'wake failed', wakeError: 'antigravity is not logged in — run "agy auth login" or check Providers.', queue: 1, notesWaiting: 0, lastTool: 'Wake failed · 2m ago', ctx: null }
      ]
    },
    {
      id: 'session-missing',
      label: '6 · Sleeping with missing saved session',
      note: 'Saved Claude session-id was pruned by the CLI. The sleeping terminal placeholder offers primary ▶ Start alongside secondary "Start fresh" so the user can recover in one click.',
      movedWindow: false,
      activeTab: 'invoice-service',
      selected: 'lead',
      tabs: [
        { id: 'invoice-service', name: 'invoice-service', state: 'idle', activeCount: 0, sleepCount: 1 },
        { id: 'billing-web', name: 'billing-web', state: 'bg-sleep', activeCount: 0, sleepCount: 3 }
      ],
      agents: [
        { id: 'lead', av: 'LD', kind: 'lead', provider: 'Claude Code', model: 'claude-opus-5-5', resumable: true, state: 'sleeping', sleepReason: 'auto', sleepSub: 'asleep 3h', sessionMissing: true, queue: 0, notesWaiting: 0, lastTool: 'Saved session expired on disk', ctx: null },
        { id: 'qa', av: 'QA', kind: 'worker', provider: 'Claude Code', model: 'claude-sonnet-5-5', resumable: true, state: 'idle', sleepSub: '', queue: 0, notesWaiting: 0, lastTool: 'Bash cargo test · 12m ago', ctx: 29 }
      ]
    }
  ];

  var curFloorIdx = 0;
  var floorModel = clone(FLOOR_SCENARIOS[0]);
  var floorConfirmAgentId = null; // non-resumable confirmation dialog inside floor stage
  var floorCmpMode = 'send';

  function showToast(msg, kind) {
    var el = document.getElementById('floor-toast');
    if (!msg) { el.hidden = true; el.innerHTML = ''; return; }
    el.hidden = false;
    el.innerHTML = '<div class="m23bd-inline-toast ' + (kind || '') + '"><span>' + (kind === 'warn' ? '⚠' : kind === 'ok' ? '✓' : '☽') + '</span><span class="grow">' + esc(msg) + '</span><button class="btn sm ghost" data-dismiss-toast>✕</button></div>';
  }

  function sleepingStartAllCount(agents) {
    return agents.filter(function (a) {
      return a.kind !== 'temp' && a.state === 'sleeping' && !a.wakeError;
    }).length;
  }

  function renderStateBadge(a) {
    if (a.state === 'sleeping') {
      var sub = a.sleepSub ? ' <span class="sleep-sub">' + esc(a.sleepSub) + '</span>' : '';
      return '<span class="row gap-1" style="flex-wrap:nowrap"><span class="badge state-sleep" title="' + (a.sleepReason === 'bg' ? 'Background tab deferred at startup — zero CLI processes' : 'Sleeping — memory, handoff, queue & inbox kept') + '"><span class="moon">☽</span>sleeping</span>' + sub + '</span>';
    }
    if (a.state === 'stopping') {
      return '<span class="badge state-stopping" title="M23b non-blocking stop in progress">stopping…</span>';
    }
    if (a.state === 'active') {
      return '<span class="badge state-active"><span class="dot"></span>active</span>';
    }
    if (a.state === 'paused') {
      return '<span class="badge state-paused"><span class="dot"></span>' + esc(a.pauseLabel || 'paused') + '</span>';
    }
    return '<span class="badge state-idle"><span class="dot"></span>idle</span>';
  }

  function renderRowAction(a) {
    if (a.kind === 'temp') {
      return '<span class="faint xs" title="Temps never sleep">no sleep</span>';
    }
    if (a.state === 'stopping') {
      return '<button class="btn sm" disabled>Stopping…</button>';
    }
    if (a.state === 'sleeping') {
      if (a.wakeError) {
        return '<button class="btn sm primary" data-act="retry" data-id="' + esc(a.id) + '">▶ Retry start</button>';
      }
      return '<button class="btn sm wake-btn" data-act="start" data-id="' + esc(a.id) + '">▶ Start</button>';
    }
    if (a.state === 'paused') {
      return '<button class="btn sm sleep-btn" data-act="sleep" data-id="' + esc(a.id) + '" title="Manual sleep allowed while paused (keeps pause reasons)">☽ Sleep</button>';
    }
    return '<button class="btn sm sleep-btn" data-act="sleep" data-id="' + esc(a.id) + '">☽ Sleep</button>';
  }

  function renderTabStrip(tabs, activeId) {
    if (!tabs || !tabs.length) return '';
    return '<div class="ftabs-m23" style="grid-column:auto">' +
      '<div class="ftstrip">' +
      tabs.map(function (t) {
        var pill = '';
        if (t.state === 'bg-sleep') {
          pill = '<span class="tb sleep" title="Background tab asleep at start (0 CLI processes; missions & webhooks still ticking)">☽ ' + t.sleepCount + '</span>';
        } else if (t.state === 'work') {
          pill = '<span class="tb work">● ' + t.activeCount + '</span>';
        } else {
          pill = '<span class="tb idle">○ idle</span>';
        }
        var failPill = t.failed ? '<span class="tb notify-danger" title="1 agent failed to wake">! ' + t.failed + '</span>' : '';
        return '<div class="ft23' + (t.id === activeId ? ' active' : '') + '">' +
          '<div class="ft23-accent"></div>' +
          '<div class="ft23-in"><span class="ft23-name">' + esc(t.name) + '</span>' + pill + failPill + '<span class="ft23-x">✕</span></div>' +
        '</div>';
      }).join('') +
      '</div>' +
      '<button class="ftab-add" type="button" title="Open folder">＋</button>' +
    '</div>';
  }

  function renderTerminalArea(a) {
    if (!a) return '';
    if (a.state === 'sleeping') {
      var notesPill = a.notesWaiting
        ? '<span class="tag">' + a.notesWaiting + ' app note' + (a.notesWaiting > 1 ? 's' : '') + ' waiting silently in inbox</span>'
        : '';
      var qPill = a.queue
        ? '<span class="tag">' + a.queue + ' queued prompt waiting</span>'
        : '';
      var resumeTag = a.resumable
        ? '<span class="tag m23c-tag">Session ID saved · resumes intact</span>'
        : '<span class="tag">Non-resumable CLI · wakes fresh with handoff.md + memory.md</span>';

      var desc = a.wakeError
        ? 'Last wake attempt failed: <b style="color:var(--danger)">' + esc(a.wakeError) + '</b> Auto-wake is paused to avoid retry loops.'
        : (a.sessionMissing
            ? 'Saved CLI session could not be found on disk. Click <b>Start</b> to try waking with handoff context or <b>Start fresh</b> to begin a clean session.'
            : 'Send a message below or click <b>▶ Start</b> to wake <b>' + esc(a.id) + '</b>. Memory, handoff notes, queue, and inbox are preserved.');

      return '<div class="term-sleep-placeholder">' +
        '<div class="sleep-card">' +
          '<div class="sleep-glyph">☽</div>' +
          '<div class="sleep-title">' + esc(a.id) + ' is sleeping' + (a.sleepSub ? ' · ' + esc(a.sleepSub) : '') + '</div>' +
          '<div class="sleep-desc">' + desc + '</div>' +
          '<div class="sleep-meta">' + resumeTag + notesPill + qPill + '</div>' +
          '<div class="sleep-acts">' +
            (a.wakeError
              ? '<button class="btn primary sm" data-act="retry" data-id="' + esc(a.id) + '">▶ Retry start</button><button class="btn sm" data-act="open-providers">Open Providers →</button>'
              : '<button class="btn primary sm" data-act="start" data-id="' + esc(a.id) + '">▶ Start ' + esc(a.id) + '</button>' +
                (a.sessionMissing ? '<button class="btn sm" data-act="start-fresh" data-id="' + esc(a.id) + '">Start fresh</button>' : '')) +
          '</div>' +
        '</div>' +
      '</div>';
    }

    if (a.state === 'stopping') {
      return '<div class="term-sleep-placeholder">' +
        '<div class="sleep-card" style="border-color:var(--warn)">' +
          '<div class="sleep-glyph" style="border-color:var(--warn);color:var(--warn);background:var(--state-paused-weak)">■</div>' +
          '<div class="sleep-title">' + esc(a.id) + ' is stopping…</div>' +
          '<div class="sleep-desc">Waiting for the CLI process tree to exit off-thread (M23b non-blocking stop). Other tabs and agents stay responsive.</div>' +
        '</div>' +
      '</div>';
    }

    return '<div class="terminal" style="height:142px;flex:none">' +
      '<span class="c8">$ ' + esc(a.provider.toLowerCase()) + ' --model ' + esc(a.model) + '</span>\n' +
      '<span class="c6">● ' + esc(a.id) + '</span> <span class="c8">[' + esc(a.state) + ']</span>\n' +
      '<span class="c2">✓</span> Last tool: ' + esc(a.lastTool) + '\n' +
      '<span class="c15">' + (a.state === 'active' ? 'Running edits and verifying unit tests…' : 'Ready for next task. Waiting at prompt.') + '</span> <span class="cursor"></span>' +
    '</div>';
  }

  function renderComposerArea(a, mode) {
    var isSleeping = a.state === 'sleeping';
    var isActive = a.state === 'active';
    var isSteer = mode === 'steer';

    var notice = '';
    if (isSleeping && a.wakeError) {
      notice = '<div class="cmp-line wake-failed">' +
        '<span class="grow"><b>Wake failed:</b> ' + esc(a.wakeError) + ' <span class="muted">(no retry loop)</span></span>' +
        '<button class="btn sm primary" data-act="retry" data-id="' + esc(a.id) + '">▶ Retry start</button>' +
      '</div>';
    } else if (isSleeping) {
      notice = '<div class="cmp-line sleep-notice">' +
        '<span class="grow"><b>Sleeping</b> — ' +
        (isSteer
          ? 'Steer sends as a <b>normal queued prompt</b> and wakes ' + esc(a.id) + ' automatically.'
          : 'sending wakes ' + esc(a.id) + ' automatically. Steer sends as a normal queued prompt.') +
        '</span>' +
      '</div>';
    } else if (a.state === 'stopping') {
      notice = '<div class="cmp-line held"><span>Stopping process — wait a moment before sending.</span></div>';
    }

    var cancelTip = isSleeping
      ? 'Agent is sleeping'
      : (isActive ? 'Press cancel key once to interrupt current turn' : 'Agent is not running a turn');
    var cancelDisabled = !isActive;
    var sendBtnLabel = isSleeping ? (isSteer ? 'Wake & queue' : 'Send & wake') : (isSteer ? 'Steer' : 'Send');

    return '<div class="cmp-wrap">' +
      '<div class="cmp' + (isSteer && !isSleeping ? ' steer' : '') + '">' +
        '<textarea class="cmp-text" rows="2" placeholder="' + (isSleeping ? 'Write a prompt to wake ' + esc(a.id) + '…' : 'Message ' + esc(a.id) + '…') + '" id="floor-cmp-input"></textarea>' +
        '<div class="m23-bar w-wide">' +
          '<div class="m23-tools">' +
            '<button class="cmp-add" type="button">＋ File</button>' +
            '<button class="cmp-add" type="button">▣ Image</button>' +
            '<button class="cmp-add" type="button">▤ Folder</button>' +
            '<span class="m23-effect">' + (isSleeping ? (isSteer ? '<b>Wakes &amp; queues</b> (normal turn)' : '<b>Wakes agent</b> on send') : (isSteer ? '<b>Delivers now</b> (joins turn)' : '<b>Delivers when idle</b>')) + '</span>' +
          '</div>' +
          '<div class="m23-controls">' +
            '<span class="tip-wrap"><button class="m23-cancel' + (cancelDisabled ? ' disabled' : '') + '"' + (cancelDisabled ? ' disabled' : '') + ' type="button">■ Cancel</button><span class="tip-box">' + esc(cancelTip) + '</span></span>' +
            '<div class="cmp-mode">' +
              '<button type="button" class="' + (!isSteer ? 'on' : '') + '" data-cmp-mode="send">Send</button>' +
              '<button type="button" class="' + (isSteer ? 'on' : '') + '" data-cmp-mode="steer" title="' + (isSleeping ? 'Wakes sleeping agent as a normal queued prompt' : 'Deliver immediately') + '">Steer</button>' +
            '</div>' +
            '<button class="btn primary sm m23-send" type="button" data-act="cmp-send" data-id="' + esc(a.id) + '"' + (a.state === 'stopping' ? ' disabled' : '') + '>' + esc(sendBtnLabel) + '</button>' +
          '</div>' +
        '</div>' +
      '</div>' +
      notice +
    '</div>';
  }

  function renderNonResumableModal(a, inFrame, closeAttr, confirmAttr) {
    return '<div class="' + (inFrame ? 'wf-scrim' : 'ho-stage') + '">' +
      '<div class="dialog ho-dialog-sm">' +
        '<div class="dialog-head">' +
          '<span class="badge state-sleep"><span class="moon">☽</span>Sleep confirmation</span>' +
          '<h3 class="grow">Put ' + esc(a.id) + ' to sleep?</h3>' +
          (closeAttr ? '<button class="btn ghost sm" ' + closeAttr + '>✕</button>' : '') +
        '</div>' +
        '<div class="dialog-body">' +
          '<div class="callout warn">' +
            '<span>⚠</span>' +
            '<span><b>' + esc(a.provider) + '</b> does not support resuming a CLI conversation by session ID. Putting <b>' + esc(a.id) + '</b> to sleep ends its current CLI chat history.</span>' +
          '</div>' +
          '<div class="ho-split-cards">' +
            '<div class="ho-info-box lost">' +
              '<span class="section-label" style="color:var(--warn)">Lost on sleep</span>' +
              '<ul>' +
                '<li><b>CLI chat history</b> for the current session</li>' +
                '<li>Next wake starts a fresh CLI session</li>' +
              '</ul>' +
            '</div>' +
            '<div class="ho-info-box kept">' +
              '<span class="section-label" style="color:var(--ok)">Kept intact</span>' +
              '<ul>' +
                '<li><b>memory.md</b> &amp; <b>handoff.md</b></li>' +
                '<li><b>queue.json</b> (queued prompts)</li>' +
                '<li><b>inbox/</b> messages &amp; attachments</li>' +
                '<li>Assigned <b>tasks.json</b> cards</li>' +
              '</ul>' +
            '</div>' +
          '</div>' +
        '</div>' +
        '<div class="dialog-foot">' +
          '<span class="faint xs grow">Permanent workers wake on Start or any new work.</span>' +
          '<button class="btn" ' + (closeAttr || '') + '>Cancel</button>' +
          '<button class="btn primary" ' + (confirmAttr || '') + '>☽ Sleep anyway</button>' +
        '</div>' +
      '</div>' +
    '</div>';
  }

  function renderFloorStage() {
    var sw = document.getElementById('sw-floor');
    sw.innerHTML = FLOOR_SCENARIOS.map(function (sc, i) {
      return '<button class="btn sm' + (i === curFloorIdx ? ' on' : '') + '" data-sc="' + i + '">' + esc(sc.label) + '</button>';
    }).join('');
    document.getElementById('sw-floor-note').textContent = FLOOR_SCENARIOS[curFloorIdx].note;

    var m = floorModel;
    var startAllN = sleepingStartAllCount(m.agents);
    var sel = m.agents.find(function (x) { return x.id === m.selected; }) || m.agents[0];
    var confirmAgent = floorConfirmAgentId ? m.agents.find(function (x) { return x.id === floorConfirmAgentId; }) : null;

    var headHtml = m.movedWindow
      ? '<div class="floor-win-title">' +
          '<b>' + esc(m.activeTab) + ' — Agent Monitor</b>' +
          '<span class="tag m24-tag-b">Moved window</span>' +
          '<span class="grow"></span>' +
          '<span class="faint xs">Floor ticking · missions &amp; webhooks active</span>' +
          '<span class="win-btns" style="margin-left:8px">— ▢ ✕</span>' +
        '</div>' +
        '<div class="floor-win-head">' +
          '<b>Agents</b>' +
          '<span class="faint xs">' + m.agents.length + ' total</span>' +
          (startAllN > 0 ? '<button class="btn sm wake-btn" data-act="start-all" title="Wakes all sleeping permanent agents (excludes temps, paused & handed-off)">▶ Start all (' + startAllN + ')</button>' : '') +
          '<span class="grow"></span>' +
          '<button class="btn sm">Move back to main window</button>' +
          '<button class="btn sm">Open in main window ▸</button>' +
        '</div>'
      : '<div class="app-mock-title">' +
          '<span class="brand" style="font-size:var(--ts-xs)"><span class="brand-mark" style="width:16px;height:16px;font-size:9px">AM</span>Agent Monitor</span>' +
          '<span class="vsep" style="height:14px"></span>' +
          '<span>' + esc(m.activeTab) + '</span>' +
          '<span class="grow"></span>' +
          '<span class="faint xs">Background tabs keep ticking (0 CLI processes)</span>' +
          '<span class="win-btns">— ▢ ✕</span>' +
        '</div>' +
        renderTabStrip(m.tabs, m.activeTab) +
        '<div class="app-mock-head">' +
          '<b>Floor · ' + esc(m.activeTab) + '</b>' +
          '<span class="faint xs">' + m.agents.length + ' agents</span>' +
          '<span class="grow"></span>' +
          (startAllN > 0
            ? '<button class="btn sm wake-btn" data-act="start-all" title="Wakes all sleeping permanent agents in this folder (excludes temps, archived, handed-off & paused)">▶ Start all (' + startAllN + ')</button>'
            : '<span class="faint xs">All permanent agents awake</span>') +
          '<button class="btn sm">＋ New agent</button>' +
        '</div>';

    var rowsHtml = m.agents.map(function (a) {
      var cls = ['click'];
      if (a.id === sel.id) cls.push('selected');
      if (a.state === 'sleeping') cls.push('row-sleeping');
      var kindTag = a.kind === 'lead' ? '<span class="tag lead">lead</span>' : (a.kind === 'temp' ? '<span class="tag temp">temp</span>' : '');
      var qBadge = a.queue > 0 ? '<span class="qcount">' + a.queue + '</span>' : '<span class="qcount zero">0</span>';
      var ctxTxt = a.ctx != null ? a.ctx + '%' : '<span class="faint">n/a</span>';
      return '<tr class="' + cls.join(' ') + '" data-sel="' + esc(a.id) + '">' +
        '<td><div class="agent-name"><span class="avatar ' + esc(a.kind) + '">' + esc(a.av) + '</span><b>' + esc(a.id) + '</b>' + kindTag + '</div></td>' +
        '<td>' + renderStateBadge(a) + '</td>' +
        '<td class="small muted">' + esc(a.provider) + ' <span class="faint">· ' + esc(a.model) + '</span></td>' +
        '<td class="small muted ellipsis" style="max-width:220px">' + esc(a.lastTool) + '</td>' +
        '<td>' + qBadge + '</td>' +
        '<td class="num small">' + ctxTxt + '</td>' +
        '<td style="text-align:right">' + renderRowAction(a) + '</td>' +
      '</tr>';
    }).join('');

    var wrapCls = m.movedWindow ? 'floor-win' : 'app-mock';
    document.getElementById('floor-stage').innerHTML =
      '<div class="' + wrapCls + '" style="position:relative">' +
        headHtml +
        '<table class="table">' +
          '<thead><tr><th>Agent</th><th>State</th><th>Provider / Model</th><th>Activity</th><th>Queue</th><th class="th-num">Ctx</th><th style="text-align:right">Action</th></tr></thead>' +
          '<tbody>' + rowsHtml + '</tbody>' +
        '</table>' +
        '<div class="term-bar">' +
          '<span class="avatar ' + esc(sel.kind) + '" style="width:20px;height:20px">' + esc(sel.av) + '</span>' +
          '<b>' + esc(sel.id) + '</b>' +
          renderStateBadge(sel) +
          '<span class="faint mono xs ellipsis">' + esc(sel.provider) + ' · ' + esc(sel.model) + '</span>' +
          '<span class="grow"></span>' +
          renderRowAction(sel) +
        '</div>' +
        renderTerminalArea(sel) +
        renderComposerArea(sel, floorCmpMode) +
        (confirmAgent ? renderNonResumableModal(confirmAgent, true, 'data-modal-close', 'data-modal-confirm="' + esc(confirmAgent.id) + '"') : '') +
      '</div>';
  }

  // ---------- Section 2: Detail Header & Non-resumable Confirmation ----------
  var DETAIL_STATES = [
    { id: 'confirm-modal', label: 'Non-resumable confirm modal', note: 'Clicking ☽ Sleep on a non-resumable worker (Antigravity / OpenCode / Gemini) opens this confirmation modal before ending the CLI process.' },
    { id: 'awake', label: 'Detail header: Awake (☽ Sleep)', note: 'Awake permanent worker shows ☽ Sleep in the Detail header alongside Clear, Restart, and Hand off job.' },
    { id: 'sleeping', label: 'Detail header: Sleeping (▶ Start)', note: 'Sleeping permanent worker shows ☽ sleeping badge + asleep duration, ▶ Start in the Detail header, and the sleeping terminal placeholder.' },
    { id: 'stopping', label: 'Detail header: Stopping (M23b)', note: 'While stopping off-thread, Detail header shows the dashed stopping… pill and disables Start/Clear/Cancel until the process tree exits.' }
  ];
  var curDetailIdx = 0;

  function renderDetailSection() {
    var sw = document.getElementById('sw-detail');
    sw.innerHTML = DETAIL_STATES.map(function (st, i) {
      return '<button class="btn sm' + (i === curDetailIdx ? ' on' : '') + '" data-dstate="' + i + '">' + esc(st.label) + '</button>';
    }).join('');
    var st = DETAIL_STATES[curDetailIdx];
    document.getElementById('sw-detail-note').textContent = st.note;

    var agentObj = {
      id: 'ui-dev', av: 'UD', kind: 'worker', provider: 'Antigravity', model: 'Gemini 4 Hydrogen (High)',
      resumable: false,
      state: st.id === 'sleeping' ? 'sleeping' : (st.id === 'stopping' ? 'stopping' : 'idle'),
      sleepReason: 'manual', sleepSub: 'asleep 18m', queue: 1, notesWaiting: 0,
      lastTool: 'Edit theme.rs · 18m ago'
    };

    var primaryBtn = st.id === 'sleeping'
      ? '<button class="btn sm wake-btn" data-detail-to="1">▶ Start</button>'
      : (st.id === 'stopping'
          ? '<button class="btn sm" disabled>Stopping…</button>'
          : '<button class="btn sm sleep-btn" data-detail-to="0">☽ Sleep</button>');

    var bodyHtml = st.id === 'confirm-modal'
      ? '<div style="position:relative;min-height:360px;background:var(--bg-app)">' +
          '<div class="terminal" style="height:360px;opacity:.35"><span class="c8">$ agy --model "Gemini 4 Hydrogen (High)"</span>\n<span class="c2">✓</span> Updated styles-m23bd.css tokens\nWaiting at prompt…</div>' +
          renderNonResumableModal(agentObj, true, 'data-detail-to="1"', 'data-detail-to="2"') +
        '</div>'
      : renderTerminalArea(agentObj);

    document.getElementById('detail-stage').innerHTML =
      '<div class="detail-head-frame">' +
        '<div class="detail-head-bar">' +
          '<button class="btn ghost sm">← Floor</button>' +
          '<span class="avatar">UD</span>' +
          '<b>ui-dev</b>' +
          renderStateBadge(agentObj) +
          '<span class="faint mono xs">Antigravity · Gemini 4 Hydrogen (High)</span>' +
          '<span class="tag">non-resumable CLI</span>' +
          '<span class="grow"></span>' +
          primaryBtn +
          '<button class="btn sm"' + (st.id === 'stopping' ? ' disabled' : '') + '>Clear</button>' +
          '<button class="btn sm"' + (st.id === 'stopping' ? ' disabled' : '') + '>Restart</button>' +
          '<button class="btn sm handoff-btn"' + (st.id === 'stopping' ? ' disabled' : '') + '>↗ Hand off job</button>' +
        '</div>' +
        '<div class="tabs">' +
          '<button class="tab active" type="button">Terminal</button>' +
          '<button class="tab" type="button">Queue <span class="qcount" style="margin-left:4px">1</span></button>' +
          '<button class="tab" type="button">Memory</button>' +
          '<button class="tab" type="button">Activity</button>' +
        '</div>' +
        bodyHtml +
      '</div>';
  }

  // ---------- Section 3: Composer Sleeping & Failed-Wake Gallery ----------
  function renderComposerGallery() {
    var shots = [
      {
        title: 'A · Sleeping · Send mode',
        tag: 'Send wakes automatically · Cancel disabled',
        agent: { id: 'lead', state: 'sleeping', wakeError: null },
        mode: 'send',
        text: 'Review the M23c mockups and update board.md.',
        showTip: true
      },
      {
        title: 'B · Sleeping · Steer mode',
        tag: 'Steer → normal queued wake (no refusal!)',
        agent: { id: 'lead', state: 'sleeping', wakeError: null },
        mode: 'steer',
        text: 'Prioritize AMN-112 ahead of the docs refresh.',
        showTip: false
      },
      {
        title: 'C · Failed wake (no retry loop)',
        tag: 'Manual Retry start · zero background retry',
        agent: { id: 'ui-dev', state: 'sleeping', wakeError: 'antigravity is not logged in (exit code 2).' },
        mode: 'send',
        text: '',
        showTip: false
      },
      {
        title: 'D · Sleeping + Paused by usage limit',
        tag: 'Paused agents never auto-wake',
        agent: { id: 'api-dev', state: 'sleeping', pausedLimit: true },
        mode: 'send',
        text: 'Run cargo test once the 5h window resets.',
        showTip: false
      }
    ];

    document.getElementById('composer-gallery').innerHTML = shots.map(function (sh) {
      var a = sh.agent;
      var isSteer = sh.mode === 'steer';
      var notice = '';
      if (a.wakeError) {
        notice = '<div class="cmp-line wake-failed">' +
          '<span class="grow"><b>Wake failed:</b> ' + esc(a.wakeError) + ' <span class="muted">Auto-wake stopped (no retry loop).</span></span>' +
          '<button class="btn sm primary" type="button">▶ Retry start</button>' +
          '<button class="btn sm" type="button">Providers →</button>' +
        '</div>';
      } else if (a.pausedLimit) {
        notice = '<div class="cmp-line held">' +
          '<span class="grow"><b>Paused · usage limit</b> &amp; sleeping — prompts stay queued and will <b>not</b> auto-wake until the window resets (14:20).</span>' +
        '</div>';
      } else {
        notice = '<div class="cmp-line sleep-notice">' +
          '<span class="grow"><b>Sleeping</b> — ' +
          (isSteer ? 'Steer converts to a <b>normal queued prompt</b> and wakes ' + esc(a.id) + '.' : 'sending wakes ' + esc(a.id) + ' automatically. Steer becomes a normal queued wake.') +
          '</span>' +
        '</div>';
      }

      var sendLabel = a.pausedLimit ? 'Queue' : (isSteer ? 'Wake & queue' : 'Send & wake');
      return '<div class="m23bd-shot">' +
        '<div class="cap"><b>' + esc(sh.title) + '</b><span class="tag m23c-tag">' + esc(sh.tag) + '</span></div>' +
        '<div class="panel" style="overflow:hidden">' +
          '<div class="cmp-wrap" style="border-top:0">' +
            '<div class="cmp">' +
              '<textarea class="cmp-text" rows="2" readonly>' + esc(sh.text) + '</textarea>' +
              '<div class="m23-bar w-med">' +
                '<div class="m23-tools">' +
                  '<button class="cmp-add" type="button">＋ File</button>' +
                  '<button class="cmp-add" type="button">▣ Image</button>' +
                  '<span class="m23-effect">' + (a.pausedLimit ? '<b>Held in queue</b> (paused)' : (isSteer ? '<b>Wakes &amp; queues</b> (normal turn)' : '<b>Wakes on send</b>')) + '</span>' +
                '</div>' +
                '<div class="m23-controls">' +
                  '<span class="tip-wrap' + (sh.showTip ? ' show-tip' : '') + '"><button class="m23-cancel disabled" disabled type="button">■ Cancel</button><span class="tip-box">Agent is sleeping</span></span>' +
                  '<div class="cmp-mode">' +
                    '<button type="button" class="' + (!isSteer ? 'on' : '') + '">Send</button>' +
                    '<button type="button" class="' + (isSteer ? 'on' : '') + '">Steer</button>' +
                  '</div>' +
                  '<button class="btn primary sm m23-send" type="button">' + esc(sendLabel) + '</button>' +
                '</div>' +
              '</div>' +
            '</div>' +
            notice +
          '</div>' +
        '</div>' +
      '</div>';
    }).join('');
  }

  // ---------- Section 4: Guardrails Sleep Panel ----------
  var grState = {
    preset: '30',      // '0' | '15' | '30' | '60' | 'custom'
    customMinutes: 45,
    bgTabsAsleep: true
  };

  function effectiveMinutes() {
    if (grState.preset === 'custom') return Math.max(1, Math.min(480, parseInt(grState.customMinutes, 10) || 30));
    return parseInt(grState.preset, 10);
  }

  function renderGuardrailsSleep() {
    var mins = effectiveMinutes();
    var presets = [
      { v: '0', label: 'Off' },
      { v: '15', label: '15 min' },
      { v: '30', label: '30 min (default)' },
      { v: '60', label: '60 min' },
      { v: 'custom', label: 'Custom' }
    ];

    document.getElementById('guardrails-panel').innerHTML =
      '<div class="panel-head">' +
        '<h2>Sleep</h2>' +
        '<span class="faint small">Idle sleep for the orchestrator and startup policy for background tabs</span>' +
        '<span class="grow"></span>' +
        '<span class="tag m23c-tag">M23c</span>' +
      '</div>' +
      '<div class="gr-setting">' +
        '<div class="txt">' +
          '<span class="label">Orchestrator auto-sleep <span class="tag lead" style="margin-left:4px">lead only</span></span>' +
          '<span class="hint">Automatically puts <code>lead</code> to sleep after being idle (counted from spawn, turn end, prompt delivery, or terminal keypress — also in the front tab). Permanent workers sleep by hand only; temps and meeting assistants never sleep.</span>' +
          '<span class="hint">On providers without verified session resume, <code>lead</code> wakes with a compact brief built from <code>handoff.md</code> + <code>memory.md</code>.</span>' +
        '</div>' +
        '<div class="ctl">' +
          '<div class="seg sm">' +
            presets.map(function (p) {
              return '<button type="button" class="' + (grState.preset === p.v ? 'on' : '') + '" data-gr-preset="' + p.v + '">' + esc(p.label) + '</button>';
            }).join('') +
          '</div>' +
          (grState.preset === 'custom'
            ? '<label class="gr-custom-min"><input class="input" type="number" min="1" max="480" value="' + esc(grState.customMinutes) + '" id="gr-custom-input"> min</label>'
            : '') +
        '</div>' +
      '</div>' +
      '<div class="gr-setting">' +
        '<div class="txt">' +
          '<span class="label">Keep background tabs asleep at app start <span class="tag" style="margin-left:4px">app-wide</span></span>' +
          '<span class="hint">When Agent Monitor starts, only the active tab launches its agents. Background tabs stay live and ticking (missions, webhooks, outboxes, inboxes, and limits keep running) with zero CLI processes until a message wakes a specific agent or you visit / move the tab.</span>' +
        '</div>' +
        '<div class="ctl">' +
          '<span class="small muted">' + (grState.bgTabsAsleep ? 'On' : 'Off') + '</span>' +
          '<button class="switch' + (grState.bgTabsAsleep ? ' on' : '') + '" type="button" id="gr-bg-switch" aria-label="Keep background tabs asleep at app start"></button>' +
        '</div>' +
      '</div>';

    var preview = {
      'settings.json (per folder)': {
        autoSleepMinutes: mins,
        note: mins === 0 ? 'Orchestrator auto-sleep disabled' : 'Orchestrator sleeps after ' + mins + 'm idle (fail-closed safety guards active)'
      },
      'app.json (app-wide)': {
        sleepBackgroundTabsOnStart: grState.bgTabsAsleep
      }
    };
    document.getElementById('guardrails-json').textContent = JSON.stringify(preview, null, 2);
  }

  // ---------- Delegated click & input handlers ----------
  document.addEventListener('click', function (e) {
    var sc = e.target.closest('[data-sc]');
    if (sc) {
      curFloorIdx = parseInt(sc.dataset.sc, 10);
      floorModel = clone(FLOOR_SCENARIOS[curFloorIdx]);
      floorConfirmAgentId = null;
      floorCmpMode = 'send';
      showToast('');
      renderFloorStage();
      return;
    }

    var dismiss = e.target.closest('[data-dismiss-toast]');
    if (dismiss) { showToast(''); return; }

    var act = e.target.closest('[data-act]');
    if (act) {
      e.stopPropagation();
      var what = act.dataset.act;
      var id = act.dataset.id;
      var ag = floorModel.agents.find(function (x) { return x.id === id; });

      if (what === 'sleep' && ag) {
        if (ag.blockReason || ag.state === 'active') {
          showToast(ag.blockReason || ('Refused: cannot sleep ' + ag.id + ' while active in a turn.'), 'warn');
          return;
        }
        if (!ag.resumable) {
          floorConfirmAgentId = ag.id;
          renderFloorStage();
          return;
        }
        ag.state = 'stopping';
        renderFloorStage();
        showToast('Stopping ' + ag.id + ' off-thread (M23b non-blocking stop)…');
        setTimeout(function () {
          ag.state = 'sleeping';
          ag.sleepReason = 'manual';
          ag.sleepSub = 'asleep 0m';
          renderFloorStage();
          showToast(ag.id + ' is now sleeping. Session ID, memory.md, handoff.md, queue, and inbox are kept.', 'ok');
        }, 420);
        return;
      }

      if ((what === 'start' || what === 'retry' || what === 'start-fresh') && ag) {
        ag.state = 'idle';
        ag.wakeError = null;
        ag.sessionMissing = false;
        ag.sleepSub = '';
        ag.lastTool = what === 'start-fresh' ? 'Started fresh session · just now' : 'Woke from sleep · just now';
        renderFloorStage();
        showToast('Woke ' + ag.id + (what === 'start-fresh' ? ' with a fresh session.' : (ag.resumable ? ' by saved session ID.' : ' with handoff.md + memory.md wake brief.')), 'ok');
        return;
      }

      if (what === 'start-all') {
        var woken = [];
        floorModel.agents.forEach(function (x) {
          if (x.kind !== 'temp' && x.state === 'sleeping' && !x.wakeError) {
            x.state = 'idle';
            x.sleepSub = '';
            x.lastTool = 'Woke via Start all · just now';
            woken.push(x.id);
          }
        });
        renderFloorStage();
        showToast('Start all woke ' + woken.length + ' permanent agent(s): ' + woken.join(', ') + ' (temps & paused excluded).', 'ok');
        return;
      }

      if (what === 'cmp-send' && ag) {
        var inp = document.getElementById('floor-cmp-input');
        var val = (inp && inp.value.trim()) || 'Continue from handoff.md';
        if (ag.state === 'sleeping') {
          if (ag.wakeError) {
            showToast('Wake still blocked until login is fixed — click Retry start after logging in.', 'warn');
            return;
          }
          ag.state = 'active';
          ag.sleepSub = '';
          ag.lastTool = (floorCmpMode === 'steer' ? 'Woke via Steer (queued) · ' : 'Woke on Send · ') + val.slice(0, 28);
          renderFloorStage();
          showToast(floorCmpMode === 'steer'
            ? 'Converted Steer → normal queued wake for sleeping ' + ag.id + ' (delivered once when ready).'
            : 'Queued prompt and woke ' + ag.id + ' automatically.', 'ok');
        } else {
          ag.lastTool = (floorCmpMode === 'steer' ? 'Steered · ' : 'Queued · ') + val.slice(0, 32);
          renderFloorStage();
          showToast('Sent prompt to ' + ag.id + '.', 'ok');
        }
        return;
      }

      if (what === 'open-providers') {
        showToast('Navigates to Providers settings screen so you can sign in and then click Retry start.');
        return;
      }
    }

    var mClose = e.target.closest('[data-modal-close]');
    if (mClose) {
      floorConfirmAgentId = null;
      renderFloorStage();
      return;
    }

    var mConfirm = e.target.closest('[data-modal-confirm]');
    if (mConfirm) {
      var cid = mConfirm.dataset.modalConfirm;
      var cag = floorModel.agents.find(function (x) { return x.id === cid; });
      floorConfirmAgentId = null;
      if (cag) {
        cag.state = 'sleeping';
        cag.sleepReason = 'manual';
        cag.sleepSub = 'asleep 0m';
        showToast(cag.id + ' is sleeping (CLI chat history ended; memory.md, handoff.md, queue, and inbox kept).', 'ok');
      }
      renderFloorStage();
      return;
    }

    var cmpM = e.target.closest('[data-cmp-mode]');
    if (cmpM) {
      floorCmpMode = cmpM.dataset.cmpMode;
      renderFloorStage();
      return;
    }

    var selRow = e.target.closest('tr[data-sel]');
    if (selRow) {
      floorModel.selected = selRow.dataset.sel;
      renderFloorStage();
      return;
    }

    var ds = e.target.closest('[data-dstate]');
    if (ds) {
      curDetailIdx = parseInt(ds.dataset.dstate, 10);
      renderDetailSection();
      return;
    }
    var dto = e.target.closest('[data-detail-to]');
    if (dto) {
      curDetailIdx = parseInt(dto.dataset.detailTo, 10);
      renderDetailSection();
      return;
    }

    var gp = e.target.closest('[data-gr-preset]');
    if (gp) {
      grState.preset = gp.dataset.grPreset;
      renderGuardrailsSleep();
      return;
    }

    if (e.target.closest('#gr-bg-switch')) {
      // mock.js toggles .on first; sync state after microtask or read directly
      setTimeout(function () {
        var sw = document.getElementById('gr-bg-switch');
        grState.bgTabsAsleep = !!(sw && sw.classList.contains('on'));
        renderGuardrailsSleep();
      }, 0);
      return;
    }
  });

  document.addEventListener('input', function (e) {
    if (e.target && e.target.id === 'gr-custom-input') {
      grState.customMinutes = e.target.value;
      var mins = effectiveMinutes();
      var preview = {
        'settings.json (per folder)': {
          autoSleepMinutes: mins,
          note: 'Orchestrator sleeps after ' + mins + 'm idle (fail-closed safety guards active)'
        },
        'app.json (app-wide)': {
          sleepBackgroundTabsOnStart: grState.bgTabsAsleep
        }
      };
      document.getElementById('guardrails-json').textContent = JSON.stringify(preview, null, 2);
    }
  });

  // Initial render
  renderFloorStage();
  renderDetailSection();
  renderComposerGallery();
  renderGuardrailsSleep();
})();
