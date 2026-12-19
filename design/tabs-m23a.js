// M23a mockup script (AMN-72): folder tab bar with working/idle mark replacing "● n",
// alongside starting, recording, and combined failed/question/unread marks (M17).
// Includes interactive state switcher, 3 s anti-flicker hold demo, overflow menu, and hover tooltip.
(function () {
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;')
      .replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  // M17 combined notification helper (matches screens/tabs.rs::combine_notifications)
  function combineNotify(t) {
    var total = (t.failed || 0) + (t.ask || 0) + (t.unread || 0);
    if (!total) return null;
    var count = total > 99 ? '99+' : String(total);
    var danger = (t.failed || 0) > 0;
    var parts = [];
    if (t.failed) parts.push(t.failed + ' failed');
    if (t.ask) parts.push(t.ask === 1 ? '1 question' : t.ask + ' questions');
    if (t.unread) parts.push(t.unread + ' unread');
    return {
      danger: danger,
      text: danger ? '! ' + count : count,
      tip: parts.join(' · ')
    };
  }

  function statusTip(t) {
    if (t.starting) return 'Starting… restoring floor in the background';
    var parts = [];
    if (t.rec) parts.push('Recording ' + t.rec);
    if (t.holdMs > 0) {
      parts.push('Working · holding ' + (t.holdMs / 1000).toFixed(1) + ' s after last turn (anti-flicker)');
    } else if (t.working > 0) {
      var names = t.whoWorking ? ' (' + t.whoWorking + ')' : '';
      parts.push('Working · ' + t.working + ' of ' + t.total + ' agents in a turn' + names);
    } else if (t.sleeping > 0) {
      var awake = Math.max(0, (t.total || 0) - t.sleeping);
      parts.push('Idle · ' + awake + ' idle, ' + t.sleeping + ' sleeping (not a failure)');
    } else {
      parts.push('Idle · all ' + (t.total || 0) + ' agents idle');
    }
    return parts.join(' · ');
  }

  function fullTooltipHtml(t) {
    var n = combineNotify(t);
    return '<b>' + esc(t.name) + '</b> <span class="faint mono">' + esc(t.path) + '</span>' +
      '<span class="sub">' + esc(statusTip(t)) + '</span>' +
      (n ? '<span class="sub" style="color:' + (n.danger ? 'var(--danger)' : 'var(--accent)') + '">' + esc(n.tip) + '</span>' : '');
  }

  function badgesHtml(t) {
    if (t.starting) {
      return '<span class="tb-start">starting…</span>';
    }
    var h = '';
    if (t.rec) {
      h += '<span class="tb rec23">● REC ' + esc(t.rec) + '</span>';
    }
    var isWorking = (t.working || 0) > 0 || (t.holdMs || 0) > 0;
    if (isWorking) {
      h += '<span class="tb work">● working</span>';
    } else {
      h += '<span class="tb idle">idle</span>';
    }
    var n = combineNotify(t);
    if (n) {
      h += '<span class="tb ' + (n.danger ? 'notify-danger' : 'notify-accent') + '">' + esc(n.text) + '</span>';
    }
    return h;
  }

  function tabHtml(t, isActive, interactive) {
    return '<div class="ft23' + (isActive ? ' active' : '') + (t.starting ? ' starting' : '') + (t.rec ? ' rec-wide' : '') + '"' +
      (interactive ? ' data-tab-id="' + esc(t.id) + '"' : '') + '>' +
      '<div class="ft23-accent"></div>' +
      '<div class="ft23-in">' +
        '<span class="ft23-name">' + esc(t.name) + '</span>' +
        badgesHtml(t) +
        '<button class="ft23-x" type="button"' + (interactive ? ' data-tab-close="' + esc(t.id) + '"' : '') + ' title="Close tab (Ctrl+W)">✕</button>' +
      '</div></div>';
  }

  // ---------- Preset scenarios for the state switcher ----------
  function clone(list) { return list.map(function (x) { var o = {}; for (var k in x) o[k] = x[k]; return o; }); }

  var PRESETS = {
    mix: {
      label: 'Default mix (front working)',
      note: 'Front tab is working with combined alerts (! 4). Background tabs show working, idle, idle with sleeping agents, starting, and recording.',
      active: 'inv',
      tabs: [
        { id: 'inv',   name: 'invoice-service', path: 'D:\\Projects\\invoice-service', total: 5, working: 2, whoWorking: 'api-dev, temp-7f3a', sleeping: 0, failed: 1, ask: 1, unread: 2 },
        { id: 'mob',   name: 'mobile-app',      path: 'D:\\Projects\\mobile-app',      total: 3, working: 1, whoWorking: 'ui-dev', sleeping: 0, failed: 0, ask: 0, unread: 0 },
        { id: 'docs',  name: 'docs-site',       path: 'D:\\Projects\\docs-site',       total: 2, working: 0, sleeping: 0, failed: 0, ask: 0, unread: 3 },
        { id: 'data',  name: 'data-pipeline',   path: 'D:\\Work\\data-pipeline',       total: 4, working: 0, sleeping: 3, failed: 0, ask: 0, unread: 0 },
        { id: 'infra', name: 'infra-terraform', path: 'D:\\Work\\infra-terraform',     total: 2, working: 0, sleeping: 0, starting: true, failed: 0, ask: 0, unread: 0 }
      ]
    },
    frontIdle: {
      label: 'Front idle · background working',
      note: 'Front tab is idle; a background tab is working (green pill draws the eye immediately without switching tabs).',
      active: 'docs',
      tabs: [
        { id: 'docs',  name: 'docs-site',       path: 'D:\\Projects\\docs-site',       total: 2, working: 0, sleeping: 0, failed: 0, ask: 0, unread: 0 },
        { id: 'inv',   name: 'invoice-service', path: 'D:\\Projects\\invoice-service', total: 5, working: 1, whoWorking: 'lead', sleeping: 0, failed: 0, ask: 1, unread: 0 },
        { id: 'mob',   name: 'mobile-app',      path: 'D:\\Projects\\mobile-app',      total: 3, working: 0, sleeping: 1, failed: 0, ask: 0, unread: 0 }
      ]
    },
    sleeping: {
      label: 'Idle with sleeping agents',
      note: 'Sleeping agents count as idle — never shown as a failure or red badge (M23.6, G15). Hover to see the sleeping count in the tooltip.',
      active: 'data',
      tabs: [
        { id: 'data',  name: 'data-pipeline',   path: 'D:\\Work\\data-pipeline',       total: 4, working: 0, sleeping: 4, failed: 0, ask: 0, unread: 0 },
        { id: 'inv',   name: 'invoice-service', path: 'D:\\Projects\\invoice-service', total: 5, working: 0, sleeping: 2, failed: 0, ask: 0, unread: 0 },
        { id: 'eval',  name: 'ml-eval',         path: 'D:\\Research\\ml-eval',         total: 3, working: 1, whoWorking: 'temp-bench', sleeping: 2, failed: 0, ask: 0, unread: 0 }
      ]
    },
    hold: {
      label: '3 s hold (anti-flicker)',
      note: 'After the last running turn finishes, "working" stays lit for ~3 seconds so rapid turn-to-turn handoffs do not flicker between working and idle. Click "Simulate turn end (3 s hold)" below to watch it.',
      active: 'inv',
      tabs: [
        { id: 'inv',   name: 'invoice-service', path: 'D:\\Projects\\invoice-service', total: 4, working: 1, whoWorking: 'api-dev', sleeping: 0, failed: 0, ask: 0, unread: 0 },
        { id: 'mob',   name: 'mobile-app',      path: 'D:\\Projects\\mobile-app',      total: 3, working: 0, sleeping: 0, failed: 0, ask: 0, unread: 0 }
      ]
    },
    starting: {
      label: 'Starting… (restored tabs)',
      note: 'After app restart or reopening a closed tab, background floors show "starting…" until their first snapshot arrives; no working/idle pill is shown yet.',
      active: 'inv',
      tabs: [
        { id: 'inv',   name: 'invoice-service', path: 'D:\\Projects\\invoice-service', total: 4, working: 1, whoWorking: 'lead', sleeping: 0, failed: 0, ask: 0, unread: 0 },
        { id: 'infra', name: 'infra-terraform', path: 'D:\\Work\\infra-terraform',     total: 0, working: 0, starting: true, failed: 0, ask: 0, unread: 0 },
        { id: 'eval',  name: 'ml-eval',         path: 'D:\\Research\\ml-eval',         total: 0, working: 0, starting: true, failed: 0, ask: 0, unread: 0 }
      ]
    },
    recording: {
      label: 'Recording + working / idle',
      note: 'The recording tab widens by +84 px so the folder name, "● REC 04:12", and the "● working" / "idle" pill all fit without clipping the close button.',
      active: 'inv',
      tabs: [
        { id: 'inv',   name: 'invoice-service', path: 'D:\\Projects\\invoice-service', total: 5, working: 1, whoWorking: 'assist-live', rec: '04:12', failed: 0, ask: 1, unread: 0 },
        { id: 'mob',   name: 'mobile-app',      path: 'D:\\Projects\\mobile-app',      total: 3, working: 0, rec: null, failed: 0, ask: 0, unread: 0 },
        { id: 'docs',  name: 'docs-site',       path: 'D:\\Projects\\docs-site',       total: 2, working: 0, rec: null, failed: 0, ask: 0, unread: 2 }
      ]
    },
    alerts: {
      label: 'Failed / Question / Unread marks',
      note: 'M17 combined notification badge stays right next to the working/idle pill: danger "! N" when any failure exists, accent "N" for questions/unread only. Hover for the breakdown.',
      active: 'inv',
      tabs: [
        { id: 'inv',   name: 'invoice-service', path: 'D:\\Projects\\invoice-service', total: 5, working: 2, whoWorking: 'api-dev, qa', failed: 1, ask: 2, unread: 3 },
        { id: 'mob',   name: 'mobile-app',      path: 'D:\\Projects\\mobile-app',      total: 3, working: 0, failed: 2, ask: 0, unread: 0 },
        { id: 'data',  name: 'data-pipeline',   path: 'D:\\Work\\data-pipeline',       total: 4, working: 1, whoWorking: 'etl-dev', failed: 0, ask: 1, unread: 2 },
        { id: 'docs',  name: 'docs-site',       path: 'D:\\Projects\\docs-site',       total: 2, working: 0, failed: 0, ask: 0, unread: 4 }
      ]
    },
    many: {
      label: 'Many tabs (8 of 8 · overflow)',
      note: 'Full 8-tab cap: horizontal scrollable tab strip, "⋯" overflow menu listing every tab with its working/idle and alert pills, and pinned ✕ close buttons even on very long folder names.',
      active: 'inv',
      tabs: [
        { id: 'inv',   name: 'invoice-service',                  path: 'D:\\Projects\\invoice-service',                  total: 5, working: 2, whoWorking: 'api-dev, temp-1', failed: 1, ask: 1, unread: 1 },
        { id: 'long',  name: 'enterprise-billing-reconciliation', path: 'D:\\Work\\enterprise-billing-reconciliation',    total: 3, working: 1, whoWorking: 'lead', failed: 0, ask: 2, unread: 0 },
        { id: 'mob',   name: 'mobile-app',                       path: 'D:\\Projects\\mobile-app',                       total: 3, working: 0, sleeping: 2, failed: 0, ask: 0, unread: 0 },
        { id: 'meet',  name: 'quarterly-planning',               path: 'D:\\Work\\quarterly-planning',                   total: 2, working: 1, whoWorking: 'assist', rec: '12:08', failed: 0, ask: 0, unread: 0 },
        { id: 'data',  name: 'data-pipeline',                    path: 'D:\\Work\\data-pipeline',                        total: 4, working: 0, failed: 0, ask: 0, unread: 5 },
        { id: 'infra', name: 'infra-terraform',                  path: 'D:\\Work\\infra-terraform',                      total: 2, working: 0, starting: true, failed: 0, ask: 0, unread: 0 },
        { id: 'eval',  name: 'ml-eval-benchmarks',               path: 'D:\\Research\\ml-eval-benchmarks',               total: 3, working: 1, whoWorking: 'runner', failed: 1, ask: 0, unread: 0 },
        { id: 'blog',  name: 'personal-blog',                    path: 'D:\\Personal\\personal-blog',                    total: 1, working: 0, failed: 0, ask: 0, unread: 0 }
      ]
    }
  };

  var curPreset = 'mix';
  var tabs = clone(PRESETS.mix.tabs);
  var activeId = PRESETS.mix.active;
  var menuEl = null;
  var holdInterval = null;
  var tipEl = null;

  function findTab(id) {
    for (var i = 0; i < tabs.length; i++) if (tabs[i].id === id) return tabs[i];
    return tabs[0];
  }

  function closeMenu() { if (menuEl) { menuEl.remove(); menuEl = null; } }

  function ensureTip() {
    if (!tipEl) {
      tipEl = document.createElement('div');
      tipEl.className = 'live-tip';
      document.body.appendChild(tipEl);
    }
    return tipEl;
  }

  function renderBar() {
    var bar = document.getElementById('foldertabs-m23');
    if (!bar) return;
    var overflow = tabs.length > 5;
    var hiddenCount = Math.max(0, tabs.length - 5);
    var h = '<div class="ftstrip">' + tabs.map(function (t) {
      return tabHtml(t, t.id === activeId, true);
    }).join('') + '</div>';
    if (overflow) {
      h += '<button class="ftab-more" type="button" data-m23-more title="All open tabs">⋯ ' + hiddenCount + '</button>';
    }
    h += '<button class="ftab-add" type="button" data-m23-add title="Open folder or reopen closed tab (Ctrl+T)">＋</button>';
    h += '<span class="grow"></span><span class="faint xs" style="align-self:center;padding-right:8px;white-space:nowrap">' + tabs.length + ' of 8 tabs</span>';
    bar.innerHTML = h;

    // Update live inspector
    var active = findTab(activeId);
    var insp = document.getElementById('live-inspector');
    if (insp && active) {
      insp.innerHTML =
        '<div class="row" style="flex-wrap:wrap">' +
          '<span class="label">Front tab:</span><b>' + esc(active.name) + '</b>' +
          badgesHtml(active) +
          '<span class="grow"></span>' +
          '<span class="faint xs">Click any tab above to bring it to the front · hover any tab for its tooltip</span>' +
        '</div>' +
        '<div class="iced-tip" style="max-width:none">' + fullTooltipHtml(active) + '</div>';
    }
    var note = document.getElementById('preset-note');
    if (note) note.textContent = PRESETS[curPreset].note;
    document.querySelectorAll('[data-preset]').forEach(function (b) {
      b.classList.toggle('on', b.dataset.preset === curPreset);
    });
  }

  function loadPreset(key) {
    clearInterval(holdInterval);
    holdInterval = null;
    closeMenu();
    curPreset = key;
    tabs = clone(PRESETS[key].tabs);
    activeId = PRESETS[key].active;
    var holdBtn = document.getElementById('btn-sim-hold');
    if (holdBtn) holdBtn.textContent = 'Simulate turn end (3 s hold)';
    renderBar();
  }

  function initLiveBar() {
    var bar = document.getElementById('foldertabs-m23');
    if (!bar) return;

    bar.addEventListener('click', function (e) {
      var x = e.target.closest('[data-tab-close]');
      if (x) {
        e.stopPropagation();
        if (tabs.length <= 1) return;
        var idx = tabs.findIndex(function (t) { return t.id === x.dataset.tabClose; });
        if (idx >= 0) {
          tabs.splice(idx, 1);
          if (activeId === x.dataset.tabClose) activeId = tabs[Math.min(idx, tabs.length - 1)].id;
          renderBar();
        }
        return;
      }
      var tab = e.target.closest('[data-tab-id]');
      if (tab) {
        activeId = tab.dataset.tabId;
        closeMenu();
        renderBar();
        return;
      }
      var more = e.target.closest('[data-m23-more]');
      if (more) {
        e.stopPropagation();
        if (menuEl) { closeMenu(); return; }
        menuEl = document.createElement('div');
        menuEl.className = 'menu';
        menuEl.style.minWidth = '320px';
        menuEl.innerHTML = '<div class="mlabel">All open tabs</div>' + tabs.map(function (t) {
          return '<div class="mi" data-go-tab="' + esc(t.id) + '">' +
            '<span class="grow ellipsis">' + (t.id === activeId ? '● ' : '') + esc(t.name) + '</span>' +
            badgesHtml(t) + '</div>';
        }).join('');
        var r = more.getBoundingClientRect();
        menuEl.style.left = Math.max(8, Math.min(r.left, window.innerWidth - 340)) + 'px';
        menuEl.style.top = (r.bottom + 4) + 'px';
        document.body.appendChild(menuEl);
        return;
      }
      var add = e.target.closest('[data-m23-add]');
      if (add) {
        e.stopPropagation();
        if (menuEl) { closeMenu(); return; }
        menuEl = document.createElement('div');
        menuEl.className = 'menu';
        menuEl.innerHTML =
          '<div class="mi" data-close-menu><span class="grow">Open folder…</span><span class="kbd">Ctrl+T</span></div>' +
          '<div class="msep"></div><div class="mlabel">Reopen closed tab · Ctrl+Shift+T</div>' +
          '<div class="mi" data-close-menu><span class="grow">scratch</span><span class="faint mono xs">D:\\Temp\\scratch</span></div>';
        var r2 = add.getBoundingClientRect();
        menuEl.style.left = Math.max(8, Math.min(r2.left, window.innerWidth - 280)) + 'px';
        menuEl.style.top = (r2.bottom + 4) + 'px';
        document.body.appendChild(menuEl);
      }
    });

    // Hover tooltip on live tabs (no pop-up, standard Iced tooltip)
    bar.addEventListener('mouseover', function (e) {
      var tab = e.target.closest('[data-tab-id]');
      if (!tab) return;
      var t = findTab(tab.dataset.tabId);
      if (!t) return;
      var tip = ensureTip();
      tip.innerHTML = fullTooltipHtml(t);
      var r = tab.getBoundingClientRect();
      tip.style.display = 'block';
      tip.style.left = Math.max(8, Math.min(r.left, window.innerWidth - 370)) + 'px';
      tip.style.top = (r.bottom + 6) + 'px';
    });
    bar.addEventListener('mouseout', function (e) {
      var tab = e.target.closest('[data-tab-id]');
      if (!tab) return;
      if (e.relatedTarget && tab.contains(e.relatedTarget)) return;
      if (tipEl) tipEl.style.display = 'none';
    });

    document.addEventListener('click', function (e) {
      if (!menuEl) return;
      var go = e.target.closest('[data-go-tab]');
      if (go) { activeId = go.dataset.goTab; closeMenu(); renderBar(); return; }
      if (e.target.closest('[data-close-menu]') || !e.target.closest('.menu')) closeMenu();
    });

    // State switcher buttons
    var sw = document.getElementById('state-switcher');
    if (sw) {
      sw.innerHTML = Object.keys(PRESETS).map(function (k) {
        return '<button class="btn sm" type="button" data-preset="' + k + '">' + esc(PRESETS[k].label) + '</button>';
      }).join('');
      sw.addEventListener('click', function (e) {
        var b = e.target.closest('[data-preset]');
        if (b) loadPreset(b.dataset.preset);
      });
    }

    // 3 s hold simulator
    var holdBtn = document.getElementById('btn-sim-hold');
    if (holdBtn) {
      holdBtn.onclick = function () {
        clearInterval(holdInterval);
        var t = findTab(activeId);
        if (!t) return;
        t.starting = false;
        t.working = 0;
        t.holdMs = 3000;
        renderBar();
        holdBtn.textContent = 'Holding "working" · 3.0 s…';
        holdInterval = setInterval(function () {
          t.holdMs = Math.max(0, t.holdMs - 200);
          if (t.holdMs <= 0) {
            clearInterval(holdInterval);
            holdInterval = null;
            holdBtn.textContent = 'Simulate turn end (3 s hold)';
          } else {
            holdBtn.textContent = 'Holding "working" · ' + (t.holdMs / 1000).toFixed(1) + ' s…';
          }
          renderBar();
        }, 200);
      };
    }

    renderBar();
  }

  // ---------- Static anatomy gallery ----------
  function initGallery() {
    var el = document.getElementById('tab-gallery');
    if (!el) return;

    var samples = [
      {
        title: '1 · Front tab vs background tab: working & idle',
        sub: 'Replaces "● n" with "● working" (green) or "idle" (muted). Working tabs stand out across background tabs.',
        tabs: [
          { t: { id: 'a', name: 'invoice-service', path: 'D:\\Projects\\invoice-service', total: 5, working: 2, whoWorking: 'api-dev, temp-1' }, active: true },
          { t: { id: 'b', name: 'mobile-app',      path: 'D:\\Projects\\mobile-app',      total: 3, working: 1, whoWorking: 'ui-dev' }, active: false },
          { t: { id: 'c', name: 'docs-site',       path: 'D:\\Projects\\docs-site',       total: 2, working: 0 }, active: false },
          { t: { id: 'd', name: 'data-pipeline',   path: 'D:\\Work\\data-pipeline',       total: 4, working: 0, sleeping: 3 }, active: false }
        ]
      },
      {
        title: '2 · Front tab idle (with sleeping agents) & starting…',
        sub: 'Sleeping agents are idle, never a failure. Restored tabs keep "starting…" until their floor is ready.',
        tabs: [
          { t: { id: 'a', name: 'data-pipeline',   path: 'D:\\Work\\data-pipeline',       total: 4, working: 0, sleeping: 4 }, active: true },
          { t: { id: 'b', name: 'infra-terraform', path: 'D:\\Work\\infra-terraform',     total: 0, working: 0, starting: true }, active: false },
          { t: { id: 'c', name: 'ml-eval',         path: 'D:\\Research\\ml-eval',         total: 3, working: 1, whoWorking: 'temp-bench' }, active: false }
        ]
      },
      {
        title: '3 · Recording mark alongside working and idle',
        sub: 'Recording tab widens (+84 px) so folder name, "● REC 04:12", status pill and close button all fit.',
        tabs: [
          { t: { id: 'a', name: 'invoice-service', path: 'D:\\Projects\\invoice-service', total: 5, working: 1, rec: '04:12', ask: 1 }, active: true },
          { t: { id: 'b', name: 'weekly-sync',     path: 'D:\\Work\\weekly-sync',         total: 2, working: 0, rec: '18:05' }, active: false }
        ]
      },
      {
        title: '4 · Combined failed / question / unread marks (M17 kept) + long folder names',
        sub: 'Danger "! N" when any failure exists; accent "N" for questions/unread only. Close button ✕ is always pinned and visible.',
        tabs: [
          { t: { id: 'a', name: 'enterprise-billing-reconciliation', path: 'D:\\Work\\enterprise-billing-reconciliation', total: 5, working: 2, failed: 1, ask: 2, unread: 3 }, active: true },
          { t: { id: 'b', name: 'mobile-app-ios-release',          path: 'D:\\Work\\mobile-app-ios-release',          total: 3, working: 0, failed: 2 }, active: false },
          { t: { id: 'c', name: 'customer-portal-frontend',        path: 'D:\\Work\\customer-portal-frontend',        total: 4, working: 1, ask: 1, unread: 2 }, active: false },
          { t: { id: 'd', name: 'docs-site',                       path: 'D:\\Projects\\docs-site',                   total: 2, working: 0, unread: 4 }, active: false }
        ]
      }
    ];

    el.innerHTML = samples.map(function (s) {
      return '<div class="col gap-2">' +
        '<div class="row"><b>' + esc(s.title) + '</b><span class="muted small">' + esc(s.sub) + '</span></div>' +
        '<div class="sample23">' +
          s.tabs.map(function (x) { return tabHtml(x.t, x.active, false); }).join('') +
          '<button class="ftab-add" type="button">＋</button>' +
        '</div></div>';
    }).join('');

    // Overflow dropdown preview
    var ov = document.getElementById('overflow-preview');
    if (ov) {
      var list = PRESETS.many.tabs;
      ov.innerHTML =
        '<div class="menu" style="position:static;width:340px">' +
          '<div class="mlabel">All open tabs (8 of 8)</div>' +
          list.map(function (t, i) {
            return '<div class="mi"><span class="grow ellipsis">' + (i === 0 ? '● ' : '') + esc(t.name) + '</span>' + badgesHtml(t) + '</div>';
          }).join('') +
        '</div>';
    }

    // Tooltip anatomy cards
    var tips = document.getElementById('tooltip-previews');
    if (tips) {
      var cards = [
        ['Working + combined alerts', PRESETS.mix.tabs[0]],
        ['Idle + sleeping agents', PRESETS.sleeping.tabs[0]],
        ['3 s anti-flicker hold', { id: 'h', name: 'invoice-service', path: 'D:\\Projects\\invoice-service', total: 4, working: 0, holdMs: 2200 }],
        ['Recording + working', PRESETS.recording.tabs[0]],
        ['Starting…', PRESETS.starting.tabs[1]]
      ];
      tips.innerHTML = cards.map(function (c) {
        return '<div class="col gap-1"><span class="faint xs">' + esc(c[0]) + '</span><div class="iced-tip">' + fullTooltipHtml(c[1]) + '</div></div>';
      }).join('');
    }
  }

  initLiveBar();
  initGallery();
})();
