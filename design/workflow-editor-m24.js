// M24.2 mockup script (AMN-77): Workflow editor for existing AGENTS.md / CLAUDE.md / .claude\CLAUDE.md.
// Covers all 7 states from review-m24-scope.md §4.3 using the user's real example file
// (CLAUDE.md, 181 lines, CRLF), with byte-exact unedited sections, "Kept as written" chip,
// unsaved dots, empty-section warning, "file changed on disk" conflict + Disk vs Mine Compare,
// changed-sections-only Save review diff, and non-UTF-8 / >1 MB refusal.
(function () {
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;')
      .replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  var KEPT_TOOLTIP = 'This section has content the editor does not model (table, code, sub-headings, nested lists). It is saved exactly as you leave it.';

  function makeExampleSections() {
    return [
      {
        id: 'intro',
        level: 1,
        title: 'Agent Monitor workspace',
        mode: 'desc',
        kept: false,
        keptReason: null,
        dirty: false,
        text: 'Agent Monitor is a desktop application that runs and supervises a team of AI coding agents (an "agent harness").'
      },
      {
        id: 'rules',
        level: 2,
        title: 'Rules',
        mode: 'desc',
        kept: true,
        keptReason: 'nested bullets under Model fallback',
        dirty: false,
        text:
          '- Core in Rust, user interface (UI) in Iced.\n' +
          '- All code goes in `D:\\Koding\\AgentMonitor\\app\\`.\n' +
          '- Clean-room build: use original names, characters and art.\n' +
          '- Progress goes in `D:\\Koding\\AgentMonitor\\Progress\\`, one file per agent per day: `<agent>-<YYYY-MM-DD>.md`.\n' +
          '- Model fallback by quota (user, 2026-11-15): a role in `## Agents` with more than one model uses them in the order listed.\n' +
          '  - At 90% of any usage window (5-hour or weekly), new work goes to the next listed model.\n' +
          '  - At 95%, an agent already working writes progress to `Progress\\` and stops.\n' +
          '- Never commit. The user commits.\n' +
          '- When all tasks are done, remove the agents you created.'
      },
      {
        id: 'agents',
        level: 2,
        title: 'Agents',
        mode: 'desc',
        kept: true,
        keptReason: '### sub-heading, table and fenced code block',
        dirty: false,
        text:
          '- Planner (Anthropic-Opus 5.5): turns Features into a step-by-step plan with tasks.\n' +
          '- Designer (Anthropic-Opus 5.5): designs HTML mockups in `app\\design\\`, one file per screen.\n' +
          '- Frontend / Backend Developers (Anthropic-Sonnet 5.5): build the Iced UI and Rust core.\n' +
          '- Tester & Reviewer: verify acceptance criteria before merge-ready.\n\n' +
          '### Model reference (user, 2026-11-16)\n\n' +
          '| Role | 1st choice: provider / model | Fallback: provider / model |\n' +
          '|---|---|---|\n' +
          '| Planner | `claude` / `claude-opus-5-5` | none |\n' +
          '| Designer | `claude` / `claude-opus-5-5` | none |\n' +
          '| Developer | `claude` / `claude-sonnet-5-5` | `antigravity` / `claude-sonnet-5-5-medium` |\n\n' +
          '```powershell\n' +
          '# Inside a code fence — NOT split as a Markdown heading (G4)\n' +
          'cargo test -p am-core\n' +
          '```\n\n' +
          'Agents already running keep the model they started with.'
      },
      {
        id: 'queue',
        level: 2,
        title: 'Work queue',
        mode: 'list',
        listKind: 'numbered',
        kept: false,
        keptReason: null,
        dirty: false,
        items: [
          'Planner',
          'Designer (only when the task has UI) — User review gate: no code starts until approved.',
          'Backend and Frontend Developers (in parallel when the plan allows)',
          'Tester',
          'Reviewer',
          'Documentation (at each hand-off and at the end)'
        ],
        text: ''
      },
      {
        id: 'features',
        level: 2,
        title: 'Features and acceptance criteria',
        mode: 'desc',
        kept: true,
        keptReason: 'numbered items with 3- and 4-space nested bullets',
        dirty: false,
        text:
          '1. **Agents**\n' +
          '   - Create an agent with name, working folder, provider, model, role and goal.\n' +
          '   - Each agent runs in its own terminal using the user\'s existing subscription CLI.\n' +
          '2. **Orchestrator ("core agent")**\n' +
          '   - One supervisor agent per open folder; it can start, message and clear other agents.\n' +
          '… (19 more numbered features kept byte-for-byte)'
      },
      {
        id: 'priority',
        level: 2,
        title: 'Priority order (set by the user 2026-11-14)',
        mode: 'desc',
        kept: true,
        keptReason: 'no blank line after heading + nested bullets',
        dirty: false,
        text:
          '1. Core features first (Features 1-11), then high-priority additions (Features 16, 17).\n' +
          '   - Build order after milestone 5: composer (16), shared inbox (17), automations (10), hardening.\n' +
          '2. Then the medium milestones (Features 18 meeting recorder, 19 meeting assist).'
      },
      {
        id: 'specs',
        level: 2,
        title: 'Specs',
        mode: 'list',
        listKind: 'bullet',
        kept: false,
        keptReason: null,
        dirty: false,
        items: [
          'Build plan: `app\\docs\\plan.md`',
          'Build and run: `app\\docs\\run.md`',
          'Architecture and patterns: `app\\docs\\architecture.md`',
          'Research: `app\\docs\\research-subscriptions.md`'
        ],
        text: ''
      }
    ];
  }

  var STATES = {
    pick: {
      label: '1 · Open (multiple files)',
      note: 'When AGENTS.md, CLAUDE.md, and .claude\\CLAUDE.md exist in the folder, the editor lets the user pick which file to open, showing each file\'s size and provider reach.'
    },
    example: {
      label: '2 · Example file split',
      note: 'The user\'s example file (181 lines, CRLF) split by G4: Intro (H1 + paragraph), Rules as Description (nested bullets), Agents as Description (### table), Work queue as Numbered List, Specs as Bullet List.'
    },
    kept: {
      label: '3 · Kept as written',
      note: 'Agents section selected: holds a ### sub-heading, a table, and a fenced code block with a # comment. "Kept as written" chip is highlighted with its exact tooltip; List mode is disabled.'
    },
    dirty: {
      label: '4 · Unsaved changes',
      note: 'Edited sections show an accent dot (●) on the left and enable Review and save. Selecting the empty "Notes" section shows the exact empty-section warning.'
    },
    conflict: {
      label: '5 · Changed on disk (conflict)',
      note: 'The file hash changed on disk at 14:02 while you were editing. Saving is disabled; banner offers Reload (loses local edits) or Compare (Disk vs Mine).'
    },
    review: {
      label: '6 · Save review (diff)',
      note: 'Shows a unified diff of ONLY the changed sections (unedited sections remain byte-exact), plus the CLAUDE.md @AGENTS.md bridge tick box when editing AGENTS.md.'
    },
    refused: {
      label: '7 · Refused (encoding / > 1 MB)',
      note: 'Files that are not valid UTF-8 or exceed 1 MB are refused cleanly with the exact reason and an "Open in editor" button.'
    }
  };

  var state = {
    preset: 'example',
    fileName: 'CLAUDE.md',
    filePath: 'D:\\Koding\\AgentMonitor\\CLAUDE.md',
    sections: makeExampleSections(),
    selected: 'rules',
    tab: 'edit',
    compareOpen: false,
    bridgeClaude: true,
    notifyRunning: true,
    refuseKind: 'size' // 'size' | 'utf8'
  };

  function selectPreset(p) {
    state.preset = p;
    state.tab = 'edit';
    state.compareOpen = false;
    state.sections = makeExampleSections();

    if (p === 'example') {
      state.fileName = 'CLAUDE.md';
      state.filePath = 'D:\\Koding\\AgentMonitor\\CLAUDE.md';
      state.selected = 'queue';
    } else if (p === 'kept') {
      state.fileName = 'CLAUDE.md';
      state.filePath = 'D:\\Koding\\AgentMonitor\\CLAUDE.md';
      state.selected = 'agents';
    } else if (p === 'dirty') {
      state.fileName = 'AGENTS.md';
      state.filePath = 'D:\\Koding\\AgentMonitor\\AGENTS.md';
      var sp = state.sections.find(function (s) { return s.id === 'specs'; });
      sp.items.push('M24 workflow spec: `app\\docs\\plan-m24.md`');
      sp.dirty = true;
      state.sections.push({
        id: 'notes', level: 2, title: 'Release notes', mode: 'desc',
        kept: false, keptReason: null, dirty: true, text: ''
      });
      state.selected = 'notes';
    } else if (p === 'conflict') {
      state.fileName = 'AGENTS.md';
      state.filePath = 'D:\\Koding\\AgentMonitor\\AGENTS.md';
      var sp2 = state.sections.find(function (s) { return s.id === 'specs'; });
      sp2.items.push('M24 workflow spec: `app\\docs\\plan-m24.md`');
      sp2.dirty = true;
      state.selected = 'specs';
      state.compareOpen = true;
    } else if (p === 'review') {
      state.fileName = 'AGENTS.md';
      state.filePath = 'D:\\Koding\\AgentMonitor\\AGENTS.md';
      var sp3 = state.sections.find(function (s) { return s.id === 'specs'; });
      sp3.items.push('M24 workflow spec: `app\\docs\\plan-m24.md`');
      sp3.dirty = true;
      var q3 = state.sections.find(function (s) { return s.id === 'queue'; });
      q3.items.push('Package & installer (`app\\scripts\\package.ps1`)');
      q3.dirty = true;
      state.selected = 'specs';
    } else if (p === 'refused') {
      state.fileName = 'AGENTS.md';
      state.filePath = 'D:\\Koding\\AgentMonitor\\AGENTS.md';
    }
    render();
  }

  function dirtyCount() {
    return state.sections.filter(function (s) { return s.dirty; }).length;
  }

  function isEmptySection(sec) {
    if (sec.mode === 'list') return !sec.items.some(function (x) { return x.trim() !== ''; });
    return (sec.text || '').trim() === '';
  }

  function renderTopbar() {
    var dc = dirtyCount();
    return '<div class="wf-topbar">' +
      '<span class="wf-file-pill">' + esc(state.fileName) + '</span>' +
      '<span class="faint mono xs ellipsis">' + esc(state.filePath) + '</span>' +
      '<span class="wf-meta-chip">CRLF · UTF-8 · 181 lines</span>' +
      (dc > 0 ? '<span class="wf-meta-chip warn">' + dc + ' unsaved</span>' : '<span class="wf-meta-chip ok">Clean · byte-exact</span>') +
      '<span class="grow"></span>' +
      '<button class="btn sm" type="button" data-act="reload" title="Reload from disk">↻ Reload</button>' +
      '<button class="btn sm' + (state.compareOpen ? ' primary' : '') + '" type="button" data-act="toggle-compare" title="Compare disk vs mine">⇄ Compare</button>' +
      '<button class="btn sm" type="button" data-act="open-ext" title="Open in system default editor">Open in editor ↗</button>' +
      '<div class="seg sm">' +
        '<button type="button" class="' + (state.tab === 'edit' ? 'on' : '') + '" data-tab-mode="edit">Edit</button>' +
        '<button type="button" class="' + (state.tab === 'preview' ? 'on' : '') + '" data-tab-mode="preview">Preview</button>' +
      '</div>' +
    '</div>';
  }

  function renderNav() {
    var rows = state.sections.map(function (sec, idx) {
      var sel = sec.id === state.selected;
      var kindTag = sec.id === 'intro'
        ? '<span class="sec-kind">Intro</span>'
        : sec.kept
          ? '<span class="sec-kind kept" title="' + esc(KEPT_TOOLTIP) + '">Kept</span>'
          : sec.mode === 'list'
            ? '<span class="sec-kind">' + (sec.listKind === 'numbered' ? '1. List' : '• List') + '</span>'
            : '<span class="sec-kind">Desc</span>';
      return '<div class="wf-sec-row' + (sel ? ' selected' : '') + '" data-sel="' + esc(sec.id) + '">' +
        (sec.id === 'intro' ? '<span class="drag" style="visibility:hidden">⋮⋮</span>' : '<span class="drag">⋮⋮</span>') +
        (sec.dirty ? '<span class="dirty-dot" title="Edited"></span>' : '') +
        '<span class="sec-nm">' + (sec.level === 1 ? '# ' : '') + esc(sec.title || 'Untitled') + '</span>' +
        kindTag +
        (sec.id !== 'intro'
          ? '<span class="sec-acts">' +
              '<button class="wf-icon-btn" type="button" data-sec-up="' + idx + '"' + (idx <= 1 ? ' disabled' : '') + ' title="Move up">↑</button>' +
              '<button class="wf-icon-btn" type="button" data-sec-dn="' + idx + '"' + (idx === state.sections.length - 1 ? ' disabled' : '') + ' title="Move down">↓</button>' +
              '<button class="wf-icon-btn del" type="button" data-sec-del="' + idx + '" title="Remove section">×</button>' +
            '</span>'
          : '') +
      '</div>';
    }).join('');

    return '<aside class="wf-nav">' +
      '<div class="wf-nav-head">' +
        '<span class="section-label grow">Sections (' + state.sections.length + ')</span>' +
        '<button class="btn sm" type="button" data-act="add-sec">+ Section</button>' +
      '</div>' +
      '<div class="wf-nav-list">' + rows + '</div>' +
      '<div class="wf-nav-foot">' +
        '<span class="xs muted">Unedited sections stay byte-for-byte identical on save (G4).</span>' +
      '</div>' +
    '</aside>';
  }

  function renderComparePane() {
    return '<div class="wf-editor-body">' +
      '<div class="row">' +
        '<h3 class="grow">Compare: Disk (14:02) vs Mine</h3>' +
        '<button class="btn sm" type="button" data-act="reload">Reload disk version (discard mine)</button>' +
        '<button class="btn ghost sm" type="button" data-act="toggle-compare">Close compare</button>' +
      '</div>' +
      '<div class="wf-compare-grid">' +
        '<div class="col gap-2">' +
          '<span class="section-label">On disk (changed at 14:02 · sha256 8a4f…c1)</span>' +
          '<div class="wf-diff" style="max-height:300px">' +
            '<div class="wf-diff-line hdr">## Specs (disk)</div>' +
            '<div class="wf-diff-line ctx">  - Build plan: `app\\docs\\plan.md`</div>' +
            '<div class="wf-diff-line ctx">  - Build and run: `app\\docs\\run.md`</div>' +
            '<div class="wf-diff-line ctx">  - Architecture and patterns: `app\\docs\\architecture.md`</div>' +
            '<div class="wf-diff-line ctx">  - Research: `app\\docs\\research-subscriptions.md`</div>' +
            '<div class="wf-diff-line add">+ - M23a plan: `app\\docs\\plan-m23a.md`</div>' +
          '</div>' +
        '</div>' +
        '<div class="col gap-2">' +
          '<span class="section-label">Mine (unsaved in editor · opened from sha256 3b91…04)</span>' +
          '<div class="wf-diff" style="max-height:300px">' +
            '<div class="wf-diff-line hdr">## Specs (mine)</div>' +
            '<div class="wf-diff-line ctx">  - Build plan: `app\\docs\\plan.md`</div>' +
            '<div class="wf-diff-line ctx">  - Build and run: `app\\docs\\run.md`</div>' +
            '<div class="wf-diff-line ctx">  - Architecture and patterns: `app\\docs\\architecture.md`</div>' +
            '<div class="wf-diff-line ctx">  - Research: `app\\docs\\research-subscriptions.md`</div>' +
            '<div class="wf-diff-line add">+ - M24 workflow spec: `app\\docs\\plan-m24.md`</div>' +
          '</div>' +
        '</div>' +
      '</div>' +
      '<span class="hint">Copy any lines you want to keep, then click <b>Reload</b> or resolve in your external editor with <b>Open in editor ↗</b>.</span>' +
    '</div>';
  }

  function renderSectionEditor() {
    if (state.compareOpen) return '<div class="wf-main">' + renderComparePane() + '</div>';

    var sec = state.sections.find(function (s) { return s.id === state.selected; }) || state.sections[0];
    if (!sec) return '<div class="wf-main"></div>';

    var emptyWarn = isEmptySection(sec)
      ? '<div class="callout warn"><span>⚠</span><span>Section has no content; it will be saved as a heading only.</span></div>'
      : '';

    if (sec.id === 'intro') {
      return '<div class="wf-main"><div class="wf-editor-body">' +
        '<div class="row"><h3 class="grow">Intro section (before first <code>##</code>)</h3><span class="wf-meta-chip">H1 + Intro</span></div>' +
        '<div class="field"><label>Title (<code># ...</code>)</label><input class="input" type="text" data-bind="sec-title" value="' + esc(sec.title) + '"></div>' +
        '<div class="field"><label>Intro text</label><textarea class="wf-desc-box" style="min-height:110px" data-bind="sec-text">' + esc(sec.text) + '</textarea></div>' +
      '</div></div>';
    }

    var pinKeptTip = state.preset === 'kept' && sec.kept;
    var listDisabled = sec.mode === 'desc' && sec.kept;

    var keptChipHtml = sec.kept
      ? '<span class="tip-wrap tip-below' + (pinKeptTip ? ' show-tip' : '') + '">' +
          '<span class="wf-kept-chip">Kept as written</span>' +
          '<span class="tip-box">' + esc(KEPT_TOOLTIP) + '</span>' +
        '</span>'
      : '';

    var bodyHtml = '';
    if (sec.mode === 'list') {
      bodyHtml =
        '<div class="row" style="flex-wrap:wrap">' +
          '<span class="label">Items</span>' +
          '<span class="muted xs">Flat ' + (sec.listKind === 'numbered' ? 'numbered list (<code>1. </code>)' : 'bullet list (<code>- </code>)') + ' — marker kind preserved on save.</span>' +
          '<span class="grow"></span>' +
          '<div class="seg sm">' +
            '<button type="button" class="' + (sec.listKind === 'bullet' ? 'on' : '') + '" data-list-kind="bullet">• Bullets</button>' +
            '<button type="button" class="' + (sec.listKind === 'numbered' ? 'on' : '') + '" data-list-kind="numbered">1. Numbered</button>' +
          '</div>' +
        '</div>' +
        '<div class="wf-list-rows">' +
          sec.items.map(function (it, idx) {
            var mk = sec.listKind === 'numbered' ? (idx + 1) + '.' : '•';
            return '<div class="wf-list-row">' +
              '<span class="bullet-mk">' + mk + '</span>' +
              '<input class="input" type="text" data-item-idx="' + idx + '" value="' + esc(it) + '">' +
              '<button class="wf-icon-btn" type="button" data-item-up="' + idx + '"' + (idx === 0 ? ' disabled' : '') + '>↑</button>' +
              '<button class="wf-icon-btn" type="button" data-item-dn="' + idx + '"' + (idx === sec.items.length - 1 ? ' disabled' : '') + '>↓</button>' +
              '<button class="wf-icon-btn del" type="button" data-item-del="' + idx + '">×</button>' +
            '</div>';
          }).join('') +
        '</div>' +
        '<div><button class="btn sm" type="button" data-act="add-item">+ Add item</button></div>';
    } else {
      bodyHtml =
        '<div class="field">' +
          '<div class="row" style="flex-wrap:wrap">' +
            '<label class="grow">Description (verbatim Markdown)</label>' +
            (sec.keptReason ? '<span class="faint xs">Reason: ' + esc(sec.keptReason) + '</span>' : '') +
          '</div>' +
          '<textarea class="wf-desc-box" style="min-height:260px" data-bind="sec-text">' + esc(sec.text) + '</textarea>' +
          '<span class="hint">Unedited bytes are preserved 1:1 (CRLF, spacing, tables, code fences, sub-headings).</span>' +
        '</div>';
    }

    return '<div class="wf-main"><div class="wf-editor-body">' +
      '<div class="row" style="flex-wrap:wrap;gap:var(--sp-3);align-items:flex-end">' +
        '<div class="field grow" style="min-width:200px">' +
          '<label>Section title (<code>## ...</code>)</label>' +
          '<input class="input" type="text" data-bind="sec-title" value="' + esc(sec.title) + '">' +
        '</div>' +
        keptChipHtml +
        '<div class="field">' +
          '<label>Content type</label>' +
          '<div class="seg">' +
            '<span class="tip-wrap tip-below">' +
              '<button type="button" class="' + (sec.mode === 'list' ? 'on' : '') + (listDisabled ? ' disabled' : '') + '" data-sec-mode="list"' + (listDisabled ? ' disabled' : '') + '>List</button>' +
              (listDisabled ? '<span class="tip-box">Text has more than list items</span>' : '') +
            '</span>' +
            '<button type="button" class="' + (sec.mode === 'desc' ? 'on' : '') + '" data-sec-mode="desc">Description</button>' +
          '</div>' +
        '</div>' +
      '</div>' +
      emptyWarn +
      bodyHtml +
    '</div></div>';
  }

  function renderPreview() {
    var raw = state.sections.map(function (s) {
      var h = (s.level === 1 ? '# ' : '## ') + s.title + '\n\n';
      if (s.mode === 'list') {
        return h + s.items.map(function (it, i) { return (s.listKind === 'numbered' ? (i + 1) + '. ' : '- ') + it; }).join('\n');
      }
      return h + s.text;
    }).join('\n\n') + '\n';

    return '<div class="wf-preview-wrap">' +
      '<div class="wf-preview-doc"><div class="md">' +
        state.sections.map(function (s) {
          var head = s.level === 1 ? '<h1>' + esc(s.title) + '</h1>' : '<h2>' + esc(s.title) + '</h2>';
          if (s.mode === 'list') {
            var tag = s.listKind === 'numbered' ? 'ol' : 'ul';
            return head + '<' + tag + '>' + s.items.map(function (it) { return '<li>' + esc(it) + '</li>'; }).join('') + '</' + tag + '>';
          }
          return head + '<pre style="white-space:pre-wrap;font-size:12px">' + esc(s.text) + '</pre>';
        }).join('') +
      '</div></div>' +
      '<div class="col gap-2">' +
        '<span class="section-label">Raw file output (CRLF preserved)</span>' +
        '<pre class="wf-raw-pre">' + esc(raw) + '</pre>' +
      '</div>' +
    '</div>';
  }

  function renderFilePicker() {
    var files = [
      {
        name: 'AGENTS.md', path: 'D:\\Koding\\AgentMonitor\\AGENTS.md',
        meta: '4.2 KB · CRLF · updated today 13:45', rec: true,
        reach: [['Claude', true], ['agy', true], ['Codex', true], ['OpenCode', true]]
      },
      {
        name: 'CLAUDE.md', path: 'D:\\Koding\\AgentMonitor\\CLAUDE.md',
        meta: '16.4 KB · CRLF · 181 lines · contains @AGENTS.md', rec: false,
        reach: [['Claude', true], ['agy', false], ['Codex', false], ['OpenCode', false]]
      },
      {
        name: '.claude\\CLAUDE.md', path: 'D:\\Koding\\AgentMonitor\\.claude\\CLAUDE.md',
        meta: '0.8 KB · LF · local Claude instructions', rec: false,
        reach: [['Claude', true], ['agy', false], ['Codex', false], ['OpenCode', false]]
      }
    ];
    return '<div class="wf-topbar">' +
      '<span class="wf-file-pill">Choose workflow file</span>' +
      '<span class="faint mono xs">D:\\Koding\\AgentMonitor</span>' +
      '<span class="grow"></span>' +
      '<a class="btn ghost sm" href="workflow-flag-m24.html">Cancel</a>' +
    '</div>' +
    '<div class="wf-choice-stage">' +
      '<div class="col" style="align-items:center;text-align:center;max-width:540px">' +
        '<h2>3 workflow files exist in this folder</h2>' +
        '<span class="muted small">Pick which file to edit. Only root <code>AGENTS.md</code>, <code>CLAUDE.md</code> and <code>.claude\\CLAUDE.md</code> are listed.</span>' +
      '</div>' +
      '<div class="wf-pick-list">' +
        files.map(function (f) {
          var rl = '<span class="reach-line"><span class="rl-lbl">Read by:</span> ' +
            f.reach.map(function (r) {
              return '<span class="reach-item ' + (r[1] ? 'ok' : 'no') + '">' + r[0] + ' ' + (r[1] ? '✓' : '✗') + '</span>';
            }).join('<span class="reach-sep">·</span>') + '</span>';
          return '<div class="wf-pick-card' + (f.rec ? ' recommended' : '') + '" data-open-file="' + esc(f.name) + '">' +
            '<div class="col grow" style="gap:4px;min-width:240px">' +
              '<div class="row"><span class="mono" style="font-weight:700">' + esc(f.name) + '</span>' + (f.rec ? '<span class="tag m24-tag">Shared across agents</span>' : '') + '</div>' +
              '<span class="xs muted">' + esc(f.meta) + '</span>' +
              rl +
            '</div>' +
            '<button class="btn sm' + (f.rec ? ' primary' : '') + '" type="button">Edit</button>' +
          '</div>';
        }).join('') +
      '</div>' +
    '</div>';
  }

  function renderRefused() {
    var isSize = state.refuseKind === 'size';
    return '<div class="wf-topbar">' +
      '<span class="wf-file-pill">' + esc(state.fileName) + '</span>' +
      '<span class="faint mono xs">' + esc(state.filePath) + '</span>' +
      '<span class="grow"></span>' +
      '<div class="seg sm">' +
        '<button type="button" class="' + (isSize ? 'on' : '') + '" data-refuse-kind="size">Larger than 1 MB</button>' +
        '<button type="button" class="' + (!isSize ? 'on' : '') + '" data-refuse-kind="utf8">Not valid UTF-8</button>' +
      '</div>' +
    '</div>' +
    '<div class="wf-choice-stage">' +
      '<div class="panel" style="max-width:540px;width:100%;border-color:var(--danger)">' +
        '<div class="panel-head"><span style="color:var(--danger);font-weight:700">⚠</span><h3 class="grow">Cannot open ' + esc(state.fileName) + ' in the workflow editor</h3></div>' +
        '<div class="panel-body col gap-3">' +
          '<div class="callout danger"><span>✕</span><span>' +
            (isSize
              ? '<b>File is too large (1.84 MB).</b> The workflow editor only opens files up to 1 MB so edits stay fast and lossless.'
              : '<b>File is not valid UTF-8</b> (detected UTF-16 LE BOM / invalid byte sequence at offset 0). Saving would corrupt its encoding.') +
          '</span></div>' +
          '<span class="muted small">Path: <code>' + esc(state.filePath) + '</code>. Nothing on disk was changed.</span>' +
          '<div class="row" style="justify-content:flex-end;gap:var(--sp-2)">' +
            '<button class="btn" type="button" data-preset="pick">Choose another file</button>' +
            '<button class="btn primary" type="button">Open in editor ↗</button>' +
          '</div>' +
        '</div>' +
      '</div>' +
    '</div>';
  }

  function renderReviewModal() {
    var isAgents = state.fileName.toUpperCase() === 'AGENTS.MD';
    return '<div class="wf-scrim"><div class="dialog" style="width:min(680px,100%)">' +
      '<div class="dialog-head">' +
        '<h3 class="grow">Review changes before saving</h3>' +
        '<span class="wf-file-pill">' + esc(state.fileName) + '</span>' +
      '</div>' +
      '<div class="dialog-body" style="gap:var(--sp-3);padding:var(--sp-4) var(--sp-5)">' +
        '<div class="row" style="flex-wrap:wrap">' +
          '<span class="mono xs muted grow">' + esc(state.filePath) + '</span>' +
          '<span class="wf-meta-chip ok">5 unedited sections kept byte-for-byte</span>' +
          '<span class="wf-meta-chip">CRLF preserved</span>' +
        '</div>' +
        '<div class="wf-diff">' +
          '<div class="wf-diff-line kept-note">… 3 unedited sections above (Intro, Rules, Agents) kept byte-for-byte …</div>' +
          '<div class="wf-diff-line hdr">@@ ## Work queue (changed) @@</div>' +
          '<div class="wf-diff-line ctx">  5. Reviewer</div>' +
          '<div class="wf-diff-line ctx">  6. Documentation (at each hand-off and at the end)</div>' +
          '<div class="wf-diff-line add">+ 7. Package &amp; installer (`app\\scripts\\package.ps1`)</div>' +
          '<div class="wf-diff-line kept-note">… 2 unedited sections (Features and acceptance criteria, Priority order) kept byte-for-byte …</div>' +
          '<div class="wf-diff-line hdr">@@ ## Specs (changed) @@</div>' +
          '<div class="wf-diff-line ctx">  - Research: `app\\docs\\research-subscriptions.md`</div>' +
          '<div class="wf-diff-line add">+ - M24 workflow spec: `app\\docs\\plan-m24.md`</div>' +
        '</div>' +

        (isAgents
          ? '<div class="mt-checkrow">' +
              '<span class="check' + (state.bridgeClaude ? ' on' : '') + '" data-toggle="bridgeClaude">' + (state.bridgeClaude ? '✓' : '') + '</span>' +
              '<div class="col" style="gap:2px">' +
                '<span class="small"><b>Add <code>@AGENTS.md</code> to CLAUDE.md so Claude agents read it</b></span>' +
                '<span class="xs muted">adds 1 line at the top of CLAUDE.md (already checked: not yet present)</span>' +
              '</div>' +
            '</div>'
          : '') +

        '<div class="mt-checkrow">' +
          '<span class="check' + (state.notifyRunning ? ' on' : '') + '" data-toggle="notifyRunning">' + (state.notifyRunning ? '✓' : '') + '</span>' +
          '<div class="col" style="gap:2px">' +
            '<span class="small"><b>Tell the 3 running agents to re-read it</b></span>' +
            '<span class="xs muted">3 running agents use the old version. Queues a note; no forced restart (G6).</span>' +
          '</div>' +
        '</div>' +

        '<div class="row" style="flex-wrap:wrap;padding:6px var(--sp-3);border:1px solid var(--border);border-radius:var(--r-md);background:var(--bg-app)">' +
          '<span class="reach-line">' +
            '<span class="rl-lbl">Read by:</span> ' +
            '<span class="reach-item ' + ((isAgents ? state.bridgeClaude : true) ? 'ok' : 'no') + '">Claude ' + ((isAgents ? state.bridgeClaude : true) ? '✓' : '✗') + '</span>' +
            '<span class="reach-sep">·</span>' +
            '<span class="reach-item ' + (isAgents ? 'ok' : 'no') + '">agy ' + (isAgents ? '✓' : '✗') + '</span>' +
            '<span class="reach-sep">·</span>' +
            '<span class="reach-item ' + (isAgents ? 'ok' : 'no') + '">Codex ' + (isAgents ? '✓' : '✗') + '</span>' +
          '</span>' +
          '<span class="grow"></span>' +
          '<span class="xs faint">Hash check: expect sha256 3b91…04</span>' +
        '</div>' +
      '</div>' +
      '<div class="dialog-foot">' +
        '<span class="xs muted grow">Atomic write · refuses if file changed on disk</span>' +
        '<button class="btn" type="button" data-preset="dirty">Back</button>' +
        '<button class="btn primary" type="button" data-preset="example">Save</button>' +
      '</div>' +
    '</div></div>';
  }

  function render() {
    var sw = document.getElementById('editor-switcher');
    if (sw) {
      sw.innerHTML = Object.keys(STATES).map(function (k) {
        return '<button class="btn sm' + (k === state.preset ? ' on' : '') + '" type="button" data-preset="' + k + '">' + esc(STATES[k].label) + '</button>';
      }).join('');
    }
    var note = document.getElementById('editor-note');
    if (note) note.textContent = STATES[state.preset].note;

    var ws = document.getElementById('editor-workspace');
    if (!ws) return;

    if (state.preset === 'pick') { ws.innerHTML = renderFilePicker(); return; }
    if (state.preset === 'refused') { ws.innerHTML = renderRefused(); return; }

    var isConflict = state.preset === 'conflict';
    var conflictBanner = isConflict
      ? '<div class="wf-banner danger">' +
          '<span class="wf-ic">⚠</span>' +
          '<div class="wf-copy">' +
            '<span class="wf-main">AGENTS.md changed on disk at 14:02 since you opened it. Saving is off. Reload (your edits are lost) or Compare.</span>' +
          '</div>' +
          '<div class="wf-acts">' +
            '<button class="btn sm" type="button" data-act="reload">Reload</button>' +
            '<button class="btn sm primary" type="button" data-act="toggle-compare">' + (state.compareOpen ? 'Hide compare' : 'Compare') + '</button>' +
          '</div>' +
        '</div>'
      : '';

    var dc = dirtyCount();
    var canSave = dc > 0 && !isConflict;
    var isAgents = state.fileName.toUpperCase() === 'AGENTS.MD';

    ws.innerHTML =
      renderTopbar() +
      conflictBanner +
      (state.tab === 'preview'
        ? renderPreview()
        : '<div class="wf-split">' + renderNav() + renderSectionEditor() + '</div>') +
      '<div class="wf-foot">' +
        '<span class="reach-line">' +
          '<span class="rl-lbl">Read by:</span> ' +
          '<span class="reach-item ok">Claude ✓</span><span class="reach-sep">·</span>' +
          '<span class="reach-item ' + (isAgents ? 'ok' : 'no') + '">agy ' + (isAgents ? '✓' : '✗') + '</span><span class="reach-sep">·</span>' +
          '<span class="reach-item ' + (isAgents ? 'ok' : 'no') + '">Codex ' + (isAgents ? '✓' : '✗') + '</span>' +
        '</span>' +
        '<span class="grow"></span>' +
        '<button class="btn" type="button" data-preset="pick">Switch file</button>' +
        '<button class="btn primary" type="button" data-preset="review"' + (canSave ? '' : ' disabled') + '>Review and save</button>' +
      '</div>' +
      (state.preset === 'review' ? renderReviewModal() : '');
  }

  function curSec() { return state.sections.find(function (s) { return s.id === state.selected; }); }

  document.addEventListener('click', function (e) {
    var pr = e.target.closest('[data-preset]');
    if (pr) { selectPreset(pr.dataset.preset); return; }

    var ws = document.getElementById('editor-workspace');
    if (!ws || !ws.contains(e.target)) return;

    var openF = e.target.closest('[data-open-file]');
    if (openF) {
      state.fileName = openF.dataset.openFile;
      state.filePath = 'D:\\Koding\\AgentMonitor\\' + state.fileName;
      state.preset = 'example';
      state.selected = 'rules';
      render();
      return;
    }

    var rk = e.target.closest('[data-refuse-kind]');
    if (rk) { state.refuseKind = rk.dataset.refuseKind; render(); return; }

    var tog = e.target.closest('[data-toggle]');
    if (tog) { state[tog.dataset.toggle] = !state[tog.dataset.toggle]; render(); return; }

    var tm = e.target.closest('[data-tab-mode]');
    if (tm) { state.tab = tm.dataset.tabMode; state.compareOpen = false; render(); return; }

    var secUp = e.target.closest('[data-sec-up]');
    if (secUp) {
      e.stopPropagation();
      var si = parseInt(secUp.dataset.secUp, 10);
      if (si > 1) {
        var stmp = state.sections[si - 1];
        state.sections[si - 1] = state.sections[si];
        state.sections[si] = stmp;
        state.sections[si - 1].dirty = true;
        render();
      }
      return;
    }
    var secDn = e.target.closest('[data-sec-dn]');
    if (secDn) {
      e.stopPropagation();
      var sj = parseInt(secDn.dataset.secDn, 10);
      if (sj > 0 && sj < state.sections.length - 1) {
        var stmp2 = state.sections[sj + 1];
        state.sections[sj + 1] = state.sections[sj];
        state.sections[sj] = stmp2;
        state.sections[sj + 1].dirty = true;
        render();
      }
      return;
    }
    var secDel = e.target.closest('[data-sec-del]');
    if (secDel) {
      e.stopPropagation();
      var sd = parseInt(secDel.dataset.secDel, 10);
      if (sd > 0) {
        state.sections.splice(sd, 1);
        state.selected = state.sections[Math.min(sd, state.sections.length - 1)].id;
        render();
      }
      return;
    }

    var sel = e.target.closest('[data-sel]');
    if (sel) { state.selected = sel.dataset.sel; state.compareOpen = false; render(); return; }

    var act = e.target.closest('[data-act]');
    if (act) {
      var a = act.dataset.act;
      if (a === 'reload') { selectPreset('example'); }
      else if (a === 'toggle-compare') { state.compareOpen = !state.compareOpen; render(); }
      else if (a === 'add-sec') {
        var id = 'sec-' + Date.now();
        state.sections.push({ id: id, level: 2, title: 'New section', mode: 'list', listKind: 'bullet', kept: false, dirty: true, items: [''], text: '' });
        state.selected = id;
        render();
      } else if (a === 'add-item') {
        var s = curSec();
        if (s && s.mode === 'list') { s.items.push(''); s.dirty = true; render(); }
      }
      return;
    }

    var lk = e.target.closest('[data-list-kind]');
    if (lk) {
      var s1 = curSec();
      if (s1) { s1.listKind = lk.dataset.listKind; s1.dirty = true; render(); }
      return;
    }

    var sm = e.target.closest('[data-sec-mode]');
    if (sm && !sm.disabled) {
      var s2 = curSec();
      if (s2 && sm.dataset.secMode === 'desc' && s2.mode === 'list') {
        s2.text = s2.items.map(function (it, i) { return (s2.listKind === 'numbered' ? (i + 1) + '. ' : '- ') + it; }).join('\n');
        s2.mode = 'desc';
        s2.dirty = true;
        render();
      }
      return;
    }

    var iu = e.target.closest('[data-item-up]');
    if (iu) {
      var sc = curSec(), idx = parseInt(iu.dataset.itemUp, 10);
      if (sc && idx > 0) { var t = sc.items[idx - 1]; sc.items[idx - 1] = sc.items[idx]; sc.items[idx] = t; sc.dirty = true; render(); }
      return;
    }
    var idn = e.target.closest('[data-item-dn]');
    if (idn) {
      var sc2 = curSec(), idx2 = parseInt(idn.dataset.itemDn, 10);
      if (sc2 && idx2 < sc2.items.length - 1) { var t2 = sc2.items[idx2 + 1]; sc2.items[idx2 + 1] = sc2.items[idx2]; sc2.items[idx2] = t2; sc2.dirty = true; render(); }
      return;
    }
    var idel = e.target.closest('[data-item-del]');
    if (idel) {
      var sc3 = curSec(), idx3 = parseInt(idel.dataset.itemDel, 10);
      if (sc3) { sc3.items.splice(idx3, 1); sc3.dirty = true; render(); }
    }
  });

  document.addEventListener('input', function (e) {
    var ws = document.getElementById('editor-workspace');
    if (!ws || !ws.contains(e.target)) return;
    var s = curSec();
    if (!s) return;
    if (e.target.dataset.bind === 'sec-title') { s.title = e.target.value; s.dirty = true; }
    else if (e.target.dataset.bind === 'sec-text') { s.text = e.target.value; s.dirty = true; }
    else if (e.target.dataset.itemIdx != null) {
      var i = parseInt(e.target.dataset.itemIdx, 10);
      if (!isNaN(i)) { s.items[i] = e.target.value; s.dirty = true; }
    }
  });

  render();
})();
