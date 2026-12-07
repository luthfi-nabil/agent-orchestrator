// M2 mockup-only behaviour: the shared folder tab bar. Not a spec for Iced code.
// A page opts in with <div class="foldertabs" id="foldertabs"></div> inside .shell.with-tabs
// and loads this file after mock.js.
// Demonstrates: switch, close (confirm when agents run), add (+ / Ctrl+T), reopen closed
// tab (Ctrl+Shift+T), drag to reorder, overflow menu, cap of 8 tabs, per-tab badges.
(function () {
  var bar = document.getElementById('foldertabs');
  if (!bar) return;
  var CAP = 8, VISIBLE = 5;
  var tabs = [
    { id: 'inv',   name: 'invoice-service', path: 'D:\\Projects\\invoice-service', run: 3, ask: 3, fail: 1 },
    { id: 'mob',   name: 'mobile-app',      path: 'D:\\Projects\\mobile-app',      run: 1, ask: 0, fail: 0 },
    { id: 'data',  name: 'data-pipeline',   path: 'D:\\Work\\data-pipeline',       run: 2, ask: 2, fail: 0 },
    { id: 'docs',  name: 'docs-site',       path: 'D:\\Projects\\docs-site',       run: 0, ask: 0, fail: 0 },
    { id: 'infra', name: 'infra-terraform', path: 'D:\\Work\\infra-terraform',     run: 0, ask: 0, fail: 0, starting: true },
    { id: 'eval',  name: 'ml-eval',         path: 'D:\\Research\\ml-eval',         run: 1, ask: 0, fail: 2 },
    { id: 'blog',  name: 'blog',            path: 'D:\\Personal\\blog',            run: 0, ask: 0, fail: 0 }
  ];
  var closed = [{ id: 'old1', name: 'scratch', path: 'D:\\Temp\\scratch', run: 0, ask: 0, fail: 0 }];
  var recent = [
    { name: 'payments-gateway', path: 'D:\\Work\\payments-gateway' },
    { name: 'invoice-service',  path: 'D:\\Projects\\invoice-service' },
    { name: 'scratch',          path: 'D:\\Temp\\scratch' }
  ];
  var active = 'inv';
  try { active = sessionStorage.getItem('am-tab') || 'inv'; } catch (e) {}
  if (!tabs.some(function (t) { return t.id === active; })) active = 'inv';
  var dragId = null, menu = null;

  function find(id) { return tabs.filter(function (t) { return t.id === id; })[0]; }
  function badges(t) {
    var h = '';
    if (t.starting) h += '<span class="tb off" title="Floor is starting in the background">starting…</span>';
    else h += '<span class="tb ' + (t.run ? 'run' : 'off') + '" title="' + t.run + ' agents running">● ' + t.run + '</span>';
    if (t.ask) h += '<span class="tb ask" title="' + t.ask + ' open questions on Ask me">? ' + t.ask + '</span>';
    if (t.fail) h += '<span class="tb fail" title="' + t.fail + ' failed: queue item, brief or login">! ' + t.fail + '</span>';
    return h;
  }
  function hiddenTabs() { return tabs.filter(function (t, i) { return i >= VISIBLE && t.id !== active; }); }
  function render() {
    var h = '';
    tabs.forEach(function (t, i) {
      if (i >= VISIBLE && t.id !== active) return;
      h += '<div class="ftab' + (t.id === active ? ' active' : '') + (t.starting ? ' starting' : '') +
        '" draggable="true" data-id="' + t.id + '" title="' + t.path + '">' +
        '<span class="fname">' + t.name + '</span>' + badges(t) +
        '<span class="ftab-x" data-close="' + t.id + '" title="Close tab (Ctrl+W)">✕</span></div>';
    });
    var hid = hiddenTabs();
    if (hid.length) h += '<button class="ftab-more" data-more title="More tabs">⋯ ' + hid.length + '</button>';
    h += '<button class="ftab-add" data-add title="Open a folder in a new tab (Ctrl+T)">＋</button>';
    h += '<span class="grow"></span><span class="faint xs" style="align-self:center;padding-right:8px">' + tabs.length + ' of ' + CAP + ' tabs</span>';
    bar.innerHTML = h;
    var cur = find(active);
    document.querySelectorAll('[data-floor-name]').forEach(function (el) { el.textContent = cur.name; });
    document.querySelectorAll('[data-floor-path]').forEach(function (el) { el.textContent = cur.path; });
    try { sessionStorage.setItem('am-tab', active); } catch (e) {}
  }
  function closeMenu() { if (menu) { menu.remove(); menu = null; } }
  function openMenu(anchor, html) {
    closeMenu();
    menu = document.createElement('div'); menu.className = 'menu'; menu.innerHTML = html;
    var r = anchor.getBoundingClientRect();
    menu.style.left = Math.max(8, Math.min(r.left, window.innerWidth - 340)) + 'px';
    menu.style.top = (r.bottom + 4) + 'px';
    document.body.appendChild(menu);
  }
  function modal(html) {
    var m = document.createElement('div'); m.className = 'modal-layer'; m.style.zIndex = 60; m.innerHTML = html;
    document.body.appendChild(m);
    m.addEventListener('click', function (e) { if (e.target === m || e.target.closest('[data-dismiss]')) m.remove(); });
    return m;
  }
  function doClose(id) {
    if (tabs.length === 1) { location.href = 'welcome.html'; return; }
    var i = tabs.findIndex(function (t) { return t.id === id; });
    var t = tabs.splice(i, 1)[0]; t.run = 0; closed.unshift(t); closed = closed.slice(0, 10);
    if (active === id) active = tabs[Math.min(i, tabs.length - 1)].id;
    render();
  }
  function askClose(id) {
    var t = find(id);
    if (!t.run) { doClose(id); return; }
    var m = modal('<div class="dialog" style="width:480px" role="dialog">' +
      '<div class="dialog-head"><h2>Close ' + t.name + '?</h2></div>' +
      '<div class="dialog-body"><span>' + t.run + ' agent' + (t.run > 1 ? 's are' : ' is') +
      ' active on this floor. Closing the tab stops their processes.</span>' +
      '<ul class="small muted" style="margin:0;padding-left:18px">' +
      '<li>Sessions stay resumable. Reopening the tab starts them again.</li>' +
      '<li>Queued items stay in each agent&#39;s queue.</li>' +
      '<li>Other tabs keep running.</li></ul></div>' +
      '<div class="dialog-foot"><span class="grow"></span><button class="btn" data-dismiss>Cancel</button>' +
      '<button class="btn danger" data-ok>Stop agents and close</button></div></div>');
    m.querySelector('[data-ok]').onclick = function () { m.remove(); doClose(id); };
  }
  function addDialog() {
    var full = tabs.length >= CAP;
    var m = modal('<div class="dialog" role="dialog">' +
      '<div class="dialog-head"><h2>Open a folder in a new tab</h2><span class="grow"></span><button class="btn ghost sm" data-dismiss>✕</button></div>' +
      '<div class="dialog-body">' +
      (full ? '<div class="callout warn"><span>⚠</span><span>' + CAP + ' of ' + CAP + ' tabs are open (limit in Settings). Close a tab first.</span></div>' : '') +
      '<div class="field"><label>Folder</label><div class="row"><input class="input mono" value="D:\\Work\\payments-gateway"><button class="btn">Browse…</button></div>' +
      '<span class="hint">The folder gets its own floor in <span class="mono">.agentmonitor\\</span> and its own orchestrator.</span></div>' +
      '<div class="col gap-1"><span class="label">Recent</span>' + recent.map(function (r) {
        var open = tabs.some(function (t) { return t.path === r.path; });
        return '<div class="row" style="height:34px"><span class="grow">' + r.name + ' <span class="faint mono xs">' + r.path + '</span></span>' +
          (open ? '<span class="tag">already open</span><button class="btn sm" data-pick="' + r.name + '">Go to tab</button>'
                : '<button class="btn sm" data-pick="' + r.name + '"' + (full ? ' disabled' : '') + '>Open</button>') + '</div>';
      }).join('') + '</div></div>' +
      '<div class="dialog-foot"><span class="faint xs">A folder that is already open is brought to the front, never opened twice.</span>' +
      '<span class="grow"></span><button class="btn" data-dismiss>Cancel</button>' +
      '<button class="btn primary" data-pick="payments-gateway"' + (full ? ' disabled' : '') + '>Open</button></div></div>');
    m.querySelectorAll('[data-pick]').forEach(function (b) {
      b.onclick = function () {
        var r = recent.filter(function (x) { return x.name === b.dataset.pick; })[0];
        var ex = tabs.filter(function (t) { return t.path === r.path; })[0];
        m.remove();
        if (ex) { active = ex.id; render(); return; }
        if (full) return;
        var t = { id: 'n' + Date.now(), name: r.name, path: r.path, run: 0, ask: 0, fail: 0, starting: true };
        tabs.push(t); active = t.id; render();
        setTimeout(function () { t.starting = false; t.run = 1; render(); }, 1500);
      };
    });
  }
  function reopen(id) {
    var i = closed.findIndex(function (t) { return t.id === id; }); if (i < 0) return;
    if (tabs.length >= CAP) { addDialog(); return; }
    var t = closed.splice(i, 1)[0]; t.starting = true; tabs.push(t); active = t.id; render();
    setTimeout(function () { t.starting = false; render(); }, 1200);
  }

  bar.addEventListener('click', function (e) {
    var x = e.target.closest('[data-close]');
    if (x) { e.stopPropagation(); askClose(x.dataset.close); return; }
    var tab = e.target.closest('.ftab');
    if (tab) { active = tab.dataset.id; closeMenu(); render(); return; }
    var more = e.target.closest('[data-more]');
    if (more) {
      e.stopPropagation();
      openMenu(more, '<div class="mlabel">More tabs</div>' + hiddenTabs().map(function (t) {
        return '<div class="mi" data-go="' + t.id + '"><span class="grow">' + t.name + '</span>' + badges(t) + '</div>';
      }).join(''));
      return;
    }
    var add = e.target.closest('[data-add]');
    if (add) {
      e.stopPropagation();
      openMenu(add, '<div class="mi" data-act="open"><span class="grow">Open folder…</span><span class="kbd">Ctrl+T</span></div>' +
        '<div class="msep"></div><div class="mlabel">Reopen closed tab · Ctrl+Shift+T</div>' +
        (closed.length ? closed.map(function (t) {
          return '<div class="mi" data-reopen="' + t.id + '"><span class="grow">' + t.name + '</span><span class="faint mono xs">' + t.path + '</span></div>';
        }).join('') : '<div class="mi disabled">Nothing closed yet</div>'));
    }
  });
  document.addEventListener('click', function (e) {
    if (!menu) return;
    var go = e.target.closest('[data-go]'); if (go) { active = go.dataset.go; closeMenu(); render(); return; }
    var ro = e.target.closest('[data-reopen]'); if (ro) { closeMenu(); reopen(ro.dataset.reopen); return; }
    var ac = e.target.closest('[data-act="open"]'); if (ac) { closeMenu(); addDialog(); return; }
    if (!e.target.closest('.menu')) closeMenu();
  });
  bar.addEventListener('dragstart', function (e) {
    var t = e.target.closest('.ftab'); if (!t) return; dragId = t.dataset.id; t.classList.add('dragging');
  });
  bar.addEventListener('dragover', function (e) {
    var t = e.target.closest('.ftab'); if (!t || !dragId) return; e.preventDefault();
    bar.querySelectorAll('.drop-before').forEach(function (x) { x.classList.remove('drop-before'); });
    t.classList.add('drop-before');
  });
  bar.addEventListener('drop', function (e) {
    var t = e.target.closest('.ftab'); if (!t || !dragId) return; e.preventDefault();
    var from = tabs.findIndex(function (x) { return x.id === dragId; }), moved = tabs.splice(from, 1)[0];
    var to = tabs.findIndex(function (x) { return x.id === t.dataset.id; });
    tabs.splice(to, 0, moved); dragId = null; render();
  });
  bar.addEventListener('dragend', function () { dragId = null; render(); });
  document.addEventListener('keydown', function (e) {
    if (!e.ctrlKey) return;
    var k = e.key.toLowerCase();
    if (e.key === 'Tab') {
      e.preventDefault();
      var i = tabs.findIndex(function (t) { return t.id === active; });
      active = tabs[(i + (e.shiftKey ? tabs.length - 1 : 1)) % tabs.length].id; render();
    } else if (k === 't' && e.shiftKey) { e.preventDefault(); if (closed[0]) reopen(closed[0].id); }
    else if (k === 't') { e.preventDefault(); addDialog(); }
    else if (k === 'w') { e.preventDefault(); askClose(active); }
  });
  window.amTabs = { addDialog: addDialog, askClose: askClose,
    setAsk: function (n) { find(active).ask = n; render(); } }; // M3: Ask me updates the badge
  render();
})();
