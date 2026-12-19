// M24.3 mockup script (AMN-77): Folder in its own window (all 9 states from review-m24-scope.md §4.4).
(function () {
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;')
      .replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  var STATES = {
    tabMenu: {
      label: '1 · Per-tab menu',
      note: 'Right-click any tab (or click its ⋯ trigger) to open the new per-tab menu: Move to new window, Close tab · Ctrl+W, Copy folder path, Show in Explorer. Click "Move to new window" to jump to State 2.'
    },
    afterMove: {
      label: '2 · Main after move',
      note: '"invoice-service" left the main tab strip, while "4 of 20 tabs" stays unchanged (engine tab list is truth). A title-bar chip "1 folder in another window" brings it to front.'
    },
    floorWin: {
      label: '3 · Floor window',
      note: 'Reduced floor window for "invoice-service": OS title "<folder> — Agent Monitor", no tab bar, working/idle mark, workflow flag, "Move back to main window", "Open in main window ▸", agent list, terminal & composer.'
    },
    narrow: {
      label: '4 · Floor window (narrow)',
      note: 'Narrow floor window (460 px): header controls wrap cleanly, agent rows stay legible, and the M23a composer wraps into its narrow layout with no clipping.'
    },
    multi: {
      label: '5 · 2 floor windows + main',
      note: 'Desktop diagram: Main window (2 visible tabs + "2 folders in other windows" chip) alongside two independent floor windows. Keys, drops, voice and terminal snapshots (floor, agent) never cross windows.'
    },
    rejoin: {
      label: '6 · Rejoin on close',
      note: 'Closing the "invoice-service" floor window puts it back in its exact original slot (#2, between mobile-app and data-pipeline), brings it to front, and highlights the tab for 2 s while agents keep running.'
    },
    quitDialog: {
      label: '7 · Quit main window dialog',
      note: 'Closing the main window while 2 floor windows are open asks once before quitting everything (a running recording still asks first per M10-F03).'
    },
    nextStart: {
      label: '8 · Next app start',
      note: 'After a restart, all 4 folders return as tabs in one main window in the exact saved order. Each folder\'s moved-window size and screen place stay saved for the next time you move it.'
    },
    recording: {
      label: '9 · Recording in floor window',
      note: 'When a meeting is recording in a moved folder, the M10 recording bar shows inside that floor window. Closing the floor window keeps the recording running as the folder rejoins the main window.'
    }
  };

  var ALL_TABS = [
    { id: 'mob',  name: 'mobile-app',      path: 'D:\\Koding\\mobile-app',      working: false, wf: 'none',    ask: 0, unread: 0 },
    { id: 'inv',  name: 'invoice-service', path: 'D:\\Koding\\invoice-service', working: true,  wf: 'missing', ask: 1, unread: 2 },
    { id: 'data', name: 'data-pipeline',   path: 'D:\\Koding\\data-pipeline',   working: false, wf: 'none',    ask: 0, unread: 0 },
    { id: 'docs', name: 'docs-site',       path: 'D:\\Koding\\docs-site',       working: true,  wf: 'none',    ask: 0, unread: 1 }
  ];

  var FLOOR_AGENTS = [
    { id: 'lead', init: 'LD', kind: 'lead', name: 'lead', prov: 'Claude Code · Opus 5.5', st: 'active', q: '0',
      term: '<span class="c6 b">claude</span> <span class="c8">D:\\Koding\\invoice-service</span>\n<span class="c2">●</span> Reading <b>AGENTS.md</b> and dispatching api-dev on INV-14…\n<span class="c8">❯</span> <span class="cursor"></span>' },
    { id: 'api', init: 'AD', kind: 'agent', name: 'api-dev', prov: 'Antigravity · Sonnet 5.5', st: 'active', q: '2',
      term: '<span class="c5 b">agy</span> <span class="c8">D:\\Koding\\invoice-service</span>\n<span class="c2">●</span> Running <b>cargo test -p billing-core</b> (18 passed)…\n<span class="c8">❯</span> <span class="cursor"></span>' },
    { id: 't1', init: 'T1', kind: 'temp', name: 'temp-7f3a', prov: 'Claude Code · Sonnet 5.5', st: 'idle', q: '0',
      term: '<span class="c6 b">claude</span> <span class="c8">worktree temp/7f3a</span>\n<span class="c2">✓</span> Migration check finished. Waiting for next prompt.\n<span class="c8">❯</span> <span class="cursor"></span>' }
  ];

  var state = {
    preset: 'tabMenu',
    selectedAgent: 'lead',
    openInMainMenu: false,
    movedChipMenu: false,
    rejoinFlash: true,
    rejoinTimer: null
  };

  function tabEl(t, active, opts) {
    opts = opts || {};
    var hl = opts.rejoinHl ? ' rejoin-hl' : '';
    var menuHtml = opts.showMenu
      ? '<div class="menu" style="top:36px;left:0;min-width:236px">' +
          '<div class="mlabel">' + esc(t.name) + '</div>' +
          '<div class="mi" data-jump="afterMove"><span class="grow"><b>Move to new window</b></span><span class="faint xs">⧉</span></div>' +
          '<div class="mi"><span class="grow">Close tab</span><span class="kbd">Ctrl+W</span></div>' +
          '<div class="msep"></div>' +
          '<div class="mi"><span class="grow">Copy folder path</span></div>' +
          '<div class="mi"><span class="grow">Show in Explorer</span></div>' +
        '</div>'
      : '';

    return '<div class="ft23' + (active ? ' active' : '') + hl + '" style="overflow:visible">' +
      '<div class="ft23-accent"></div>' +
      '<div class="ft23-in">' +
        '<span class="ft23-name">' + esc(t.name) + '</span>' +
        (t.working ? '<span class="tb work">● working</span>' : '<span class="tb idle">idle</span>') +
        (t.wf === 'missing' ? '<span class="tb wf-miss" title="No CLAUDE.md or AGENTS.md in this folder">⚑</span>' : '') +
        (t.ask + t.unread > 0 ? '<span class="tb notify-accent">' + (t.ask + t.unread) + '</span>' : '') +
        (opts.showDots ? '<button class="ft23-dots' + (opts.showMenu ? ' on' : '') + '" type="button" title="Tab menu (or right-click)">⋯</button>' : '') +
        '<button class="ft23-x" type="button" title="Close tab (Ctrl+W)">✕</button>' +
      '</div>' +
      menuHtml +
    '</div>';
  }

  function renderMainWindow(opts) {
    var visibleTabs = opts.visibleTabs || ALL_TABS;
    var activeId = opts.activeId || visibleTabs[0].id;
    var movedList = opts.movedList || [];
    var chipText = movedList.length === 1
      ? '1 folder in another window'
      : movedList.length + ' folders in other windows';

    var chipMenu = state.movedChipMenu && movedList.length
      ? '<div class="menu" style="min-width:260px">' +
          '<div class="mlabel">Open in other windows</div>' +
          movedList.map(function (m) {
            return '<div class="mi" data-jump="floorWin"><span class="grow"><b>' + esc(m.name) + '</b></span><span class="tb ' + (m.working ? 'work' : 'idle') + '">' + (m.working ? '● working' : 'idle') + '</span><span class="faint xs">Focus ↗</span></div>';
          }).join('') +
        '</div>'
      : '';

    return '<div class="app-mock" style="position:relative;overflow:visible">' +
      '<div class="app-mock-title">' +
        '<span class="brand-mark" style="width:16px;height:16px;font-size:9px">AM</span>' +
        '<b>Agent Monitor</b>' +
        '<span class="vsep" style="height:14px"></span>' +
        (movedList.length
          ? '<div class="menu-anchor left">' +
              '<button class="moved-chip" type="button" data-act="toggle-moved-chip"><span class="dot"></span>' + esc(chipText) + '</button>' +
              chipMenu +
            '</div>'
          : '<span class="faint xs">Main window</span>') +
        '<span class="win-btns"><span>—</span><span>▢</span><span style="color:var(--text-muted)">✕</span></span>' +
      '</div>' +
      '<div class="ftabs-m23" style="overflow:visible">' +
        '<div class="ftstrip" style="overflow:visible">' +
          visibleTabs.map(function (t) {
            return tabEl(t, t.id === activeId, {
              showDots: opts.showDots,
              showMenu: opts.menuTabId === t.id,
              rejoinHl: opts.rejoinTabId === t.id && state.rejoinFlash
            });
          }).join('') +
        '</div>' +
        '<button class="ftab-add" type="button">＋</button>' +
        '<span class="grow"></span>' +
        '<span class="faint xs" style="align-self:center;padding-right:8px;white-space:nowrap">' + ALL_TABS.length + ' of 20 tabs</span>' +
      '</div>' +
      '<div style="display:grid;grid-template-columns:172px minmax(0,1fr);min-height:220px">' +
        '<div class="sidebar" style="min-height:220px">' +
          '<div class="nav-item active"><span class="glyph">▦</span><span class="grow">Floor</span></div>' +
          '<div class="nav-item"><span class="glyph">▤</span><span class="grow">Board</span></div>' +
          '<div class="nav-item"><span class="glyph">?</span><span class="grow">Ask me</span></div>' +
          '<div class="nav-item"><span class="glyph">✉</span><span class="grow">Chat</span></div>' +
          '<div class="nav-item"><span class="glyph">⚙</span><span class="grow">Settings</span></div>' +
        '</div>' +
        '<div class="col gap-3" style="padding:var(--sp-4);background:var(--bg-surface)">' +
          '<div class="row">' +
            '<h3 class="grow">' + esc(opts.bodyHeading || 'Agents') + '</h3>' +
            (opts.extraAction || '') +
          '</div>' +
          '<span class="muted small">' + esc(opts.bodySub || 'Floor content for the active tab in the main window.') + '</span>' +
          (opts.captionHtml || '') +
        '</div>' +
      '</div>' +
      (opts.modalHtml || '') +
    '</div>';
  }

  function renderFloorWindow(opts) {
    opts = opts || {};
    var narrow = !!opts.narrow;
    var recording = !!opts.recording;
    var sel = FLOOR_AGENTS.find(function (a) { return a.id === state.selectedAgent; }) || FLOOR_AGENTS[0];

    var openMainDropdown = state.openInMainMenu
      ? '<div class="menu" style="min-width:210px">' +
          '<div class="mlabel">Open in main window</div>' +
          '<div class="mi" data-act="close-open-main"><span class="grow">Task board</span></div>' +
          '<div class="mi" data-act="close-open-main"><span class="grow">Ask me (1 open)</span></div>' +
          '<div class="mi" data-act="close-open-main"><span class="grow">Shared chat (2 unread)</span></div>' +
          '<div class="mi" data-act="close-open-main"><span class="grow">Memory &amp; Skills</span></div>' +
          '<div class="mi" data-act="close-open-main"><span class="grow">Guardrails &amp; Limits</span></div>' +
          '<div class="mi" data-act="close-open-main"><span class="grow">Meetings</span></div>' +
          '<div class="msep"></div>' +
          '<div class="mi" data-act="close-open-main"><span class="grow">Settings &amp; Providers</span></div>' +
        '</div>'
      : '';

    var recBar = recording
      ? '<div class="mt-recbar" style="flex-wrap:wrap">' +
          '<span class="mt-recdot"></span>' +
          '<span class="mt-reclabel">REC</span>' +
          '<span class="mt-time">04:12</span>' +
          '<span class="mt-rectitle">Sprint planning</span>' +
          '<span class="mt-lvl">Mic <span class="track"><span class="fill" style="width:54%"></span></span></span>' +
          '<span class="grow"></span>' +
          '<button class="btn sm" type="button">Mute</button>' +
          '<button class="btn sm mt-stop" type="button">■ Stop</button>' +
        '</div>'
      : '';

    var barClass = narrow ? 'm23-bar w-narrow' : 'm23-bar w-wide';

    return '<div class="floor-win" style="' + (narrow ? 'width:460px' : 'width:100%') + ';overflow:visible">' +
      '<div class="floor-win-title">' +
        '<span class="brand-mark" style="width:16px;height:16px;font-size:9px">AM</span>' +
        '<b>invoice-service — Agent Monitor</b>' +
        '<span class="faint mono xs ellipsis" style="margin-left:4px">' + (narrow ? '' : 'D:\\Koding\\invoice-service') + '</span>' +
        '<span class="grow"></span>' +
        '<span class="faint xs" style="margin-right:8px">No tab bar</span>' +
        '<button class="btn ghost sm" style="height:22px;padding:0 6px" type="button" data-jump="rejoin" title="Closing this window returns the folder to the main window">✕</button>' +
      '</div>' +
      recBar +
      '<div class="floor-win-head">' +
        '<b style="font-size:var(--ts-md)">invoice-service</b>' +
        '<span class="tb work">● working</span>' +
        '<span class="tb wf-miss" title="No CLAUDE.md or AGENTS.md in this folder">⚑ No workflow</span>' +
        '<span class="grow"></span>' +
        '<span class="tip-wrap tip-below">' +
          '<button class="btn sm" type="button" data-jump="rejoin">↙ Move back to main window</button>' +
          '<span class="tip-box">Move back to main window: the folder returns to the tab bar; agents keep running.</span>' +
        '</span>' +
        '<div class="menu-anchor">' +
          '<button class="btn sm" type="button" data-act="toggle-open-main">Open in main window ▸</button>' +
          openMainDropdown +
        '</div>' +
      '</div>' +
      '<table class="table"><thead><tr><th>Agent</th>' + (narrow ? '' : '<th>Provider · Model</th>') + '<th>State</th><th>Queue</th></tr></thead><tbody>' +
        FLOOR_AGENTS.map(function (a) {
          return '<tr class="click' + (a.id === sel.id ? ' selected' : '') + '" data-sel-agent="' + a.id + '">' +
            '<td><div class="agent-name"><span class="avatar ' + a.kind + '">' + a.init + '</span><b>' + a.name + '</b>' +
            (a.kind === 'lead' ? '<span class="tag lead">lead</span>' : a.kind === 'temp' ? '<span class="tag temp">temp</span>' : '') + '</div></td>' +
            (narrow ? '' : '<td class="muted small">' + esc(a.prov) + '</td>') +
            '<td><span class="badge state-' + a.st + '"><span class="dot"></span>' + a.st + '</span></td>' +
            '<td><span class="qcount' + (a.q === '0' ? ' zero' : '') + '">' + a.q + '</span></td>' +
          '</tr>';
        }).join('') +
      '</tbody></table>' +
      '<div class="term-bar">' +
        '<span class="avatar ' + sel.kind + '" style="width:20px;height:20px">' + sel.init + '</span>' +
        '<b>' + esc(sel.name) + '</b>' +
        '<span class="badge state-' + sel.st + '"><span class="dot"></span>' + sel.st + '</span>' +
        '<span class="faint mono xs ellipsis">' + esc(sel.prov) + '</span>' +
      '</div>' +
      '<div class="terminal">' + sel.term + '</div>' +
      '<div class="cmp-wrap">' +
        '<div class="cmp">' +
          '<textarea class="cmp-text" rows="1" placeholder="Message ' + esc(sel.name) + '…"></textarea>' +
          '<div class="' + barClass + '">' +
            '<div class="m23-tools">' +
              '<button class="cmp-add" type="button">+ File or image</button>' +
              '<button class="cmp-add" type="button">+ Folder</button>' +
              '<button class="cmp-add" type="button">↺ History</button>' +
            '</div>' +
            '<div class="m23-controls">' +
              '<button class="m23-cancel' + (sel.st === 'active' ? '' : ' disabled') + '" type="button"' + (sel.st === 'active' ? '' : ' disabled') + '>■ Cancel</button>' +
              '<div class="cmp-mode"><button class="on" type="button">Send</button><button type="button">Steer</button></div>' +
              '<button class="btn primary m23-send" type="button">➤ Send</button>' +
            '</div>' +
          '</div>' +
        '</div>' +
      '</div>' +
    '</div>';
  }

  function renderMultiDiagram() {
    return '<div class="desk-stage">' +
      /* Main window */
      '<div class="desk-win">' +
        '<div class="desk-win-bar">' +
          '<span class="brand-mark" style="width:14px;height:14px;font-size:8px">AM</span>' +
          '<b>Agent Monitor</b>' +
          '<span class="moved-chip" style="height:20px;font-size:10px"><span class="dot"></span>2 folders in other windows</span>' +
          '<span class="grow"></span>' +
          '<span class="faint mono">win #1 (main)</span>' +
        '</div>' +
        '<div class="ftabs-m23" style="height:36px">' +
          '<div class="ftstrip">' +
            '<div class="ft23 active" style="width:168px;height:31px"><div class="ft23-accent"></div><div class="ft23-in"><span class="ft23-name">mobile-app</span><span class="tb idle">idle</span></div></div>' +
            '<div class="ft23" style="width:168px;height:31px"><div class="ft23-accent"></div><div class="ft23-in"><span class="ft23-name">data-pipeline</span><span class="tb idle">idle</span></div></div>' +
          '</div>' +
          '<span class="grow"></span>' +
          '<span class="faint xs" style="align-self:center;padding-right:6px">4 of 20 tabs</span>' +
        '</div>' +
        '<div class="desk-win-body">' +
          '<div class="row"><span class="tag">Engine tab order</span><span class="mono">0:mobile-app · <s class="faint">1:invoice-service</s> · 2:data-pipeline · <s class="faint">3:docs-site</s></span></div>' +
          '<div class="row"><span class="tag">Terms key</span><span class="mono">(floor=mobile-app, agent=lead)</span></div>' +
          '<span class="muted">Hosts full sidebar (Board, Ask me, Chat, Memory, Settings, Guardrails) and receives all <b>Open in main window</b> actions.</span>' +
        '</div>' +
      '</div>' +

      /* Two moved floor windows */
      '<div class="desk-stack">' +
        '<div class="desk-win focused">' +
          '<div class="desk-win-bar">' +
            '<span class="brand-mark" style="width:14px;height:14px;font-size:8px">AM</span>' +
            '<b>invoice-service — Agent Monitor</b>' +
            '<span class="grow"></span>' +
            '<span class="tag m24-tag">focused · win #2</span>' +
          '</div>' +
          '<div class="desk-win-body">' +
            '<div class="row"><span class="tb work">● working</span><span class="tb wf-miss">⚑</span><span class="grow"></span><span class="faint">Move back · Open in main ▸</span></div>' +
            '<div class="row"><span class="tag">Terms key</span><span class="mono">(floor=invoice-service, agent=lead)</span></div>' +
            '<span style="color:var(--accent)"><b>Keyboard, file drop &amp; voice routed to win #2 only</b> — never reaches main or win #3.</span>' +
          '</div>' +
        '</div>' +

        '<div class="desk-win">' +
          '<div class="desk-win-bar">' +
            '<span class="brand-mark" style="width:14px;height:14px;font-size:8px">AM</span>' +
            '<b>docs-site — Agent Monitor</b>' +
            '<span class="grow"></span>' +
            '<span class="faint mono">win #3</span>' +
          '</div>' +
          '<div class="desk-win-body">' +
            '<div class="row"><span class="tb work">● working</span><span class="grow"></span><span class="faint">Move back · Open in main ▸</span></div>' +
            '<div class="row"><span class="tag">Terms key</span><span class="mono">(floor=docs-site, agent=lead)</span></div>' +
            '<span class="muted">Saved place &amp; size in <code>window.json</code> under <code>D:\Koding\docs-site</code>.</span>' +
          '</div>' +
        '</div>' +
      '</div>' +
    '</div>';
  }

  function renderStage() {
    var sw = document.getElementById('win-switcher');
    if (sw) {
      sw.innerHTML = Object.keys(STATES).map(function (k) {
        return '<button class="btn sm' + (k === state.preset ? ' on' : '') + '" type="button" data-preset="' + k + '">' + esc(STATES[k].label) + '</button>';
      }).join('');
    }
    var note = document.getElementById('win-note');
    if (note) note.textContent = STATES[state.preset].note;

    var st = document.getElementById('win-stage');
    if (!st) return;

    if (state.preset === 'tabMenu') {
      st.innerHTML = renderMainWindow({
        visibleTabs: ALL_TABS,
        activeId: 'inv',
        showDots: true,
        menuTabId: 'inv',
        bodyHeading: 'invoice-service · Floor',
        bodySub: 'Right-click any tab (or click its ⋯ button) to open the per-tab menu. Clicking "Move to new window" pops this folder out into its own floor window.'
      });
    } else if (state.preset === 'afterMove') {
      st.innerHTML = renderMainWindow({
        visibleTabs: [ALL_TABS[0], ALL_TABS[2], ALL_TABS[3]],
        activeId: 'mob',
        movedList: [ALL_TABS[1]],
        bodyHeading: 'mobile-app · Floor',
        bodySub: 'invoice-service is running in its own window. Notice "4 of 20 tabs" is unchanged, and the title-bar chip "1 folder in another window" brings it to front when clicked.'
      });
    } else if (state.preset === 'floorWin') {
      st.innerHTML = renderFloorWindow({ narrow: false, recording: false });
    } else if (state.preset === 'narrow') {
      st.innerHTML = renderFloorWindow({ narrow: true, recording: false });
    } else if (state.preset === 'multi') {
      st.innerHTML = renderMultiDiagram();
    } else if (state.preset === 'rejoin') {
      st.innerHTML = renderMainWindow({
        visibleTabs: ALL_TABS,
        activeId: 'inv',
        rejoinTabId: 'inv',
        bodyHeading: 'invoice-service · Rejoined main window',
        bodySub: 'When the floor window closed, invoice-service returned to slot #2 (between mobile-app and data-pipeline) and came to front with a 2 s accent highlight. All 3 agents kept running.',
        extraAction: '<button class="btn sm" type="button" data-act="replay-rejoin">Replay 2 s highlight</button>'
      });
    } else if (state.preset === 'quitDialog') {
      var quitModal =
        '<div class="wf-scrim"><div class="dialog narrow">' +
          '<div class="dialog-head">' +
            '<span style="color:var(--warn);font-weight:700">⚠</span>' +
            '<h3 class="grow">Quit Agent Monitor?</h3>' +
          '</div>' +
          '<div class="dialog-body">' +
            '<span class="small">Quit Agent Monitor? 2 folders are open in other windows. Their agents stop, and the folders come back as tabs next time.</span>' +
            '<div class="col gap-1" style="padding:var(--sp-2) var(--sp-3);border:1px solid var(--border);border-radius:var(--r-md);background:var(--bg-app)">' +
              '<span class="xs faint">OPEN IN OTHER WINDOWS</span>' +
              '<div class="row"><b class="small">invoice-service</b><span class="tb work">● working</span><span class="faint xs">2 agents active</span></div>' +
              '<div class="row"><b class="small">docs-site</b><span class="tb work">● working</span><span class="faint xs">1 agent active</span></div>' +
            '</div>' +
          '</div>' +
          '<div class="dialog-foot">' +
            '<span class="grow"></span>' +
            '<button class="btn" type="button" data-jump="afterMove">Cancel</button>' +
            '<button class="btn danger" type="button" data-jump="nextStart">Quit</button>' +
          '</div>' +
        '</div></div>';
      st.innerHTML = renderMainWindow({
        visibleTabs: [ALL_TABS[0], ALL_TABS[2]],
        activeId: 'mob',
        movedList: [ALL_TABS[1], ALL_TABS[3]],
        bodyHeading: 'mobile-app · Floor',
        bodySub: 'User clicked close on the main window while 2 moved floor windows are open.',
        modalHtml: quitModal
      });
    } else if (state.preset === 'nextStart') {
      st.innerHTML = renderMainWindow({
        visibleTabs: ALL_TABS,
        activeId: 'mob',
        bodyHeading: 'Next app start · all tabs restored in order',
        bodySub: 'All 4 folders open as tabs in one main window in the exact saved order (mobile-app, invoice-service, data-pipeline, docs-site). The saved front tab is never a moved folder (G3).',
        captionHtml: '<div class="callout info"><span>ℹ</span><span>Moved windows are not reopened as separate windows on restart (Decision 2). Each folder\'s last moved-window size and screen place stay remembered for the next time you click <b>Move to new window</b> (Decision 3).</span></div>'
      });
    } else if (state.preset === 'recording') {
      st.innerHTML = renderFloorWindow({ narrow: false, recording: true });
    }
  }

  function triggerRejoinFlash() {
    clearTimeout(state.rejoinTimer);
    state.rejoinFlash = true;
    renderStage();
    state.rejoinTimer = setTimeout(function () {
      state.rejoinFlash = false;
      renderStage();
    }, 2000);
  }

  function go(p) {
    state.preset = p;
    state.openInMainMenu = false;
    state.movedChipMenu = false;
    if (p === 'rejoin') { triggerRejoinFlash(); return; }
    renderStage();
  }

  document.addEventListener('click', function (e) {
    var pr = e.target.closest('#win-switcher [data-preset]');
    if (pr) { go(pr.dataset.preset); return; }

    var jmp = e.target.closest('#win-stage [data-jump]');
    if (jmp) { go(jmp.dataset.jump); return; }

    var ag = e.target.closest('#win-stage [data-sel-agent]');
    if (ag) { state.selectedAgent = ag.dataset.selAgent; renderStage(); return; }

    var act = e.target.closest('#win-stage [data-act]');
    if (act) {
      var a = act.dataset.act;
      if (a === 'toggle-open-main') { state.openInMainMenu = !state.openInMainMenu; renderStage(); }
      else if (a === 'close-open-main') { state.openInMainMenu = false; renderStage(); }
      else if (a === 'toggle-moved-chip') { state.movedChipMenu = !state.movedChipMenu; renderStage(); }
      else if (a === 'replay-rejoin') { triggerRejoinFlash(); }
      return;
    }

    if (state.openInMainMenu || state.movedChipMenu) {
      if (!e.target.closest('.menu-anchor')) {
        state.openInMainMenu = false;
        state.movedChipMenu = false;
        renderStage();
      }
    }
  });

  renderStage();
})();
