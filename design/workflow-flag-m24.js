// M24.1 mockup script (AMN-77): workflow detection flag (tab mark, floor banner,
// parent-folder note, dismissed quiet header + "Show again" menu, half-covered reach line,
// narrow wrapping, and 20-tab crowded bar alongside M23.6 working/idle and M17 combined badge).
(function () {
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;')
      .replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  function combineNotify(t) {
    var total = (t.failed || 0) + (t.ask || 0) + (t.unread || 0);
    if (!total) return null;
    var count = total > 99 ? '99+' : String(total);
    var danger = (t.failed || 0) > 0;
    var parts = [];
    if (t.failed) parts.push(t.failed + ' failed');
    if (t.ask) parts.push(t.ask === 1 ? '1 question' : t.ask + ' questions');
    if (t.unread) parts.push(t.unread + ' unread');
    return { danger: danger, text: danger ? '! ' + count : count, tip: parts.join(' · ') };
  }

  function wfTabMark(wf) {
    if (wf === 'missing') {
      return '<span class="tb wf-miss" title="No CLAUDE.md or AGENTS.md in this folder">⚑</span>';
    }
    if (wf === 'partial') {
      return '<span class="tb wf-part" title="CLAUDE.md only · some agents on this floor do not read it">⚑</span>';
    }
    return '';
  }

  function tabBadges(t) {
    if (t.starting) return '<span class="tb-start">starting…</span>';
    var h = '';
    if (t.rec) h += '<span class="tb rec23">● REC ' + esc(t.rec) + '</span>';
    h += t.working ? '<span class="tb work">● working</span>' : '<span class="tb idle">idle</span>';
    h += wfTabMark(t.wf);
    var n = combineNotify(t);
    if (n) h += '<span class="tb ' + (n.danger ? 'notify-danger' : 'notify-accent') + '">' + esc(n.text) + '</span>';
    return h;
  }

  function tabHtml(t, active) {
    var tip = t.name + ' — ' + t.path;
    if (t.wf === 'missing') tip += '\nNo CLAUDE.md or AGENTS.md in this folder';
    if (t.wf === 'partial') tip += '\nCLAUDE.md only · Read by: Claude ✓ · agy ✗ · Codex ✗';
    return '<div class="ft23' + (active ? ' active' : '') + (t.starting ? ' starting' : '') + (t.rec ? ' rec-wide' : '') + '" title="' + esc(tip) + '">' +
      '<div class="ft23-accent"></div>' +
      '<div class="ft23-in">' +
        '<span class="ft23-name">' + esc(t.name) + '</span>' +
        tabBadges(t) +
        '<button class="ft23-x" type="button" title="Close tab (Ctrl+W)">✕</button>' +
      '</div></div>';
  }

  function reachHtml(items) {
    return '<span class="reach-line"><span class="rl-lbl">Read by:</span> ' +
      items.map(function (it) {
        var cls = it.ok === true ? 'ok' : it.ok === false ? 'no' : 'unv';
        var sym = it.ok === true ? '✓' : it.ok === false ? '✗' : '?';
        return '<span class="reach-item ' + cls + '">' + esc(it.name) + ' ' + sym + '</span>';
      }).join('<span class="reach-sep">·</span>') +
    '</span>';
  }

  var STATES = {
    noFile: {
      label: 'No file',
      note: 'No CLAUDE.md, AGENTS.md or .claude\\CLAUDE.md at the folder root. Shows the amber tab mark (with tooltip) and the one-line banner in the floor header.',
      width: '100%',
      folder: 'billing-api',
      path: 'D:\\Projects\\billing-api',
      tabWf: 'missing',
      banner: {
        kind: 'warn',
        main: 'No CLAUDE.md or AGENTS.md in this folder. Agents start without project rules.',
        parent: null,
        reach: null,
        primary: 'Create workflow',
        dismiss: true
      },
      quiet: null,
      dismissed: false,
      agents: [
        { init: 'LD', kind: 'lead', name: 'lead', prov: 'Claude Code · Opus 5.5', st: 'active', q: '0' },
        { init: 'AD', kind: 'agent', name: 'api-dev', prov: 'Antigravity · Sonnet 5.5', st: 'idle', q: '1' }
      ]
    },
    parent: {
      label: 'No file · parent applies',
      note: 'Folder root still has no workflow file, so the flag stays on, plus a second line naming the parent-folder file that Claude still inherits (G1, G7).',
      width: '100%',
      folder: 'billing-api',
      path: 'D:\\Koding\\billing-api',
      tabWf: 'missing',
      banner: {
        kind: 'warn',
        main: 'No CLAUDE.md or AGENTS.md in this folder. Agents start without project rules.',
        parent: 'A parent folder\'s file also applies: D:\\Koding\\CLAUDE.md',
        reach: null,
        primary: 'Create workflow',
        dismiss: true
      },
      quiet: null,
      dismissed: false,
      agents: [
        { init: 'LD', kind: 'lead', name: 'lead', prov: 'Claude Code · Opus 5.5', st: 'active', q: '0' },
        { init: 'AD', kind: 'agent', name: 'api-dev', prov: 'Antigravity · Sonnet 5.5', st: 'idle', q: '0' }
      ]
    },
    dismissed: {
      label: 'Dismissed',
      note: 'Dismissed for this folder (saved in app data, never in the project folder). Tab mark and banner disappear; the floor header keeps a quiet "Workflow: none · Create" chip and the floor ⋯ menu offers "Show again".',
      width: '100%',
      folder: 'scratch-lab',
      path: 'D:\\Temp\\scratch-lab',
      tabWf: 'none',
      banner: null,
      quiet: { label: 'Workflow: none', action: 'Create', href: 'workflow-creator-m24.html' },
      dismissed: true,
      agents: [
        { init: 'LD', kind: 'lead', name: 'lead', prov: 'Claude Code · Sonnet 5.5', st: 'idle', q: '0' }
      ]
    },
    ok: {
      label: 'OK (AGENTS.md + bridge)',
      note: 'AGENTS.md exists alongside CLAUDE.md (@AGENTS.md bridge). No tab mark and no banner; floor header shows a quiet "Workflow: AGENTS.md · Edit" entry point.',
      width: '100%',
      folder: 'invoice-service',
      path: 'D:\\Koding\\invoice-service',
      tabWf: 'none',
      banner: null,
      quiet: { label: 'Workflow: AGENTS.md', action: 'Edit', href: 'workflow-editor-m24.html', ok: true },
      dismissed: false,
      agents: [
        { init: 'LD', kind: 'lead', name: 'lead', prov: 'Claude Code · Opus 5.5', st: 'active', q: '0' },
        { init: 'FE', kind: 'agent', name: 'ui-dev', prov: 'Antigravity · Gemini 4 Hydrogen', st: 'active', q: '2' },
        { init: 'CD', kind: 'agent', name: 'cli-dev', prov: 'Codex · 0.172', st: 'idle', q: '0' }
      ]
    },
    half: {
      label: 'Half covered (CLAUDE.md only)',
      note: 'Root has CLAUDE.md only, but this floor runs agy and Codex agents that ignore CLAUDE.md (G2). Banner shows the exact "Read by" reach line for providers on this floor (Decision 7).',
      width: '100%',
      folder: 'legacy-portal',
      path: 'D:\\Koding\\legacy-portal',
      tabWf: 'partial',
      banner: {
        kind: 'warn',
        main: 'CLAUDE.md does not reach every agent in this folder.',
        parent: null,
        reach: [
          { name: 'Claude', ok: true },
          { name: 'agy', ok: false },
          { name: 'Codex', ok: false }
        ],
        primary: 'Create AGENTS.md',
        secondary: 'Edit CLAUDE.md',
        dismiss: true
      },
      quiet: null,
      dismissed: false,
      agents: [
        { init: 'LD', kind: 'lead', name: 'lead', prov: 'Claude Code · Opus 5.5', st: 'active', q: '0' },
        { init: 'AG', kind: 'agent', name: 'refactor-dev', prov: 'Antigravity (agy) · Sonnet 5.5', st: 'idle', q: '1' },
        { init: 'CX', kind: 'agent', name: 'test-runner', prov: 'Codex · o3', st: 'idle', q: '0' }
      ]
    },
    narrow: {
      label: 'Narrow window (480 px)',
      note: 'At narrow widths the banner wraps cleanly: copy on line 1, parent/reach line under it, action buttons wrapped neatly without clipping or crushing.',
      width: '480px',
      folder: 'billing-api',
      path: 'D:\\Koding\\billing-api',
      tabWf: 'missing',
      banner: {
        kind: 'warn',
        main: 'No CLAUDE.md or AGENTS.md in this folder. Agents start without project rules.',
        parent: 'A parent folder\'s file also applies: D:\\Koding\\CLAUDE.md',
        reach: [
          { name: 'Claude', ok: false },
          { name: 'agy', ok: false },
          { name: 'Codex', ok: false }
        ],
        primary: 'Create workflow',
        dismiss: true
      },
      quiet: null,
      dismissed: false,
      agents: [
        { init: 'LD', kind: 'lead', name: 'lead', prov: 'Claude Code · Opus 5.5', st: 'active', q: '0' },
        { init: 'AD', kind: 'agent', name: 'api-dev', prov: 'Antigravity · Sonnet 5.5', st: 'idle', q: '1' }
      ]
    }
  };

  var curState = 'noFile';
  var menuOpen = false;
  var dismissedOverride = false;

  function renderBanner(b, interactive) {
    if (!b) return '';
    return '<div class="wf-banner">' +
      '<span class="wf-ic">⚑</span>' +
      '<div class="wf-copy">' +
        '<span class="wf-main">' + esc(b.main) + '</span>' +
        (b.parent ? '<span class="wf-sub">' + esc(b.parent) + '</span>' : '') +
        (b.reach ? '<div class="wf-sub">' + reachHtml(b.reach) + '</div>' : '') +
      '</div>' +
      '<div class="wf-acts">' +
        '<a class="btn primary sm" href="workflow-creator-m24.html">' + esc(b.primary) + '</a>' +
        (b.secondary ? '<a class="btn sm" href="workflow-editor-m24.html">' + esc(b.secondary) + '</a>' : '') +
        (b.dismiss ? '<button class="btn ghost sm" type="button"' + (interactive ? ' data-act="dismiss"' : '') + '>Dismiss</button>' : '') +
      '</div>' +
    '</div>';
  }

  function renderAppFrame(st, interactive, showMenu) {
    var isDismissed = interactive ? (st.dismissed || dismissedOverride) : st.dismissed;
    var activeWf = isDismissed ? 'none' : st.tabWf;
    var banner = isDismissed ? null : st.banner;
    var quiet = isDismissed
      ? { label: 'Workflow: none', action: 'Create', href: 'workflow-creator-m24.html' }
      : st.quiet;

    var tabs = [
      { id: 'cur', name: st.folder, path: st.path, working: true, wf: activeWf, failed: 0, ask: 1, unread: 2 },
      { id: 'bg1', name: 'mobile-app', path: 'D:\\Koding\\mobile-app', working: false, wf: 'none', failed: 0, ask: 0, unread: 0 },
      { id: 'bg2', name: 'data-pipeline', path: 'D:\\Koding\\data-pipeline', working: true, wf: 'missing', failed: 1, ask: 0, unread: 1 }
    ];

    var floorMenuHtml = showMenu
      ? '<div class="menu" style="min-width:230px">' +
          '<div class="mlabel">Workflow file</div>' +
          '<a class="mi" href="workflow-creator-m24.html" style="color:var(--text)"><span class="grow">Create workflow (AGENTS.md)</span></a>' +
          '<a class="mi" href="workflow-editor-m24.html" style="color:var(--text)"><span class="grow">Edit workflow file</span></a>' +
          (isDismissed
            ? '<div class="mi" data-act="show-again"><span class="grow">Show again</span><span class="tag" style="color:var(--warn);border-color:var(--warn)">flag hidden</span></div>'
            : '<div class="mi disabled"><span class="grow">Show again</span><span class="faint xs">shown</span></div>') +
          '<div class="msep"></div>' +
          '<div class="mi" data-act="close-menu"><span class="grow">Copy folder path</span></div>' +
        '</div>'
      : '';

    return '<div class="app-mock-title">' +
        '<span class="brand-mark" style="width:16px;height:16px;font-size:9px">AM</span>' +
        '<b>Agent Monitor</b>' +
        '<span class="faint mono ellipsis">' + esc(st.path) + '</span>' +
        '<span class="win-btns"><span>—</span><span>▢</span><span>✕</span></span>' +
      '</div>' +
      '<div class="ftabs-m23">' +
        '<div class="ftstrip">' +
          tabs.map(function (t, idx) { return tabHtml(t, idx === 0); }).join('') +
        '</div>' +
        '<button class="ftab-add" type="button">＋</button>' +
        '<span class="grow"></span>' +
        '<span class="faint xs" style="align-self:center;padding-right:8px;white-space:nowrap">3 of 20 tabs</span>' +
      '</div>' +
      renderBanner(banner, interactive) +
      '<div class="app-mock-head">' +
        '<h3 style="font-size:var(--ts-lg)">Agents</h3>' +
        '<div class="seg sm"><button class="on" type="button">All ' + st.agents.length + '</button><button type="button">Active</button><button type="button">Idle</button></div>' +
        (quiet
          ? '<span class="wf-quiet">' +
              (quiet.ok ? '<span style="color:var(--ok)">✓</span>' : '<span class="faint">○</span>') +
              '<b>' + esc(quiet.label) + '</b> · ' +
              '<a href="' + quiet.href + '">' + esc(quiet.action) + '</a>' +
            '</span>'
          : '') +
        '<span class="grow"></span>' +
        '<div class="menu-anchor">' +
          '<button class="btn sm ghost" type="button"' + (interactive ? ' data-act="toggle-menu"' : '') + ' title="Floor options">⋯</button>' +
          floorMenuHtml +
        '</div>' +
        '<button class="btn primary sm" type="button">+ New agent</button>' +
      '</div>' +
      '<table class="table"><thead><tr><th>Agent</th><th>Provider · Model</th><th>State</th><th>Queue</th></tr></thead><tbody>' +
        st.agents.map(function (a, i) {
          return '<tr class="click' + (i === 0 ? ' selected' : '') + '">' +
            '<td><div class="agent-name"><span class="avatar ' + a.kind + '">' + esc(a.init) + '</span><b>' + esc(a.name) + '</b>' +
            (a.kind === 'lead' ? '<span class="tag lead">lead</span>' : '') + '</div></td>' +
            '<td class="muted small">' + esc(a.prov) + '</td>' +
            '<td><span class="badge state-' + a.st + '"><span class="dot"></span>' + a.st + '</span></td>' +
            '<td><span class="qcount' + (a.q === '0' ? ' zero' : '') + '">' + esc(a.q) + '</span></td>' +
          '</tr>';
        }).join('') +
      '</tbody></table>';
  }

  function renderLive() {
    var st = STATES[curState];
    var sw = document.getElementById('flag-switcher');
    if (sw) {
      sw.innerHTML = Object.keys(STATES).map(function (k) {
        return '<button class="btn sm' + (k === curState ? ' on' : '') + '" type="button" data-st="' + k + '">' + esc(STATES[k].label) + '</button>';
      }).join('');
    }
    var note = document.getElementById('flag-note');
    if (note) {
      note.textContent = dismissedOverride
        ? 'You dismissed the banner in the live preview. Open the floor ⋯ menu on the right and click "Show again" to bring it back.'
        : st.note;
    }
    var frame = document.getElementById('live-app-frame');
    if (frame) {
      frame.style.width = st.width;
      frame.innerHTML = renderAppFrame(st, true, menuOpen);
    }
  }

  // ---------- 20-tab crowded bar ----------
  function renderCrowded() {
    var names = [
      ['billing-api', true, 'missing', 1, 1, 2, null, false],
      ['enterprise-reconciliation', true, 'partial', 0, 2, 0, null, false],
      ['mobile-app', false, 'none', 0, 0, 0, null, false],
      ['quarterly-planning', true, 'missing', 0, 0, 0, '04:12', false],
      ['data-pipeline', false, 'missing', 0, 0, 4, null, false],
      ['infra-terraform', false, 'none', 0, 0, 0, null, true],
      ['docs-site', false, 'none', 0, 0, 1, null, false],
      ['checkout-web', true, 'partial', 0, 1, 0, null, false],
      ['auth-gateway', false, 'none', 2, 0, 0, null, false],
      ['ml-eval-bench', true, 'missing', 0, 0, 0, null, false],
      ['notifications', false, 'none', 0, 0, 0, null, false],
      ['search-indexer', false, 'none', 0, 0, 0, null, false],
      ['analytics-etl', true, 'none', 0, 0, 3, null, false],
      ['design-tokens', false, 'missing', 0, 0, 0, null, false],
      ['cli-helpers', false, 'none', 0, 0, 0, null, false],
      ['sandbox-rust', false, 'missing', 0, 0, 0, null, false],
      ['support-bot', true, 'none', 0, 1, 1, null, false],
      ['ops-runbooks', false, 'none', 0, 0, 0, null, false],
      ['partner-sdk', false, 'partial', 0, 0, 0, null, false],
      ['release-tools', false, 'none', 0, 0, 0, null, false]
    ];
    var tabs = names.map(function (r, idx) {
      return {
        id: 't' + idx, name: r[0], path: 'D:\\Koding\\' + r[0],
        working: r[1], wf: r[2], failed: r[3], ask: r[4], unread: r[5],
        rec: r[6], starting: r[7]
      };
    });

    var bar = document.getElementById('crowded-bar');
    if (bar) {
      bar.innerHTML =
        '<div class="ftstrip">' +
          tabs.map(function (t, idx) { return tabHtml(t, idx === 0); }).join('') +
        '</div>' +
        '<button class="ftab-more" type="button" title="All 20 open tabs">⋯ 15</button>' +
        '<button class="ftab-add" type="button" disabled title="Tab cap reached (20 of 20)">＋</button>' +
        '<span class="grow"></span>' +
        '<span class="faint xs" style="align-self:center;padding-right:8px;white-space:nowrap">20 of 20 tabs</span>';
    }

    var ov = document.getElementById('crowded-overflow');
    if (ov) {
      ov.innerHTML =
        '<div class="menu" style="position:static;width:360px;max-height:260px;overflow:auto">' +
          '<div class="mlabel">All open tabs (20 of 20)</div>' +
          tabs.slice(0, 8).map(function (t, idx) {
            return '<div class="mi"><span class="grow ellipsis">' + (idx === 0 ? '● ' : '') + esc(t.name) + '</span>' + tabBadges(t) + '</div>';
          }).join('') +
          '<div class="mi disabled"><span class="grow faint">… 12 more tabs</span></div>' +
        '</div>';
    }
  }

  // ---------- Static gallery ----------
  function renderGallery() {
    var el = document.getElementById('flag-gallery');
    if (!el) return;
    var order = ['noFile', 'parent', 'dismissed', 'ok', 'half', 'narrow'];
    el.innerHTML = order.map(function (k, idx) {
      var st = STATES[k];
      return '<div class="m24-shot' + (k === 'narrow' ? '' : '') + '">' +
        '<div class="cap"><b>' + (idx + 1) + ' · ' + esc(st.label) + '</b><span class="muted xs">' + esc(st.folder) + '</span></div>' +
        '<div class="app-mock" style="' + (k === 'narrow' ? 'max-width:460px' : '') + '">' +
          renderAppFrame(st, false, k === 'dismissed') +
        '</div>' +
      '</div>';
    }).join('');
  }

  document.addEventListener('click', function (e) {
    var sw = e.target.closest('#flag-switcher [data-st]');
    if (sw) {
      curState = sw.dataset.st;
      dismissedOverride = false;
      menuOpen = false;
      renderLive();
      return;
    }
    var act = e.target.closest('#live-app-frame [data-act]');
    if (act) {
      var a = act.dataset.act;
      if (a === 'dismiss') { dismissedOverride = true; menuOpen = false; renderLive(); }
      else if (a === 'toggle-menu') { menuOpen = !menuOpen; renderLive(); }
      else if (a === 'show-again') {
        dismissedOverride = false;
        if (curState === 'dismissed') curState = 'noFile';
        menuOpen = false;
        renderLive();
      }
      else if (a === 'close-menu') { menuOpen = false; renderLive(); }
    } else if (menuOpen && !e.target.closest('.menu-anchor')) {
      menuOpen = false;
      renderLive();
    }
  });

  renderLive();
  renderCrowded();
  renderGallery();
})();
