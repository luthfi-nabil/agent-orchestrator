// Mockup-only behaviour: theme toggle, tabs, row selection, switches, steppers, note close.
// None of this is a spec for Iced code; it only lets reviewers click through states.
(function () {
  var saved = null;
  try { saved = localStorage.getItem('am-theme'); } catch (e) {}
  if (saved) document.documentElement.setAttribute('data-theme', saved);

  document.addEventListener('click', function (e) {
    var t = e.target.closest('[data-theme-toggle]');
    if (t) {
      var next = document.documentElement.getAttribute('data-theme') === 'light' ? 'dark' : 'light';
      document.documentElement.setAttribute('data-theme', next);
      try { localStorage.setItem('am-theme', next); } catch (err) {}
      return;
    }
    var tab = e.target.closest('.tab[data-tab]');
    if (tab && !tab.disabled) {
      var group = tab.closest('[data-tabs]');
      group.querySelectorAll('.tab').forEach(function (x) { x.classList.toggle('active', x === tab); });
      document.querySelectorAll('[data-panel-group="' + group.dataset.tabs + '"]').forEach(function (p) {
        p.classList.toggle('active', p.dataset.panel === tab.dataset.tab);
      });
      return;
    }
    var sw = e.target.closest('.switch');
    if (sw) { sw.classList.toggle('on'); sw.dispatchEvent(new CustomEvent('change', { bubbles: true })); return; }
    var ck = e.target.closest('.check');
    if (ck) { ck.classList.toggle('on'); ck.textContent = ck.classList.contains('on') ? '✓' : ''; return; }
    var rc = e.target.closest('.radio-card');
    if (rc) { rc.parentElement.querySelectorAll('.radio-card').forEach(function (x) { x.classList.toggle('checked', x === rc); }); return; }
    var st = e.target.closest('.stepper button');
    if (st) {
      var v = st.parentElement.querySelector('.val');
      var n = parseInt(v.textContent, 10) + (st.dataset.step === '+' ? 1 : -1);
      var min = parseInt(st.parentElement.dataset.min || '0', 10), max = parseInt(st.parentElement.dataset.max || '99', 10);
      v.textContent = Math.max(min, Math.min(max, n));
      st.parentElement.dispatchEvent(new CustomEvent('change', { bubbles: true }));
      return;
    }
    var close = e.target.closest('.mock-note .close');
    if (close) { close.closest('.mock-note').remove(); return; }
  });
})();
