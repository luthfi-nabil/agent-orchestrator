// M23d Job Handoff interactive mockup script (Card AMN-111).
// Mockup-only; covers Orchestrator banners (option LAST + missing-backup hint),
// Guardrails fallback panel, Lead switch modal with live limit meters,
// Worker/Temp handoff modal (Existing/New, carry-over, automations warning, sleep notice),
// and Floor/Detail handed-off source row + manual Start confirmation.
(function () {
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;')
      .replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  function showToast(id, msg, kind) {
    var el = document.getElementById(id);
    if (!el) return;
    if (!msg) { el.hidden = true; el.innerHTML = ''; return; }
    el.hidden = false;
    el.innerHTML = '<div class="m23bd-inline-toast ' + (kind || '') + '"><span>' + (kind === 'warn' ? '⚠' : kind === 'ok' ? '✓' : '↗') + '</span><span class="grow">' + esc(msg) + '</span><button class="btn sm ghost" data-clear-toast="' + esc(id) + '">✕</button></div>';
  }

  function limitBarHtml(pct, cls) {
    if (pct == null) return '<span class="faint xs">n/a</span>';
    var barCls = pct >= 95 ? 'danger' : (pct >= 80 ? 'warn' : '');
    return '<span class="lm-mini">' +
      '<span class="lm-bar"><span class="fill ' + barCls + '" style="width:' + Math.min(100, pct) + '%"></span></span>' +
      '<span class="pc ' + (cls || barCls) + '">' + pct + '%</span>' +
    '</span>';
  }

  // =====================================================================
  // 1. ORCHESTRATOR BANNERS (Continue on another model... strictly LAST)
  // =====================================================================
  var BANNER_STATES = [
    {
      id: 'limit-oneclick',
      label: '1 · Limit banner (One click)',
      note: 'Claude 5-hour window reached 100%. "Continue on another model…" is option index 2 (LAST), preserving existing indices 0 and 1 on both the banner and the Ask-me card.',
      kind: 'warn',
      ico: '⏸',
      headline: 'Orchestrator (lead) is paused — Claude Code 5-hour usage limit reached (100%, resets 14:20).',
      why: 'Workers on other providers keep running. Choose how to proceed:',
      autoHint: null,
      options: [
        { idx: 0, label: 'Resume until the window clears', style: '' },
        { idx: 1, label: 'Keep paused', style: '' },
        { idx: 2, label: 'Continue on another model…', style: 'primary', opensLead: true }
      ]
    },
    {
      id: 'limit-auto-missing',
      label: '2 · Limit banner (Automatic fallback — no backup in AGENTS.md)',
      note: 'Guardrails fallback is set to Automatic, but AGENTS.md defines no available backup model. Engine never guesses or loops; it shows the standard One-click banner with an inline hint pointing to Workflow.',
      kind: 'warn',
      ico: '⏸',
      headline: 'Orchestrator (lead) is paused — Claude Code 5-hour usage limit reached (100%, resets 14:20).',
      why: 'Existing choices stay intact; switch manually below or define a backup chain:',
      autoHint: 'Automatic fallback is on, but no available backup model was found in AGENTS.md — choose one manually or define "Orchestrator backup: provider / model" in Workflow.',
      options: [
        { idx: 0, label: 'Resume until the window clears', style: '' },
        { idx: 1, label: 'Keep paused', style: '' },
        { idx: 2, label: 'Continue on another model…', style: 'primary', opensLead: true }
      ]
    },
    {
      id: 'breaker-stop',
      label: '3 · BreakerStop banner',
      note: 'Circuit breaker escalated lead to Stop. "Continue on another model…" is index 2 (LAST). Switching lead clears BreakerStop and resets the breaker while preserving User/Budget pauses.',
      kind: 'stop',
      ico: '⛨',
      headline: 'Orchestrator (lead) was stopped by the circuit breaker — Repeat rule tripped (5 identical turns).',
      why: 'Inspect the terminal or continue the orchestrator on another model:',
      autoHint: null,
      options: [
        { idx: 0, label: 'Restart', style: '' },
        { idx: 1, label: 'Keep stopped', style: '' },
        { idx: 2, label: 'Continue on another model…', style: 'primary', opensLead: true }
      ]
    },
    {
      id: 'budget-pause',
      label: '4 · Budget pause banner',
      note: 'Floor or lead token budget crossed. Existing options 0, 1, 2 stay untouched; "Continue on another model…" is index 3 (LAST). Note: switching models keeps PauseKind::Budget intact until raised or cleared.',
      kind: 'warn',
      ico: '⏸',
      headline: 'Orchestrator (lead) is paused — Rolling 5h token budget crossed (412k / 400k counted tokens).',
      why: 'Choose whether to resume, raise the limit, or switch models:',
      autoHint: null,
      options: [
        { idx: 0, label: 'Resume until the window clears', style: '' },
        { idx: 1, label: 'Raise the limit', style: '' },
        { idx: 2, label: 'Keep paused', style: '' },
        { idx: 3, label: 'Continue on another model…', style: 'primary', opensLead: true }
      ]
    }
  ];

  var curBannerIdx = 0;
  var showOptionIndices = true;

  function renderBanners() {
    document.getElementById('sw-banner').innerHTML = BANNER_STATES.map(function (b, i) {
      return '<button class="btn sm' + (i === curBannerIdx ? ' on' : '') + '" data-bstate="' + i + '">' + esc(b.label) + '</button>';
    }).join('');
    var b = BANNER_STATES[curBannerIdx];
    document.getElementById('sw-banner-note').textContent = b.note;

    var actsHtml = b.options.map(function (o) {
      var idxBadge = showOptionIndices ? '<span class="ob-idx">' + o.idx + '</span>' : '';
      return '<button class="btn sm ' + o.style + '" type="button"' + (o.opensLead ? ' data-jump-lead' : ' data-banner-opt="' + esc(o.label) + '"') + '>' + idxBadge + esc(o.label) + '</button>';
    }).join('');

    var hintHtml = b.autoHint
      ? '<div class="ob-auto-hint">' +
          '<span style="color:var(--warn);font-weight:700">⚠</span>' +
          '<span class="grow">' + esc(b.autoHint) + '</span>' +
          '<a class="btn sm" href="workflow-editor-m24.html">Edit workflow file →</a>' +
        '</div>'
      : '';

    document.getElementById('banner-stage').innerHTML =
      '<div class="orch-banner-frame">' +
        '<div class="orch-banner in-frame' + (b.kind === 'stop' ? ' stop' : '') + '">' +
          '<span class="ob-ico">' + esc(b.ico) + '</span>' +
          '<div class="ob-txt">' +
            '<div><b>' + esc(b.headline) + '</b> <span class="why">' + esc(b.why) + '</span></div>' +
            hintHtml +
          '</div>' +
          '<div class="ob-acts">' + actsHtml + '</div>' +
        '</div>' +
      '</div>';
  }

  // =====================================================================
  // 2. GUARDRAILS: ORCHESTRATOR LIMIT FALLBACK PANEL
  // =====================================================================
  var GR_FB_STATES = [
    {
      id: 'detected',
      label: '1 · Detected AGENTS.md chain',
      note: 'Deterministic parser found 2 ordered backup models for Orchestrator in AGENTS.md (no AI used). First ready model is pre-selected in both Automatic mode and the One-click modal.',
      mode: 'automatic',
      sourceFile: 'AGENTS.md (### Model reference)',
      chain: [
        { provider: 'antigravity', model: 'Gemini 4 Neon (High)', pct: 34, status: 'ready', statusLabel: 'ready · next automatic pick' },
        { provider: 'claude', model: 'claude-sonnet-5-5', pct: 96, status: 'limited', statusLabel: 'limited (96% 5h window) · skipped' }
      ]
    },
    {
      id: 'empty',
      label: '2 · None defined (empty state)',
      note: 'No "Orchestrator backup:" line or Orchestrator/Lead row found in AGENTS.md. Under Automatic, the app explains this clearly and links straight to Workflow.',
      mode: 'automatic',
      sourceFile: 'AGENTS.md',
      chain: []
    },
    {
      id: 'all-blocked',
      label: '3 · All backups limited / logged out',
      note: 'Backups are defined in AGENTS.md, but none is currently available. Engine falls back to One-click banner without looping.',
      mode: 'automatic',
      sourceFile: 'AGENTS.md (Orchestrator backup:)',
      chain: [
        { provider: 'antigravity', model: 'Gemini 4 Neon (High)', pct: 100, status: 'limited', statusLabel: 'at limit (resets 15:00)' },
        { provider: 'codex', model: 'gpt-5-codex', pct: null, status: 'logged-out', statusLabel: 'not logged in' }
      ]
    }
  ];

  var curGrFbIdx = 0;
  var grFbMode = 'one-click'; // starts One click by default on first toggle or synced per preset

  function renderGrFallback() {
    document.getElementById('sw-gr-fb').innerHTML = GR_FB_STATES.map(function (st, i) {
      return '<button class="btn sm' + (i === curGrFbIdx ? ' on' : '') + '" data-grfb="' + i + '">' + esc(st.label) + '</button>';
    }).join('');
    var st = GR_FB_STATES[curGrFbIdx];
    document.getElementById('sw-gr-fb-note').textContent = st.note;

    var hasReady = st.chain.some(function (c) { return c.status === 'ready'; });
    var chainHtml = '';
    if (!st.chain.length) {
      chainHtml =
        '<div class="gr-chain-box empty">' +
          '<div class="row" style="flex-wrap:wrap">' +
            '<span style="color:var(--warn);font-weight:700">⚠</span>' +
            '<b class="grow">No orchestrator backup model defined in AGENTS.md</b>' +
            '<a class="btn sm primary" href="workflow-editor-m24.html">Edit workflow file →</a>' +
          '</div>' +
          '<span class="xs muted">Add a line like <code>Orchestrator backup: antigravity / Gemini 4 Neon (High)</code> or an <code>Orchestrator</code> row under <code>### Model reference</code>. ' +
          (grFbMode === 'automatic' ? 'While none is defined, Automatic mode falls back cleanly to the One-click banner.' : 'Once defined, One click will pre-select your first ready backup.') + '</span>' +
        '</div>';
    } else {
      var rows = st.chain.map(function (c, i) {
        var rowCls = c.status === 'ready' ? 'active-pick' : 'blocked';
        var stTag = c.status === 'ready'
          ? '<span class="lm-tag ok">' + esc(c.statusLabel) + '</span>'
          : (c.status === 'limited'
              ? '<span class="lm-tag hit">' + esc(c.statusLabel) + '</span>'
              : '<span class="lm-tag stale">' + esc(c.statusLabel) + '</span>');
        return '<div class="gr-chain-row ' + rowCls + '">' +
          '<span class="rank">' + (i + 1) + '</span>' +
          '<span class="mono" style="font-weight:600">' + esc(c.provider) + ' / ' + esc(c.model) + '</span>' +
          '<span class="grow"></span>' +
          limitBarHtml(c.pct) +
          stTag +
        '</div>';
      }).join('');

      var warnNote = (!hasReady && grFbMode === 'automatic')
        ? '<div class="callout warn" style="padding:var(--sp-2) var(--sp-3);font-size:var(--ts-xs)"><span>⚠</span><span>Every backup in <code>AGENTS.md</code> is currently at limit or logged out. If <code>lead</code> hits its limit now, Agent Monitor will fall back to the <b>One click</b> banner (never guesses a model or loops).</span></div>'
        : '';

      chainHtml =
        '<div class="gr-chain-box">' +
          '<div class="row" style="flex-wrap:wrap">' +
            '<span class="section-label grow">Detected backup chain · ' + esc(st.sourceFile) + '</span>' +
            '<a class="btn sm ghost" href="workflow-editor-m24.html">Edit workflow file →</a>' +
          '</div>' +
          rows +
          warnNote +
        '</div>';
    }

    document.getElementById('gr-fb-panel').innerHTML =
      '<div class="panel-head">' +
        '<h2>Orchestrator limit fallback</h2>' +
        '<span class="faint small">What happens when <code>lead</code> hits its provider usage limit</span>' +
        '<span class="grow"></span>' +
        '<span class="tag m23d-tag">M23d</span>' +
      '</div>' +
      '<div class="gr-setting">' +
        '<div class="txt">' +
          '<span class="label">Fallback mode</span>' +
          '<span class="hint"><b>One click (default):</b> shows the limit banner with <i>Continue on another model…</i> so you confirm every switch.<br><b>Automatic:</b> when <code>lead</code> is paused by limit and idle, switches to the first ready backup in <code>AGENTS.md</code> (never interrupts an active turn; anti-ping-pong cap: 10m cooldown, max 3 switches/hour).</span>' +
          chainHtml +
        '</div>' +
        '<div class="ctl" style="align-self:flex-start">' +
          '<div class="seg">' +
            '<button type="button" class="' + (grFbMode === 'one-click' ? 'on' : '') + '" data-fb-mode="one-click">One click (default)</button>' +
            '<button type="button" class="' + (grFbMode === 'automatic' ? 'on' : '') + '" data-fb-mode="automatic">Automatic</button>' +
          '</div>' +
        '</div>' +
      '</div>';
  }

  // =====================================================================
  // 3. LEAD SWITCH MODAL ("Continue on another model")
  // =====================================================================
  var LEAD_CANDIDATES = [
    { id: 'agy-neon', provider: 'antigravity', model: 'Gemini 4 Neon (High)', pct: 34, reset: 'resets 18:00', status: 'ready', fromAgentsMd: true },
    { id: 'agy-hyd', provider: 'antigravity', model: 'Gemini 4 Hydrogen (High)', pct: 18, reset: 'resets 18:00', status: 'ready', fromAgentsMd: false },
    { id: 'claude-sonnet', provider: 'claude', model: 'claude-sonnet-5-5', pct: 100, reset: 'resets 14:20', status: 'limited', fromAgentsMd: true },
    { id: 'opencode-hyd', provider: 'opencode', model: 'gemini-4-hydrogen', pct: null, reset: 'limits n/a', status: 'ready', fromAgentsMd: false },
    { id: 'codex-5', provider: 'codex', model: 'gpt-5-codex', pct: null, reset: 'not logged in', status: 'logged-out', fromAgentsMd: false }
  ];

  var LEAD_SCENARIOS = [
    {
      id: 'from-limit',
      label: '1 · Ready to switch (from Limit pause)',
      note: 'lead is paused at Claude 5h limit (100%). First available AGENTS.md backup (antigravity / Gemini 4 Neon) is pre-selected. Summary checkbox is disabled because lead is paused.',
      selectedCand: 'agy-neon',
      leadPaused: true,
      leadPauseWhy: 'lead is paused by usage limit — summary skipped automatically; continuation brief is built from floor files.',
      summarize: false,
      summaryRunning: false,
      noteText: 'Continue M23c rollout after AMN-111 mockups are approved.'
    },
    {
      id: 'target-limited',
      label: '2 · Target already at limit (blocked)',
      note: 'User selected claude-sonnet-5-5 which shares the exhausted 100% Claude 5h window. Engine pre-checks the target limit, shows a danger callout, and disables Switch & continue so lead stays untouched.',
      selectedCand: 'claude-sonnet',
      leadPaused: true,
      leadPauseWhy: 'lead is paused by usage limit.',
      summarize: false,
      summaryRunning: false,
      noteText: ''
    },
    {
      id: 'summary-running',
      label: '3 · Summary attempt running (45s bounded)',
      note: 'lead was awake & idle when user initiated a proactive model switch with summary enabled. Bounded 45s timer started at enqueue (includes queue wait). User can skip summary at any moment.',
      selectedCand: 'agy-neon',
      leadPaused: false,
      leadPauseWhy: '',
      summarize: true,
      summaryRunning: true,
      noteText: 'Hand off before Anthropic maintenance window.'
    }
  ];

  var curLeadIdx = 0;
  var leadState = JSON.parse(JSON.stringify(LEAD_SCENARIOS[0]));

  function renderLeadModal() {
    document.getElementById('sw-lead').innerHTML = LEAD_SCENARIOS.map(function (sc, i) {
      return '<button class="btn sm' + (i === curLeadIdx ? ' on' : '') + '" data-lsc="' + i + '">' + esc(sc.label) + '</button>';
    }).join('');
    document.getElementById('sw-lead-note').textContent = LEAD_SCENARIOS[curLeadIdx].note;

    var cand = LEAD_CANDIDATES.find(function (c) { return c.id === leadState.selectedCand; }) || LEAD_CANDIDATES[0];
    var isBlocked = cand.status === 'limited' || cand.status === 'logged-out';

    var candListHtml = LEAD_CANDIDATES.map(function (c) {
      var cls = ['ho-cand'];
      if (c.id === cand.id) cls.push('selected');
      if (c.status === 'limited') cls.push('at-limit');
      var badge = c.fromAgentsMd ? '<span class="tag m23d-tag">AGENTS.md backup</span>' : '';
      var statusPill = c.status === 'limited'
        ? '<span class="lm-tag hit">at limit · blocked</span>'
        : (c.status === 'logged-out'
            ? '<span class="lm-tag stale">not logged in</span>'
            : '<span class="lm-tag ok">available</span>');
      return '<div class="' + cls.join(' ') + '" data-pick-cand="' + esc(c.id) + '">' +
        '<span class="radio"></span>' +
        '<div class="cand-main">' +
          '<div class="cand-name"><span class="mono">' + esc(c.provider) + ' / ' + esc(c.model) + '</span>' + badge + '</div>' +
          '<span class="xs muted">' + esc(c.reset) + '</span>' +
        '</div>' +
        '<div class="cand-meter">' + limitBarHtml(c.pct) + statusPill + '</div>' +
      '</div>';
    }).join('');

    var blockWarn = isBlocked
      ? '<div class="callout danger"><span>✕</span><span><b>Cannot switch to ' + esc(cand.provider) + ' / ' + esc(cand.model) + ':</b> ' +
        (cand.status === 'limited'
          ? 'this provider/window is already at its usage limit (100%). Current <code>lead</code> is left untouched. Pick an available model above.'
          : 'provider is not logged in. Sign in on Providers settings or pick another model.') + '</span></div>'
      : '';

    var summaryRow = leadState.summaryRunning
      ? '<div class="ho-summary-status">' +
          '<b>Summary in progress</b>' +
          '<span class="muted">Waiting for lead to update <code>handoff.md</code>…</span>' +
          '<div class="prog"><div class="fill" style="width:40%"></div></div>' +
          '<span class="mono">18s / 45s</span>' +
          '<span class="faint">(includes queue wait)</span>' +
          '<span class="grow"></span>' +
          '<button class="btn sm" type="button" data-lead-skip-sum>Skip summary &amp; switch now</button>' +
        '</div>'
      : '<div class="ho-carry-item' + (leadState.leadPaused ? ' disabled' : '') + '" data-toggle-lead-sum>' +
          '<span class="check' + (leadState.summarize && !leadState.leadPaused ? ' on' : '') + '">' + (leadState.summarize && !leadState.leadPaused ? '✓' : '') + '</span>' +
          '<div class="body">' +
            '<span>Ask current orchestrator for a summary first <span class="faint xs">(bounded 45s timeout)</span></span>' +
            '<span class="sub">' + (leadState.leadPaused ? esc(leadState.leadPauseWhy) : 'Runs only while lead is alive, awake, and unpaused. If the 45s timer elapses, switch continues using floor files.') + '</span>' +
          '</div>' +
        '</div>';

    document.getElementById('lead-stage').innerHTML =
      '<div class="dialog ho-dialog">' +
        '<div class="dialog-head">' +
          '<span class="tag lead">lead</span>' +
          '<h3 class="grow">Continue on another model</h3>' +
          '<span class="faint xs mono">current: claude / claude-opus-5-5</span>' +
        '</div>' +
        '<div class="dialog-body">' +
          '<div class="field">' +
            '<label>Choose target provider &amp; model <span class="faint xs">(live usage-limit meters)</span></label>' +
            '<div class="ho-cand-list">' + candListHtml + '</div>' +
          '</div>' +
          blockWarn +
          summaryRow +
          '<div class="field">' +
            '<label>Optional continuation note</label>' +
            '<textarea class="textarea" rows="2" style="min-height:58px" id="lead-note-inp" placeholder="Add context or priority instructions for the resumed orchestrator…">' + esc(leadState.noteText) + '</textarea>' +
          '</div>' +
          '<div class="ho-split-cards">' +
            '<div class="ho-info-box kept">' +
              '<span class="section-label" style="color:var(--ok)">Stays intact</span>' +
              '<ul>' +
                '<li>ID stays <b>lead</b> &amp; folder <b>agents/lead/</b></li>' +
                '<li><b>memory.md</b>, <b>handoff.md</b>, <b>queue</b>, <b>inbox</b></li>' +
                '<li><b>board.md</b> rights, open cards &amp; running temps</li>' +
                '<li><b>User</b> &amp; <b>Budget</b> pauses preserved</li>' +
              '</ul>' +
            '</div>' +
            '<div class="ho-info-box">' +
              '<span class="section-label">Resets / clears</span>' +
              '<ul>' +
                '<li>Fresh CLI session with app-built <b>handoff-brief.md</b></li>' +
                '<li>Clears <b>Limit</b> &amp; <b>BreakerStop</b> pauses</li>' +
                '<li>Enforces the new provider\'s limit rules immediately</li>' +
              '</ul>' +
            '</div>' +
          '</div>' +
        '</div>' +
        '<div class="dialog-foot">' +
          '<span class="faint xs grow">Non-blocking stop · zero lost queue/inbox items</span>' +
          '<button class="btn" type="button" data-lead-cancel>Cancel</button>' +
          '<button class="btn primary" type="button" data-lead-submit' + (isBlocked || leadState.summaryRunning ? ' disabled' : '') + '>↗ Switch &amp; continue</button>' +
        '</div>' +
      '</div>';
  }

  // =====================================================================
  // 4. WORKER / TEMP HANDOFF MODAL ("Hand off job")
  // =====================================================================
  var WORKER_SCENARIOS = [
    {
      id: 'existing-sleeping-target',
      label: '1 · Worker → Existing agent (Missions/Webhooks + Sleeping target)',
      note: 'Handing off api-dev to ui-dev (currently sleeping). Shows carry-over counts, Missions & Webhooks warning callout listing automations still targeting api-dev, and sleep-interaction notice explaining ui-dev will wake automatically.',
      source: { id: 'api-dev', provider: 'Claude Code', model: 'claude-sonnet-5-5', state: 'paused', stateLabel: 'paused · limit', isTemp: false },
      targetMode: 'existing',
      existingTarget: 'ui-dev',
      carryQueue: true,
      carryCards: true,
      summarize: false,
      noteText: 'Finish VAT rounding edge cases on AMN-41 and push tests green.',
      automations: [
        { kind: 'Mission', name: 'Nightly API schema check', detail: 'every 12h → api-dev' },
        { kind: 'Webhook', name: 'Stripe billing alert', detail: 'POST /hooks/stripe → api-dev' }
      ]
    },
    {
      id: 'new-agent',
      label: '2 · Worker → New agent',
      note: 'Creates a brand-new permanent worker inheriting the folder cwd, sets api-dev handedOffTo = api-dev-2 (not archived), transfers inbox/queue/attachments & open cards via handoff-journal.json.',
      source: { id: 'api-dev', provider: 'Claude Code', model: 'claude-sonnet-5-5', state: 'idle', stateLabel: 'idle', isTemp: false },
      targetMode: 'new',
      newName: 'api-dev-2',
      newProvider: 'antigravity',
      newModel: 'Gemini 4 Hydrogen (High)',
      newRole: 'Backend Developer',
      carryQueue: true,
      carryCards: true,
      summarize: true,
      noteText: 'Pick up AMN-41 and AMN-44 from api-dev.',
      automations: [
        { kind: 'Mission', name: 'Nightly API schema check', detail: 'every 12h → api-dev' }
      ]
    },
    {
      id: 'sleeping-source',
      label: '3 · Sleeping source → Active target',
      note: 'Source ui-dev is sleeping. Handoff does NOT wake ui-dev (summary is skipped automatically, continuation brief is built from floor files), and source stays stopped & marked handed off.',
      source: { id: 'ui-dev', provider: 'Antigravity', model: 'Gemini 4 Hydrogen (High)', state: 'sleeping', stateLabel: '☽ sleeping · asleep 42m', isTemp: false },
      targetMode: 'existing',
      existingTarget: 'lead',
      carryQueue: true,
      carryCards: true,
      summarize: false,
      noteText: 'Take over UI review items while ui-dev stays stopped.',
      automations: []
    },
    {
      id: 'temp-before-done',
      label: '4 · Temp handoff (before done — preserves parent & worktree)',
      note: 'Temps can be handed off ONLY before reporting done (refused once tearing down). Creating a new target inherits parent = lead and transfers worktree.json (branch temp/7f3a) cleanly without teardown.',
      source: { id: 'temp-7f3a', provider: 'Claude Code', model: 'claude-sonnet-5-5', state: 'paused', stateLabel: 'paused · budget', isTemp: true, parent: 'lead', branch: 'temp/7f3a' },
      targetMode: 'new',
      newName: 'temp-7f3a-cont',
      newProvider: 'antigravity',
      newModel: 'Gemini 4 Hydrogen (High)',
      newRole: 'Temp worker (inherits parent: lead)',
      carryQueue: true,
      carryCards: true,
      summarize: false,
      noteText: 'Complete vat_rate migration backfill on branch temp/7f3a and report done to lead.',
      automations: []
    }
  ];

  var EXISTING_TARGETS = [
    { id: 'ui-dev', label: 'ui-dev (Antigravity · ☽ sleeping)', sleeping: true },
    { id: 'qa', label: 'qa (Claude Code · idle)', sleeping: false },
    { id: 'lead', label: 'lead (Orchestrator · idle)', sleeping: false }
  ];

  var curWorkerIdx = 0;
  var workerState = JSON.parse(JSON.stringify(WORKER_SCENARIOS[0]));

  function renderWorkerModal() {
    document.getElementById('sw-worker').innerHTML = WORKER_SCENARIOS.map(function (sc, i) {
      return '<button class="btn sm' + (i === curWorkerIdx ? ' on' : '') + '" data-wsc="' + i + '">' + esc(sc.label) + '</button>';
    }).join('');
    document.getElementById('sw-worker-note').textContent = WORKER_SCENARIOS[curWorkerIdx].note;

    var w = workerState;
    var src = w.source;
    var srcSleeping = src.state === 'sleeping';
    var srcNoSum = srcSleeping || src.state === 'paused';
    var tgtObj = EXISTING_TARGETS.find(function (t) { return t.id === w.existingTarget; }) || EXISTING_TARGETS[0];
    var tgtSleeping = w.targetMode === 'existing' && tgtObj.sleeping;

    var targetForm = w.targetMode === 'existing'
      ? '<div class="field">' +
          '<label>Existing target agent <span class="faint xs">(includes <code>lead</code>)</span></label>' +
          '<select class="select" id="w-existing-sel">' +
            EXISTING_TARGETS.map(function (t) {
              return '<option value="' + esc(t.id) + '"' + (t.id === w.existingTarget ? ' selected' : '') + '>' + esc(t.label) + '</option>';
            }).join('') +
          '</select>' +
        '</div>'
      : '<div class="grid-2">' +
          '<div class="field"><label>New agent name</label><input class="input mono" value="' + esc(w.newName || 'api-dev-2') + '" id="w-new-name"></div>' +
          '<div class="field"><label>Role</label><input class="input" value="' + esc(w.newRole || 'Backend Developer') + '"></div>' +
          '<div class="field"><label>Provider</label><select class="select"><option selected>antigravity</option><option>claude</option><option>opencode</option></select></div>' +
          '<div class="field"><label>Model <span class="lm-tag ok" style="margin-left:4px">18% used</span></label><select class="select"><option selected>Gemini 4 Hydrogen (High)</option><option>Gemini 4 Neon (High)</option></select></div>' +
        '</div>';

    var tempBanner = src.isTemp
      ? '<div class="callout info"><span>⎇</span><span><b>Temp handoff (before done):</b> Target inherits <code>parent: ' + esc(src.parent) + '</code>' +
        (w.targetMode === 'new'
          ? ' and transfers git worktree <code>' + esc(src.branch) + '</code> cleanly without tearing it down.'
          : ' — continuation brief instructs <b>' + esc(tgtObj.id) + '</b> to report final completion to <code>' + esc(src.parent) + '</code>.') +
        ' <span class="faint">(Handoff is refused once a temp reports done.)</span></span></div>'
      : '';

    var autoWarn = w.automations.length
      ? '<div class="ho-auto-warn">' +
          '<div class="hd"><span style="color:var(--warn)">⚠</span><span class="grow">Automations still targeting ' + esc(src.id) + ' (' + w.automations.length + ')</span><a class="btn sm" href="automations.html">Review in Automations →</a></div>' +
          '<div class="ho-auto-list">' +
            w.automations.map(function (a) {
              return '<div class="ho-auto-row"><span class="tag">' + esc(a.kind) + '</span><b>' + esc(a.name) + '</b><span class="faint mono">' + esc(a.detail) + '</span></div>';
            }).join('') +
          '</div>' +
          '<span class="muted">Handoff stops and marks <code>' + esc(src.id) + '</code> as handed off; update these automations on the Automations screen if you want future triggers sent to the new target.</span>' +
        '</div>'
      : '';

    var sleepMsgs = [];
    if (srcSleeping) sleepMsgs.push('<b>Sleeping source stays asleep:</b> ' + esc(src.id) + ' will NOT be woken (summary skipped; brief built from floor files).');
    if (tgtSleeping) sleepMsgs.push('<b>Sleeping target wakes automatically:</b> ' + esc(tgtObj.id) + ' will be woken to receive the transferred work.');
    if (!sleepMsgs.length) sleepMsgs.push('<b>Sleep interaction:</b> a sleeping source always stays asleep; a sleeping target wakes automatically on handoff.');

    var sleepNotice = '<div class="ho-sleep-note"><span class="ic">☽</span><div class="col gap-1">' +
      sleepMsgs.map(function (m) { return '<span>' + m + '</span>'; }).join('') +
    '</div></div>';

    document.getElementById('worker-stage').innerHTML =
      '<div class="dialog ho-dialog">' +
        '<div class="dialog-head">' +
          '<span class="badge state-handoff">↗ Hand off job</span>' +
          '<h3 class="grow">Hand off ' + esc(src.id) + '</h3>' +
          '<span class="tag' + (src.isTemp ? ' temp' : '') + '">' + esc(src.stateLabel) + '</span>' +
        '</div>' +
        '<div class="dialog-body">' +
          tempBanner +
          '<div class="row" style="justify-content:space-between;flex-wrap:wrap">' +
            '<span class="label">Hand off to</span>' +
            '<div class="seg sm">' +
              '<button type="button" class="' + (w.targetMode === 'existing' ? 'on' : '') + '" data-w-tmode="existing">Existing agent</button>' +
              '<button type="button" class="' + (w.targetMode === 'new' ? 'on' : '') + '" data-w-tmode="new">New agent</button>' +
            '</div>' +
          '</div>' +
          targetForm +
          '<div class="field">' +
            '<label>Carry over</label>' +
            '<div class="ho-carry-list">' +
              '<div class="ho-carry-item" data-w-toggle="carryQueue">' +
                '<span class="check' + (w.carryQueue ? ' on' : '') + '">' + (w.carryQueue ? '✓' : '') + '</span>' +
                '<div class="body"><span><b>Queue &amp; inbox</b> (3 queued prompts, 2 inbox messages, 1 attachment)</span>' +
                '<span class="sub">Moves eligible <code>Queued</code> items &amp; rewrites attachment paths atomically. In-flight <code>Delivering</code>, <code>Brief</code>, <code>Clear</code>, and <code>Meeting</code> items are never moved.</span></div>' +
              '</div>' +
              '<div class="ho-carry-item" data-w-toggle="carryCards">' +
                '<span class="check' + (w.carryCards ? ' on' : '') + '">' + (w.carryCards ? '✓' : '') + '</span>' +
                '<div class="body"><span><b>Open cards &amp; open questions</b> (2 open cards: AMN-41, AMN-44 · 1 open Ask me)</span>' +
                '<span class="sub">Reassigns open cards &amp; routes future <code>humanQA</code> answers to target. Completed <code>done</code> cards keep <code>' + esc(src.id) + '</code> as assignee.</span></div>' +
              '</div>' +
              '<div class="ho-carry-item' + (srcNoSum ? ' disabled' : '') + '" data-w-toggle="summarize">' +
                '<span class="check' + (w.summarize && !srcNoSum ? ' on' : '') + '">' + (w.summarize && !srcNoSum ? '✓' : '') + '</span>' +
                '<div class="body"><span><b>Ask ' + esc(src.id) + ' for a summary first</b> <span class="faint xs">(optional · 45s cap)</span></span>' +
                '<span class="sub">' + (srcNoSum ? 'Disabled while source is paused or sleeping — app-built continuation brief from handoff.md, memory.md &amp; activity.jsonl is always included.' : 'Requests a quick handoff.md update before stopping source.') + '</span></div>' +
              '</div>' +
            '</div>' +
          '</div>' +
          autoWarn +
          sleepNotice +
          '<div class="field">' +
            '<label>Continuation brief note <span class="faint xs">(written to target\'s handoff-from-' + esc(src.id) + '.md)</span></label>' +
            '<textarea class="textarea" rows="2" style="min-height:56px">' + esc(w.noteText) + '</textarea>' +
          '</div>' +
        '</div>' +
        '<div class="dialog-foot">' +
          '<span class="faint xs grow">Source stops &amp; is marked <code>↗ handed off</code> (not archived). Crash-safe journaled.</span>' +
          '<button class="btn" type="button" data-worker-cancel>Cancel</button>' +
          '<button class="btn primary" type="button" data-worker-submit>↗ Hand off job</button>' +
        '</div>' +
      '</div>';
  }

  // =====================================================================
  // 5. FLOOR & DETAIL ROW: HANDED-OFF SOURCE + MANUAL START CONFIRM
  // =====================================================================
  var hoFloor = {
    selected: 'api-dev',
    confirmStartId: null,
    agents: [
      { id: 'lead', av: 'LD', kind: 'lead', provider: 'antigravity', model: 'Gemini 4 Neon (High)', state: 'idle', sub: 'Switched from claude-opus-5-5 · 12m ago', queue: 0 },
      { id: 'api-dev', av: 'AD', kind: 'worker', provider: 'claude', model: 'claude-sonnet-5-5', state: 'handed-off', handedOffTo: 'api-dev-2', handedOffAt: '14:05', sub: 'Stopped & marked handed off (not archived)', queue: 0 },
      { id: 'api-dev-2', av: 'A2', kind: 'worker', provider: 'antigravity', model: 'Gemini 4 Hydrogen (High)', state: 'active', handedOffFrom: 'api-dev', sub: 'Continuing AMN-41 from api-dev · Edit tax.rs', queue: 2 },
      { id: 'qa', av: 'QA', kind: 'worker', provider: 'claude', model: 'claude-sonnet-5-5', state: 'sleeping', sleepSub: 'asleep 24m', sub: 'Sleeping manually', queue: 0 }
    ]
  };

  function renderHoFloor() {
    var sel = hoFloor.agents.find(function (a) { return a.id === hoFloor.selected; }) || hoFloor.agents[0];
    var confirmAg = hoFloor.confirmStartId ? hoFloor.agents.find(function (a) { return a.id === hoFloor.confirmStartId; }) : null;
    var startAllN = hoFloor.agents.filter(function (a) { return a.state === 'sleeping'; }).length;

    function badgeFor(a) {
      if (a.state === 'handed-off') {
        return '<span class="row gap-1" style="flex-wrap:nowrap">' +
          '<span class="badge state-handoff" title="Stopped & marked handed off (excluded from Start all and auto-start; not archived)">↗ handed off</span>' +
          '<span class="handoff-to">to <button class="handoff-link" type="button" data-jump-agent="' + esc(a.handedOffTo) + '">' + esc(a.handedOffTo) + '</button></span>' +
        '</span>';
      }
      if (a.state === 'sleeping') {
        return '<span class="row gap-1"><span class="badge state-sleep"><span class="moon">☽</span>sleeping</span><span class="sleep-sub">' + esc(a.sleepSub) + '</span></span>';
      }
      if (a.state === 'active') return '<span class="badge state-active"><span class="dot"></span>active</span>';
      return '<span class="badge state-idle"><span class="dot"></span>idle</span>';
    }

    var rowsHtml = hoFloor.agents.map(function (a) {
      var cls = ['click'];
      if (a.id === sel.id) cls.push('selected');
      if (a.state === 'handed-off') cls.push('row-handed-off');
      if (a.state === 'sleeping') cls.push('row-sleeping');
      var tags = '';
      if (a.kind === 'lead') tags += '<span class="tag lead">lead</span>';
      if (a.handedOffFrom) tags += '<span class="tag m23d-tag">from ' + esc(a.handedOffFrom) + '</span>';

      var actHtml = '';
      if (a.state === 'handed-off') {
        actHtml = '<button class="btn sm" type="button" data-ho-start="' + esc(a.id) + '" title="Manual Start prompts confirmation before clearing handedOffTo">▶ Start…</button>';
      } else if (a.state === 'sleeping') {
        actHtml = '<button class="btn sm wake-btn" type="button" data-ho-wake="' + esc(a.id) + '">▶ Start</button>';
      } else if (a.kind === 'lead') {
        actHtml = '<button class="btn sm handoff-btn" type="button" data-jump-lead>↗ Switch model</button>';
      } else {
        actHtml = '<button class="btn sm handoff-btn" type="button" data-jump-worker>↗ Hand off</button>';
      }

      return '<tr class="' + cls.join(' ') + '" data-ho-sel="' + esc(a.id) + '">' +
        '<td><div class="agent-name"><span class="avatar ' + esc(a.kind) + '">' + esc(a.av) + '</span><b>' + esc(a.id) + '</b>' + tags + '</div></td>' +
        '<td>' + badgeFor(a) + '</td>' +
        '<td class="small muted">' + esc(a.provider) + ' <span class="faint">· ' + esc(a.model) + '</span></td>' +
        '<td class="small muted">' + esc(a.sub) + '</td>' +
        '<td>' + (a.queue ? '<span class="qcount">' + a.queue + '</span>' : '<span class="qcount zero">0</span>') + '</td>' +
        '<td style="text-align:right">' + actHtml + '</td>' +
      '</tr>';
    }).join('');

    var detailPane = sel.state === 'handed-off'
      ? '<div class="detail-head-bar">' +
          '<span class="avatar">' + esc(sel.av) + '</span>' +
          '<b>' + esc(sel.id) + '</b>' +
          badgeFor(sel) +
          '<span class="faint xs">handed off at ' + esc(sel.handedOffAt) + ' · not archived</span>' +
          '<span class="grow"></span>' +
          '<button class="btn sm" type="button" data-jump-agent="' + esc(sel.handedOffTo) + '">Open ' + esc(sel.handedOffTo) + ' →</button>' +
          '<button class="btn sm" type="button" data-ho-start="' + esc(sel.id) + '">▶ Start…</button>' +
          '<button class="btn sm ghost" type="button">Archive</button>' +
        '</div>' +
        '<div class="term-sleep-placeholder handoff-ph">' +
          '<div class="sleep-card">' +
            '<div class="sleep-glyph">↗</div>' +
            '<div class="sleep-title">' + esc(sel.id) + ' was handed off to ' + esc(sel.handedOffTo) + '</div>' +
            '<div class="sleep-desc">This agent is stopped and kept on the Floor for history (not archived). It will not auto-start on app restart, limit reset, or <b>Start all</b>. Open <b>' + esc(sel.handedOffTo) + '</b> to follow the active job.</div>' +
            '<div class="sleep-acts">' +
              '<button class="btn primary sm" type="button" data-jump-agent="' + esc(sel.handedOffTo) + '">Open ' + esc(sel.handedOffTo) + ' →</button>' +
              '<button class="btn sm" type="button" data-ho-start="' + esc(sel.id) + '">▶ Start ' + esc(sel.id) + '…</button>' +
            '</div>' +
          '</div>' +
        '</div>'
      : '<div class="detail-head-bar">' +
          '<span class="avatar ' + esc(sel.kind) + '">' + esc(sel.av) + '</span>' +
          '<b>' + esc(sel.id) + '</b>' +
          badgeFor(sel) +
          '<span class="faint mono xs">' + esc(sel.provider) + ' · ' + esc(sel.model) + '</span>' +
          '<span class="grow"></span>' +
          (sel.kind === 'lead'
            ? '<button class="btn sm handoff-btn" type="button" data-jump-lead>↗ Continue on another model</button>'
            : '<button class="btn sm handoff-btn" type="button" data-jump-worker>↗ Hand off job</button>') +
        '</div>' +
        '<div class="terminal" style="height:124px;flex:none">' +
          '<span class="c8">$ ' + esc(sel.provider) + ' --model "' + esc(sel.model) + '"</span>\n' +
          (sel.handedOffFrom ? '<span class="c6">↗ Loaded continuation brief:</span> <span class="c15">agents/' + esc(sel.id) + '/handoff-from-' + esc(sel.handedOffFrom) + '.md</span>\n' : '') +
          '<span class="c2">✓</span> ' + esc(sel.sub) + '\n<span class="cursor"></span>' +
        '</div>';

    var confirmModal = confirmAg
      ? '<div class="wf-scrim">' +
          '<div class="dialog ho-dialog-sm">' +
            '<div class="dialog-head">' +
              '<span class="badge state-handoff">↗ Handed-off agent</span>' +
              '<h3 class="grow">Start ' + esc(confirmAg.id) + '?</h3>' +
              '<button class="btn ghost sm" type="button" data-ho-confirm-close>✕</button>' +
            '</div>' +
            '<div class="dialog-body">' +
              '<div class="callout warn">' +
                '<span>⚠</span>' +
                '<span>Starting <b>' + esc(confirmAg.id) + '</b> clears its handed-off mark (<code>handedOffTo: ' + esc(confirmAg.handedOffTo) + '</code>). Continue only if you want both agents able to run without duplicating work.</span>' +
              '</div>' +
              '<span class="small muted">Already transferred inbox items, queued prompts, and open cards stay with <b>' + esc(confirmAg.handedOffTo) + '</b>.</span>' +
            '</div>' +
            '<div class="dialog-foot">' +
              '<span class="grow"></span>' +
              '<button class="btn" type="button" data-ho-confirm-close>Cancel</button>' +
              '<button class="btn primary" type="button" data-ho-confirm-ok="' + esc(confirmAg.id) + '">▶ Start &amp; clear mark</button>' +
            '</div>' +
          '</div>' +
        '</div>'
      : '';

    document.getElementById('ho-floor-stage').innerHTML =
      '<div class="app-mock" style="position:relative">' +
        '<div class="app-mock-head">' +
          '<b>Floor · invoice-service</b>' +
          '<span class="faint xs">1 handed off (excluded from Start all) · ' + startAllN + ' sleeping</span>' +
          '<span class="grow"></span>' +
          (startAllN > 0
            ? '<button class="btn sm wake-btn" type="button" data-ho-start-all title="Wakes sleeping permanent agents only; skips api-dev (handed off)">▶ Start all (' + startAllN + ')</button>'
            : '<span class="faint xs">Start all skips handed-off agents</span>') +
        '</div>' +
        '<table class="table">' +
          '<thead><tr><th>Agent</th><th>State</th><th>Provider / Model</th><th>Status</th><th>Queue</th><th style="text-align:right">Action</th></tr></thead>' +
          '<tbody>' + rowsHtml + '</tbody>' +
        '</table>' +
        detailPane +
        confirmModal +
      '</div>';
  }

  // =====================================================================
  // Delegated events
  // =====================================================================
  document.addEventListener('click', function (e) {
    var ct = e.target.closest('[data-clear-toast]');
    if (ct) { showToast(ct.dataset.clearToast, ''); return; }

    var bs = e.target.closest('[data-bstate]');
    if (bs) {
      curBannerIdx = parseInt(bs.dataset.bstate, 10);
      renderBanners();
      return;
    }

    if (e.target.closest('#chk-show-idx') || (e.target.closest('label') && e.target.closest('label').querySelector('#chk-show-idx'))) {
      showOptionIndices = !showOptionIndices;
      var c = document.getElementById('chk-show-idx');
      if (c) {
        c.classList.toggle('on', showOptionIndices);
        c.textContent = showOptionIndices ? '✓' : '';
      }
      renderBanners();
      return;
    }

    if (e.target.closest('[data-jump-lead]')) {
      document.getElementById('lead-modal').scrollIntoView({ behavior: 'smooth', block: 'start' });
      showToast('lead-toast', 'Opened "Continue on another model" modal from banner / header action.', 'ok');
      return;
    }
    if (e.target.closest('[data-jump-worker]')) {
      document.getElementById('worker-modal').scrollIntoView({ behavior: 'smooth', block: 'start' });
      showToast('worker-toast', 'Opened "Hand off job" modal.', 'ok');
      return;
    }

    var bo = e.target.closest('[data-banner-opt]');
    if (bo) {
      showToast('lead-toast', 'Banner option "' + bo.dataset.bannerOpt + '" keeps its exact legacy index & behaviour.');
      return;
    }

    var grfb = e.target.closest('[data-grfb]');
    if (grfb) {
      curGrFbIdx = parseInt(grfb.dataset.grfb, 10);
      grFbMode = GR_FB_STATES[curGrFbIdx].mode;
      renderGrFallback();
      return;
    }

    var fbm = e.target.closest('[data-fb-mode]');
    if (fbm) {
      grFbMode = fbm.dataset.fbMode;
      renderGrFallback();
      return;
    }

    var lsc = e.target.closest('[data-lsc]');
    if (lsc) {
      curLeadIdx = parseInt(lsc.dataset.lsc, 10);
      leadState = JSON.parse(JSON.stringify(LEAD_SCENARIOS[curLeadIdx]));
      showToast('lead-toast', '');
      renderLeadModal();
      return;
    }

    var pick = e.target.closest('[data-pick-cand]');
    if (pick) {
      leadState.selectedCand = pick.dataset.pickCand;
      renderLeadModal();
      return;
    }

    if (e.target.closest('[data-toggle-lead-sum]') && !leadState.leadPaused) {
      leadState.summarize = !leadState.summarize;
      renderLeadModal();
      return;
    }

    if (e.target.closest('[data-lead-skip-sum]')) {
      leadState.summaryRunning = false;
      renderLeadModal();
      showToast('lead-toast', 'Skipped summary wait — switched lead to antigravity / Gemini 4 Neon (High) with app-built handoff-brief.md.', 'ok');
      return;
    }

    if (e.target.closest('[data-lead-submit]')) {
      var cand = LEAD_CANDIDATES.find(function (c) { return c.id === leadState.selectedCand; });
      showToast('lead-toast', 'Switched lead → ' + cand.provider + ' / ' + cand.model + ' (kept id lead, memory, queue, inbox & User/Budget pauses; cleared Limit & BreakerStop).', 'ok');
      return;
    }
    if (e.target.closest('[data-lead-cancel]')) {
      showToast('lead-toast', 'Cancelled — current lead left untouched.');
      return;
    }

    var wsc = e.target.closest('[data-wsc]');
    if (wsc) {
      curWorkerIdx = parseInt(wsc.dataset.wsc, 10);
      workerState = JSON.parse(JSON.stringify(WORKER_SCENARIOS[curWorkerIdx]));
      showToast('worker-toast', '');
      renderWorkerModal();
      return;
    }

    var wt = e.target.closest('[data-w-tmode]');
    if (wt) {
      workerState.targetMode = wt.dataset.wTmode;
      renderWorkerModal();
      return;
    }

    var wchk = e.target.closest('[data-w-toggle]');
    if (wchk) {
      var key = wchk.dataset.wToggle;
      if (key === 'summarize' && (workerState.source.state === 'sleeping' || workerState.source.state === 'paused')) return;
      workerState[key] = !workerState[key];
      renderWorkerModal();
      return;
    }

    if (e.target.closest('[data-worker-submit]')) {
      var targetName = workerState.targetMode === 'existing' ? workerState.existingTarget : (workerState.newName || 'api-dev-2');
      showToast('worker-toast', 'Journaled handoff complete: ' + workerState.source.id + ' stopped & marked "↗ handed off to ' + targetName + '" (not archived).', 'ok');
      return;
    }
    if (e.target.closest('[data-worker-cancel]')) {
      showToast('worker-toast', 'Handoff cancelled — no files or cards moved.');
      return;
    }

    var jumpAg = e.target.closest('[data-jump-agent]');
    if (jumpAg) {
      e.stopPropagation();
      hoFloor.selected = jumpAg.dataset.jumpAgent;
      renderHoFloor();
      showToast('ho-floor-toast', 'Jumped to handoff target "' + jumpAg.dataset.jumpAgent + '".', 'ok');
      return;
    }

    var hoStart = e.target.closest('[data-ho-start]');
    if (hoStart) {
      e.stopPropagation();
      hoFloor.confirmStartId = hoStart.dataset.hoStart;
      renderHoFloor();
      return;
    }

    if (e.target.closest('[data-ho-confirm-close]')) {
      hoFloor.confirmStartId = null;
      renderHoFloor();
      return;
    }

    var hoOk = e.target.closest('[data-ho-confirm-ok]');
    if (hoOk) {
      var id = hoOk.dataset.hoConfirmOk;
      var ag = hoFloor.agents.find(function (a) { return a.id === id; });
      hoFloor.confirmStartId = null;
      if (ag) {
        ag.state = 'idle';
        ag.handedOffTo = null;
        ag.sub = 'Manually restarted · handed-off mark cleared';
      }
      renderHoFloor();
      showToast('ho-floor-toast', 'Started ' + id + ' and cleared its handedOffTo mark.', 'ok');
      return;
    }

    var hoWake = e.target.closest('[data-ho-wake]');
    if (hoWake) {
      e.stopPropagation();
      var wag = hoFloor.agents.find(function (a) { return a.id === hoWake.dataset.hoWake; });
      if (wag) { wag.state = 'idle'; wag.sleepSub = ''; wag.sub = 'Woke from sleep'; }
      renderHoFloor();
      return;
    }

    if (e.target.closest('[data-ho-start-all]')) {
      hoFloor.agents.forEach(function (a) {
        if (a.state === 'sleeping') { a.state = 'idle'; a.sleepSub = ''; a.sub = 'Woke via Start all'; }
      });
      renderHoFloor();
      showToast('ho-floor-toast', 'Start all woke sleeping permanent agents (skipped api-dev because it is handed off).', 'ok');
      return;
    }

    var hoSel = e.target.closest('tr[data-ho-sel]');
    if (hoSel) {
      hoFloor.selected = hoSel.dataset.hoSel;
      renderHoFloor();
      return;
    }
  });

  document.addEventListener('change', function (e) {
    if (e.target && e.target.id === 'w-existing-sel') {
      workerState.existingTarget = e.target.value;
      renderWorkerModal();
    }
  });

  // Initial renders
  renderBanners();
  renderGrFallback();
  renderLeadModal();
  renderWorkerModal();
  renderHoFloor();
})();
