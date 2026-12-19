// M24.2 mockup script (AMN-77): Workflow creator (AGENTS.md).
// Generic template modeled on the example file's 5 sections (no AgentMonitor text, no models).
// Supports all 7 states from review-m24-scope.md §4.2 plus live editing, List <-> Description,
// placeholder highlighting, live Markdown preview, Save review with diff/bridges/Read-by table,
// toast, and read-only folder error.
(function () {
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;').replace(/</g, '&lt;')
      .replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  function hasPlaceholder(s) {
    return /<[^<>\n]{2,60}>/.test(String(s || ''));
  }

  function highlightPh(s) {
    return esc(s).replace(/&lt;([^&<>]{2,60})&gt;/g, '<span class="wf-ph">&lt;$1&gt;</span>');
  }

  function countPlaceholders(doc) {
    var all = [doc.title, doc.intro];
    doc.sections.forEach(function (sec) {
      all.push(sec.title);
      if (sec.mode === 'list') all = all.concat(sec.items);
      else all.push(sec.text);
    });
    var n = 0;
    all.forEach(function (str) {
      var m = String(str || '').match(/<[^<>\n]{2,60}>/g);
      if (m) n += m.length;
    });
    return n;
  }

  // Exact generic template from review-m24-scope.md §4.2
  function makeTemplateDoc() {
    return {
      title: '<Project name>',
      intro: '<One line: what this project is.>',
      sections: [
        {
          id: 'rules',
          title: 'Rules',
          mode: 'list',
          listKind: 'bullet',
          items: [
            'Code goes in <folder>.',
            'Write progress in <folder>, one file per agent per day.',
            'Never commit; the user commits.',
            'Ask before deleting files or running anything that cannot be undone.',
            'When all tasks are done, remove the agents you created.'
          ],
          text: ''
        },
        {
          id: 'agents',
          title: 'Agents',
          mode: 'list',
          listKind: 'bullet',
          items: [
            'Planner: turns the request into a step-by-step plan with tasks.',
            'Designer: designs the screens as mockups (only when there is UI).',
            'Developer: builds from the plan and mockups.',
            'Tester: tests each acceptance criterion; reports pass or fail per criterion.',
            'Reviewer: reviews the code against the plan; blocks until issues are fixed.',
            'Documentation: keeps progress notes and user docs current.'
          ],
          text: ''
        },
        {
          id: 'queue',
          title: 'Work queue',
          mode: 'list',
          listKind: 'numbered',
          items: [
            'Planner',
            'Designer (only when the task has UI). No code starts until the user approves the plan and mockups.',
            'Developers',
            'Tester',
            'Reviewer',
            'Documentation'
          ],
          text: ''
        },
        {
          id: 'features',
          title: 'Features and acceptance criteria',
          mode: 'desc',
          listKind: 'bullet',
          items: [],
          text: '1. **<Feature>**\n   - <What must be true for it to be done.>'
        },
        {
          id: 'specs',
          title: 'Specs',
          mode: 'list',
          listKind: 'bullet',
          items: [
            'Plan: <docs/plan.md>',
            'Build and run: <docs/run.md>'
          ],
          text: ''
        }
      ]
    };
  }

  function makeEmptyDoc() {
    return {
      title: '<Project name>',
      intro: '',
      sections: [
        { id: 's1', title: 'Rules', mode: 'list', listKind: 'bullet', items: [''], text: '' }
      ]
    };
  }

  function canParseFlatList(text) {
    var lines = String(text || '').split(/\r?\n/).filter(function (l) { return l.trim() !== ''; });
    if (!lines.length) return { ok: true, kind: 'bullet', items: [''] };
    var bulletRe = /^[-*] (.*)$/;
    var numRe = /^\d+\. (.*)$/;
    var allBullet = lines.every(function (l) { return bulletRe.test(l); });
    if (allBullet) {
      return { ok: true, kind: 'bullet', items: lines.map(function (l) { return l.replace(bulletRe, '$1'); }) };
    }
    var allNum = lines.every(function (l) { return numRe.test(l); });
    if (allNum) {
      return { ok: true, kind: 'numbered', items: lines.map(function (l) { return l.replace(numRe, '$1'); }) };
    }
    return { ok: false };
  }

  function sectionToMarkdown(sec) {
    var out = '## ' + (sec.title || 'Untitled') + '\n\n';
    if (sec.mode === 'list') {
      var rows = sec.items.filter(function (x) { return x.trim() !== ''; });
      if (!rows.length) return out;
      out += rows.map(function (item, idx) {
        return (sec.listKind === 'numbered' ? (idx + 1) + '. ' : '- ') + item;
      }).join('\n');
    } else {
      out += (sec.text || '').replace(/\s+$/, '');
    }
    return out;
  }

  function docToMarkdown(doc) {
    var parts = ['# ' + (doc.title || '<Project name>')];
    if ((doc.intro || '').trim()) parts.push(doc.intro.trim());
    doc.sections.forEach(function (sec) {
      parts.push(sectionToMarkdown(sec));
    });
    return parts.join('\n\n') + '\n';
  }

  // Minimal safe Markdown -> HTML preview (matching screens/md.rs subset + placeholder pills)
  function renderInline(s) {
    var h = highlightPh(s);
    h = h.replace(/`([^`]+)`/g, '<code>$1</code>');
    h = h.replace(/\*\*([^*]+)\*\*/g, '<b>$1</b>');
    return h;
  }

  function docToPreviewHtml(doc) {
    var h = '<h1>' + renderInline(doc.title || '<Project name>') + '</h1>';
    if ((doc.intro || '').trim()) {
      h += '<p>' + renderInline(doc.intro.trim()) + '</p>';
    }
    doc.sections.forEach(function (sec) {
      h += '<h2>' + renderInline(sec.title || 'Untitled') + '</h2>';
      if (sec.mode === 'list') {
        var rows = sec.items.filter(function (x) { return x.trim() !== ''; });
        if (!rows.length) {
          h += '<p class="faint small"><i>(Empty section — heading only)</i></p>';
        } else {
          var tag = sec.listKind === 'numbered' ? 'ol' : 'ul';
          h += '<' + tag + '>' + rows.map(function (r) { return '<li>' + renderInline(r) + '</li>'; }).join('') + '</' + tag + '>';
        }
      } else {
        var lines = String(sec.text || '').split(/\r?\n/);
        lines.forEach(function (line) {
          if (!line.trim()) return;
          if (/^\s*[-*] /.test(line)) {
            h += '<div style="padding-left:20px">• ' + renderInline(line.replace(/^\s*[-*] /, '')) + '</div>';
          } else {
            h += '<p style="margin:4px 0">' + renderInline(line) + '</p>';
          }
        });
      }
    });
    return h;
  }

  // ---------- Workspace state ----------
  var STATES = {
    choice: {
      label: '1 · Start choice',
      note: 'First screen when clicking "Create workflow" on a folder without a workflow file: choose the generic multi-agent template or start empty.'
    },
    edit: {
      label: '2 · Edit template',
      note: 'Generic template loaded (5 sections, generic placeholders highlighted in amber). Select any section on the left, edit rows, add/remove/reorder, or switch Bullets | Numbered.'
    },
    switchMode: {
      label: '3 · List ↔ Description',
      note: 'Shows List ↔ Description behaviour: "Features and acceptance criteria" has nested bullets so List is disabled with tooltip "Text has more than list items". Switch to "Rules" to toggle freely both ways.'
    },
    preview: {
      label: '4 · Preview tab',
      note: 'Live Markdown preview of AGENTS.md beside the generated raw Markdown. Placeholders in <angle brackets> stay highlighted until replaced.'
    },
    review: {
      label: '5 · Save review dialog',
      note: 'Review before writing: full diff, CLAUDE.md @AGENTS.md bridge tick box (default on), optional GEMINI.md tick box (when floor has a Gemini agent), live "Read by" table, and running-agent note tick box.'
    },
    saved: {
      label: '6 · Saved + toast',
      note: 'After clicking Save: atomic write finishes, bridge is updated, queued re-read note goes to running agents, and a green confirmation toast appears.'
    },
    error: {
      label: '7 · Error (read-only)',
      note: 'When the project folder cannot be written (read-only / permission denied), nothing is half-written and a clear error banner lets you retry or cancel.'
    }
  };

  var state = {
    preset: 'edit',
    doc: makeTemplateDoc(),
    selected: 'rules', // 'intro' or section id
    tab: 'edit',       // 'edit' | 'preview'
    bridgeClaude: true,
    claudeExists: false,
    hasGeminiAgent: true,
    bridgeGemini: true,
    notifyRunning: true,
    nextSecId: 10
  };

  function selectPreset(p) {
    state.preset = p;
    if (p === 'edit') {
      state.tab = 'edit';
      if (state.selected === 'features') state.selected = 'rules';
    } else if (p === 'switchMode') {
      state.tab = 'edit';
      state.selected = 'features';
    } else if (p === 'preview') {
      state.tab = 'preview';
    } else if (p === 'review' || p === 'saved' || p === 'error') {
      state.tab = 'edit';
    }
    render();
  }

  function reachRows() {
    var rows = [
      { prov: 'Claude Code', onFloor: true, ok: state.bridgeClaude, why: state.bridgeClaude ? 'via @AGENTS.md in CLAUDE.md' : 'parent D:\\Koding\\CLAUDE.md hides AGENTS.md (G1)' },
      { prov: 'Antigravity (agy)', onFloor: true, ok: true, why: 'reads AGENTS.md directly' },
      { prov: 'Codex', onFloor: true, ok: true, why: 'reads AGENTS.md directly' },
      { prov: 'OpenCode', onFloor: false, ok: true, why: 'reads AGENTS.md directly' }
    ];
    if (state.hasGeminiAgent) {
      rows.push({
        prov: 'Gemini CLI', onFloor: true, ok: state.bridgeGemini,
        why: state.bridgeGemini ? 'via @AGENTS.md in GEMINI.md (after spike)' : 'reads GEMINI.md only (start brief fallback)'
      });
    }
    rows.push({ prov: 'Cursor', onFloor: false, ok: null, why: 'unverified · start brief names AGENTS.md' });
    return rows;
  }

  function reachInlineHtml() {
    var floorRows = reachRows().filter(function (r) { return r.onFloor; });
    return '<span class="reach-line"><span class="rl-lbl">Read by:</span> ' +
      floorRows.map(function (r) {
        var cls = r.ok === true ? 'ok' : r.ok === false ? 'no' : 'unv';
        var sym = r.ok === true ? '✓' : r.ok === false ? '✗' : '?';
        var shortName = r.prov.replace(' Code', '').replace('Antigravity (agy)', 'agy').replace(' CLI', '');
        return '<span class="reach-item ' + cls + '">' + esc(shortName) + ' ' + sym + '</span>';
      }).join('<span class="reach-sep">·</span>') +
    '</span>';
  }

  function renderTopbar(phCount) {
    return '<div class="wf-topbar">' +
      '<span class="wf-file-pill">AGENTS.md</span>' +
      '<span class="faint mono xs ellipsis">D:\\Projects\\billing-api\\AGENTS.md</span>' +
      '<span class="wf-meta-chip">New file · CRLF</span>' +
      (phCount > 0 ? '<span class="wf-meta-chip warn">' + phCount + ' placeholder' + (phCount === 1 ? '' : 's') + ' left</span>' : '<span class="wf-meta-chip ok">All placeholders filled</span>') +
      '<span class="grow"></span>' +
      '<div class="seg sm">' +
        '<button type="button" class="' + (state.tab === 'edit' ? 'on' : '') + '" data-tab-mode="edit">Edit</button>' +
        '<button type="button" class="' + (state.tab === 'preview' ? 'on' : '') + '" data-tab-mode="preview">Preview</button>' +
      '</div>' +
    '</div>';
  }

  function renderNav() {
    var introHasPh = hasPlaceholder(state.doc.title) || hasPlaceholder(state.doc.intro);
    var rows = '<div class="wf-sec-row' + (state.selected === 'intro' ? ' selected' : '') + '" data-sel="intro">' +
      '<span class="drag" style="visibility:hidden">⋮⋮</span>' +
      '<span class="sec-nm"># ' + esc(state.doc.title || 'Title & Intro') + '</span>' +
      (introHasPh ? '<span class="sec-kind ph">&lt;…&gt;</span>' : '<span class="sec-kind">Intro</span>') +
    '</div>';

    rows += state.doc.sections.map(function (sec, idx) {
      var sel = state.selected === sec.id;
      var kindLbl = sec.mode === 'list' ? (sec.listKind === 'numbered' ? '1. List' : '• List') : 'Desc';
      var secPh = hasPlaceholder(sec.title) || (sec.mode === 'list' ? sec.items.some(hasPlaceholder) : hasPlaceholder(sec.text));
      return '<div class="wf-sec-row' + (sel ? ' selected' : '') + '" data-sel="' + esc(sec.id) + '">' +
        '<span class="drag" title="Drag or use arrows to reorder">⋮⋮</span>' +
        '<span class="sec-nm">' + esc(sec.title || 'Untitled') + '</span>' +
        (secPh ? '<span class="sec-kind ph" title="Contains placeholder">&lt;…&gt;</span>' : '') +
        '<span class="sec-kind">' + kindLbl + '</span>' +
        '<span class="sec-acts">' +
          '<button class="wf-icon-btn" type="button" data-sec-up="' + idx + '"' + (idx === 0 ? ' disabled' : '') + ' title="Move up">↑</button>' +
          '<button class="wf-icon-btn" type="button" data-sec-dn="' + idx + '"' + (idx === state.doc.sections.length - 1 ? ' disabled' : '') + ' title="Move down">↓</button>' +
          '<button class="wf-icon-btn del" type="button" data-sec-del="' + idx + '" title="Remove section">×</button>' +
        '</span>' +
      '</div>';
    }).join('');

    return '<aside class="wf-nav">' +
      '<div class="wf-nav-head">' +
        '<span class="section-label grow">Sections (' + state.doc.sections.length + ')</span>' +
        '<button class="btn sm" type="button" data-act="add-sec">+ Section</button>' +
      '</div>' +
      '<div class="wf-nav-list">' + rows + '</div>' +
      '<div class="wf-nav-foot">' +
        '<span class="xs muted">Sections map 1:1 to <code>## Heading</code> blocks in <code>AGENTS.md</code>.</span>' +
      '</div>' +
    '</aside>';
  }

  function renderSectionEditor() {
    if (state.selected === 'intro') {
      return '<div class="wf-main"><div class="wf-editor-body">' +
        '<div class="row"><h3 class="grow">Document title &amp; Intro</h3><span class="wf-meta-chip">H1 + Intro</span></div>' +
        '<div class="field">' +
          '<label>Project title (<code># ...</code>)</label>' +
          '<input class="input' + (hasPlaceholder(state.doc.title) ? ' has-ph' : '') + '" type="text" data-bind="doc-title" value="' + esc(state.doc.title) + '">' +
        '</div>' +
        '<div class="field">' +
          '<label>Intro</label>' +
          '<textarea class="wf-desc-box' + (hasPlaceholder(state.doc.intro) ? ' has-ph' : '') + '" style="min-height:110px" data-bind="doc-intro" placeholder="One line: what this project is.">' + esc(state.doc.intro) + '</textarea>' +
          '<span class="hint">Appears directly under the <code>#</code> title before the first <code>##</code> section.</span>' +
        '</div>' +
      '</div></div>';
    }

    var sec = state.doc.sections.find(function (s) { return s.id === state.selected; }) || state.doc.sections[0];
    if (!sec) {
      return '<div class="wf-main"><div class="empty"><b>No sections yet</b><span>Click <b>+ Section</b> on the left to add one.</span></div></div>';
    }

    var canList = sec.mode === 'list' ? { ok: true } : canParseFlatList(sec.text);
    var listBtnDisabled = sec.mode === 'desc' && !canList.ok;
    var showPinnedTip = state.preset === 'switchMode' && listBtnDisabled;

    var secPhCount = 0;
    var checkStrs = [sec.title].concat(sec.mode === 'list' ? sec.items : [sec.text]);
    checkStrs.forEach(function (s) { var m = String(s || '').match(/<[^<>\n]{2,60}>/g); if (m) secPhCount += m.length; });

    var bodyHtml = '';
    if (sec.mode === 'list') {
      bodyHtml =
        '<div class="row" style="flex-wrap:wrap">' +
          '<span class="label">Items</span>' +
          '<span class="muted xs">Each row becomes a ' + (sec.listKind === 'numbered' ? 'numbered (<code>1. </code>)' : 'bullet (<code>- </code>)') + ' line in <code>AGENTS.md</code>.</span>' +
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
              '<input class="input' + (hasPlaceholder(it) ? ' has-ph' : '') + '" type="text" data-item-idx="' + idx + '" value="' + esc(it) + '" placeholder="Type an item…">' +
              '<button class="wf-icon-btn" type="button" data-item-up="' + idx + '"' + (idx === 0 ? ' disabled' : '') + ' title="Move row up">↑</button>' +
              '<button class="wf-icon-btn" type="button" data-item-dn="' + idx + '"' + (idx === sec.items.length - 1 ? ' disabled' : '') + ' title="Move row down">↓</button>' +
              '<button class="wf-icon-btn del" type="button" data-item-del="' + idx + '" title="Remove item">×</button>' +
            '</div>';
          }).join('') +
        '</div>' +
        '<div><button class="btn sm" type="button" data-act="add-item">+ Add item</button></div>';
    } else {
      bodyHtml =
        '<div class="field">' +
          '<div class="row"><label class="grow">Description (Markdown, kept verbatim)</label><span class="faint xs mono">Cascadia Mono</span></div>' +
          '<textarea class="wf-desc-box' + (hasPlaceholder(sec.text) ? ' has-ph' : '') + '" data-bind="sec-text" placeholder="Write Markdown text, nested lists, tables or code blocks…">' + esc(sec.text) + '</textarea>' +
          '<span class="hint">Written back as-is without re-flowing. Switch back to <b>List</b> anytime if every non-blank line is a flat list item.</span>' +
        '</div>';
    }

    return '<div class="wf-main"><div class="wf-editor-body">' +
      '<div class="row" style="flex-wrap:wrap;gap:var(--sp-3);align-items:flex-end">' +
        '<div class="field grow" style="min-width:220px">' +
          '<label>Section title (<code>## ...</code>)</label>' +
          '<input class="input" type="text" data-bind="sec-title" value="' + esc(sec.title) + '" placeholder="e.g. Rules, Agents, Work queue">' +
        '</div>' +
        '<div class="field">' +
          '<label>Content type</label>' +
          '<div class="row" style="gap:var(--sp-2)">' +
            '<div class="seg">' +
              '<span class="tip-wrap tip-below' + (showPinnedTip ? ' show-tip' : '') + '">' +
                '<button type="button" class="' + (sec.mode === 'list' ? 'on' : '') + (listBtnDisabled ? ' disabled' : '') + '" data-sec-mode="list"' + (listBtnDisabled ? ' disabled' : '') + '>List</button>' +
                (listBtnDisabled ? '<span class="tip-box">Text has more than list items</span>' : '') +
              '</span>' +
              '<button type="button" class="' + (sec.mode === 'desc' ? 'on' : '') + '" data-sec-mode="desc">Description</button>' +
            '</div>' +
          '</div>' +
        '</div>' +
      '</div>' +
      (secPhCount > 0
        ? '<div class="wf-ph-bar"><span style="color:var(--warn);font-weight:700">✎</span><span><b>' + secPhCount + ' placeholder' + (secPhCount === 1 ? '' : 's') + '</b> in <code>&lt;angle brackets&gt;</code> — replace with your project details before saving (highlighted inputs).</span></div>'
        : '') +
      bodyHtml +
    '</div></div>';
  }

  function renderPreviewPane() {
    var md = docToMarkdown(state.doc);
    return '<div class="wf-preview-wrap">' +
      '<div class="wf-preview-doc"><div class="md">' + docToPreviewHtml(state.doc) + '</div></div>' +
      '<div class="col gap-2">' +
        '<div class="row"><span class="section-label grow">Generated AGENTS.md</span><span class="faint mono xs">' + md.split('\n').length + ' lines · CRLF</span></div>' +
        '<pre class="wf-raw-pre">' + highlightPh(md) + '</pre>' +
        '<span class="hint">Preview uses the same Markdown renderer as <code>screens/md.rs</code>. Placeholders in <code>&lt;...&gt;</code> stay highlighted until replaced.</span>' +
      '</div>' +
    '</div>';
  }

  function renderReviewModal() {
    var md = docToMarkdown(state.doc);
    var mdLines = md.replace(/\n$/, '').split('\n');
    var claudeAction = state.claudeExists ? 'adds 1 line at the top of CLAUDE.md' : 'creates CLAUDE.md';
    var rows = reachRows();

    return '<div class="wf-scrim"><div class="dialog" style="width:min(680px,100%)">' +
      '<div class="dialog-head">' +
        '<h3 class="grow">Review and save workflow</h3>' +
        '<span class="wf-file-pill">AGENTS.md</span>' +
      '</div>' +
      '<div class="dialog-body" style="gap:var(--sp-3);padding:var(--sp-4) var(--sp-5)">' +
        '<div class="row" style="flex-wrap:wrap">' +
          '<span class="mono xs muted grow">D:\\Projects\\billing-api\\AGENTS.md</span>' +
          '<span class="wf-meta-chip">+' + mdLines.length + ' lines · new file</span>' +
        '</div>' +
        '<div class="wf-diff">' +
          '<div class="wf-diff-line hdr">+++ D:\\Projects\\billing-api\\AGENTS.md (new file, CRLF)</div>' +
          mdLines.slice(0, 14).map(function (l) {
            return '<div class="wf-diff-line add">+ ' + esc(l) + '</div>';
          }).join('') +
          (mdLines.length > 14 ? '<div class="wf-diff-line kept-note">… ' + (mdLines.length - 14) + ' more lines in AGENTS.md</div>' : '') +
          (state.bridgeClaude
            ? '<div class="wf-diff-line hdr">+++ D:\\Projects\\billing-api\\CLAUDE.md (' + claudeAction + ')</div>' +
              '<div class="wf-diff-line add">+ @AGENTS.md</div>' +
              (state.claudeExists ? '<div class="wf-diff-line add">+</div><div class="wf-diff-line ctx">  # Existing local notes</div>' : '')
            : '') +
          (state.hasGeminiAgent && state.bridgeGemini
            ? '<div class="wf-diff-line hdr">+++ D:\\Projects\\billing-api\\GEMINI.md (creates GEMINI.md)</div>' +
              '<div class="wf-diff-line add">+ @AGENTS.md</div>'
            : '') +
        '</div>' +

        /* Bridge tick boxes */
        '<div class="col gap-2">' +
          '<div class="mt-checkrow">' +
            '<span class="check' + (state.bridgeClaude ? ' on' : '') + '" data-toggle="bridgeClaude">' + (state.bridgeClaude ? '✓' : '') + '</span>' +
            '<div class="col" style="gap:2px">' +
              '<span class="small"><b>Add <code>@AGENTS.md</code> to CLAUDE.md so Claude agents read it</b></span>' +
              '<span class="xs muted">' + claudeAction + ' · never touches parent <code>D:\\Koding\\CLAUDE.md</code> ' +
                '<button class="btn ghost sm" style="height:20px;font-size:11px;padding:0 6px" type="button" data-toggle="claudeExists">(' + (state.claudeExists ? 'simulate: no CLAUDE.md' : 'simulate: CLAUDE.md exists') + ')</button>' +
              '</span>' +
            '</div>' +
          '</div>' +

          (state.hasGeminiAgent
            ? '<div class="mt-checkrow">' +
                '<span class="check' + (state.bridgeGemini ? ' on' : '') + '" data-toggle="bridgeGemini">' + (state.bridgeGemini ? '✓' : '') + '</span>' +
                '<div class="col" style="gap:2px">' +
                  '<span class="small"><b>Add <code>@AGENTS.md</code> to GEMINI.md</b> <span class="tag">Gemini agent on floor</span></span>' +
                  '<span class="xs muted">creates GEMINI.md · shown only when this floor has a Gemini agent (Decision 11)</span>' +
                '</div>' +
              '</div>'
            : '') +

          '<div class="mt-checkrow">' +
            '<span class="check' + (state.notifyRunning ? ' on' : '') + '" data-toggle="notifyRunning">' + (state.notifyRunning ? '✓' : '') + '</span>' +
            '<div class="col" style="gap:2px">' +
              '<span class="small"><b>Tell the 3 running agents to re-read it</b></span>' +
              '<span class="xs muted">Queues a note to each running agent; no forced restart (G6, Decision 5).</span>' +
            '</div>' +
          '</div>' +
        '</div>' +

        /* Read-by table */
        '<div class="panel" style="background:var(--bg-app)">' +
          '<div class="panel-head" style="min-height:34px;padding:4px var(--sp-3)">' +
            '<span class="section-label grow">Read by (per provider)</span>' +
            '<button class="btn ghost sm" style="height:22px;font-size:11px" type="button" data-toggle="hasGeminiAgent">' + (state.hasGeminiAgent ? 'Hide Gemini agent' : 'Simulate Gemini agent on floor') + '</button>' +
          '</div>' +
          '<table class="reach-tbl"><thead><tr><th>Provider</th><th>Reads it</th><th>How</th></tr></thead><tbody>' +
            rows.map(function (r) {
              var badge = r.ok === true
                ? '<span style="color:var(--ok);font-weight:700">✓ Yes</span>'
                : r.ok === false
                  ? '<span style="color:var(--danger);font-weight:700">✗ No</span>'
                  : '<span style="color:var(--warn);font-weight:700">? Unverified</span>';
              return '<tr>' +
                '<td><b>' + esc(r.prov) + '</b>' + (r.onFloor ? ' <span class="tag" style="margin-left:4px">on floor</span>' : '') + '</td>' +
                '<td>' + badge + '</td>' +
                '<td class="muted">' + esc(r.why) + '</td>' +
              '</tr>';
            }).join('') +
          '</tbody></table>' +
        '</div>' +
      '</div>' +
      '<div class="dialog-foot">' +
        '<span class="xs muted grow">Atomic write · start brief names <code>AGENTS.md</code> for every provider</span>' +
        '<button class="btn" type="button" data-act="review-back">Back</button>' +
        '<button class="btn primary" type="button" data-act="review-save">Save</button>' +
      '</div>' +
    '</div></div>';
  }

  function render() {
    var sw = document.getElementById('creator-switcher');
    if (sw) {
      sw.innerHTML = Object.keys(STATES).map(function (k) {
        return '<button class="btn sm' + (k === state.preset ? ' on' : '') + '" type="button" data-preset="' + k + '">' + esc(STATES[k].label) + '</button>';
      }).join('');
    }
    var note = document.getElementById('creator-note');
    if (note) note.textContent = STATES[state.preset].note;

    var ws = document.getElementById('creator-workspace');
    if (!ws) return;

    if (state.preset === 'choice') {
      ws.innerHTML =
        '<div class="wf-topbar">' +
          '<span class="wf-file-pill">AGENTS.md</span>' +
          '<span class="faint mono xs">D:\\Projects\\billing-api\\AGENTS.md</span>' +
          '<span class="grow"></span>' +
          '<a class="btn ghost sm" href="workflow-flag-m24.html">Cancel</a>' +
        '</div>' +
        '<div class="wf-choice-stage">' +
          '<div class="col" style="align-items:center;text-align:center;max-width:520px">' +
            '<h2>Create a multi-agent workflow file</h2>' +
            '<span class="muted small">Creates <code>AGENTS.md</code> at the project root so every agent on this floor shares the same rules, roles and work queue.</span>' +
          '</div>' +
          '<div class="wf-choice-grid">' +
            '<button class="wf-choice-card primary-opt" type="button" data-act="start-template">' +
              '<span class="tag m24-tag" style="align-self:flex-start">Recommended</span>' +
              '<span class="ttl">From template</span>' +
              '<span class="desc">Starts with 5 generic sections — <b>Rules</b>, <b>Agents</b>, <b>Work queue</b>, <b>Features and acceptance criteria</b>, and <b>Specs</b> — with highlighted placeholders to fill in.</span>' +
              '<span class="xs muted" style="margin-top:auto;padding-top:var(--sp-2)">Modeled on the example workflow · no model names hard-coded</span>' +
            '</button>' +
            '<button class="wf-choice-card" type="button" data-act="start-empty">' +
              '<span class="tag" style="align-self:flex-start">Blank</span>' +
              '<span class="ttl">Empty</span>' +
              '<span class="desc">Starts with just a project title, intro and one blank section so you can build your own structure with List or Description blocks.</span>' +
              '<span class="xs muted" style="margin-top:auto;padding-top:var(--sp-2)">Add as many sections as you want</span>' +
            '</button>' +
          '</div>' +
        '</div>';
      return;
    }

    var phCount = countPlaceholders(state.doc);
    var errBanner = state.preset === 'error'
      ? '<div class="wf-banner danger">' +
          '<span class="wf-ic">⚠</span>' +
          '<div class="wf-copy">' +
            '<span class="wf-main">Could not save D:\\Projects\\billing-api\\AGENTS.md: folder is read-only (Access is denied, os error 5).</span>' +
            '<span class="wf-sub">No file was changed. Check folder permissions or remove the read-only flag, then try saving again.</span>' +
          '</div>' +
          '<div class="wf-acts">' +
            '<button class="btn sm" type="button" data-act="open-review">Try again</button>' +
            '<button class="btn ghost sm" type="button" data-preset="edit">Dismiss</button>' +
          '</div>' +
        '</div>'
      : '';

    var body = state.tab === 'preview'
      ? renderPreviewPane()
      : '<div class="wf-split">' + renderNav() + renderSectionEditor() + '</div>';

    var toast = state.preset === 'saved'
      ? '<div class="wf-toast">' +
          '<span class="ok-mk">✓</span>' +
          '<span class="grow"><b>Saved AGENTS.md</b>' +
            (state.bridgeClaude ? (state.claudeExists ? ' · added @AGENTS.md to CLAUDE.md' : ' · created CLAUDE.md (@AGENTS.md)') : '') +
            (state.notifyRunning ? ' · queued re-read note to 3 running agents' : '') +
          '</span>' +
          '<a class="btn sm" href="workflow-editor-m24.html">Open in editor</a>' +
          '<button class="btn ghost sm" type="button" data-preset="edit">✕</button>' +
        '</div>'
      : '';

    ws.innerHTML =
      renderTopbar(phCount) +
      errBanner +
      body +
      toast +
      '<div class="wf-foot">' +
        reachInlineHtml() +
        '<span class="grow"></span>' +
        '<button class="btn" type="button" data-preset="choice">Cancel</button>' +
        '<button class="btn primary" type="button" data-act="open-review">Review and save</button>' +
      '</div>' +
      (state.preset === 'review' ? renderReviewModal() : '');
  }

  function currentSection() {
    return state.doc.sections.find(function (s) { return s.id === state.selected; });
  }

  document.addEventListener('click', function (e) {
    var pr = e.target.closest('[data-preset]');
    if (pr) { selectPreset(pr.dataset.preset); return; }

    var ws = document.getElementById('creator-workspace');
    if (!ws || !ws.contains(e.target)) return;

    var tabBtn = e.target.closest('[data-tab-mode]');
    if (tabBtn) {
      state.tab = tabBtn.dataset.tabMode;
      state.preset = state.tab === 'preview' ? 'preview' : 'edit';
      render();
      return;
    }

    var tog = e.target.closest('[data-toggle]');
    if (tog) {
      var k = tog.dataset.toggle;
      state[k] = !state[k];
      render();
      return;
    }

    var act = e.target.closest('[data-act]');
    if (act) {
      var a = act.dataset.act;
      if (a === 'start-template') { state.doc = makeTemplateDoc(); state.selected = 'rules'; selectPreset('edit'); }
      else if (a === 'start-empty') { state.doc = makeEmptyDoc(); state.selected = 's1'; selectPreset('edit'); }
      else if (a === 'add-sec') {
        var id = 'sec-' + (++state.nextSecId);
        state.doc.sections.push({ id: id, title: 'New section', mode: 'list', listKind: 'bullet', items: [''], text: '' });
        state.selected = id;
        render();
      } else if (a === 'add-item') {
        var s = currentSection();
        if (s && s.mode === 'list') { s.items.push(''); render(); }
      } else if (a === 'open-review') { selectPreset('review'); }
      else if (a === 'review-back') { selectPreset('edit'); }
      else if (a === 'review-save') { selectPreset('saved'); }
      return;
    }

    var secUp = e.target.closest('[data-sec-up]');
    if (secUp) {
      e.stopPropagation();
      var i = parseInt(secUp.dataset.secUp, 10);
      if (i > 0) {
        var tmp = state.doc.sections[i - 1];
        state.doc.sections[i - 1] = state.doc.sections[i];
        state.doc.sections[i] = tmp;
        render();
      }
      return;
    }
    var secDn = e.target.closest('[data-sec-dn]');
    if (secDn) {
      e.stopPropagation();
      var j = parseInt(secDn.dataset.secDn, 10);
      if (j < state.doc.sections.length - 1) {
        var tmp2 = state.doc.sections[j + 1];
        state.doc.sections[j + 1] = state.doc.sections[j];
        state.doc.sections[j] = tmp2;
        render();
      }
      return;
    }
    var secDel = e.target.closest('[data-sec-del]');
    if (secDel) {
      e.stopPropagation();
      var d = parseInt(secDel.dataset.secDel, 10);
      state.doc.sections.splice(d, 1);
      state.selected = state.doc.sections[Math.min(d, state.doc.sections.length - 1)]
        ? state.doc.sections[Math.min(d, state.doc.sections.length - 1)].id : 'intro';
      render();
      return;
    }

    var sel = e.target.closest('[data-sel]');
    if (sel) { state.selected = sel.dataset.sel; render(); return; }

    var modeBtn = e.target.closest('[data-sec-mode]');
    if (modeBtn && !modeBtn.disabled) {
      var sec = currentSection();
      if (!sec) return;
      var target = modeBtn.dataset.secMode;
      if (target === 'desc' && sec.mode === 'list') {
        sec.text = sec.items.map(function (it, idx) {
          return (sec.listKind === 'numbered' ? (idx + 1) + '. ' : '- ') + it;
        }).join('\n');
        sec.mode = 'desc';
        render();
      } else if (target === 'list' && sec.mode === 'desc') {
        var parsed = canParseFlatList(sec.text);
        if (parsed.ok) {
          sec.mode = 'list';
          sec.listKind = parsed.kind;
          sec.items = parsed.items;
          render();
        }
      }
      return;
    }

    var lk = e.target.closest('[data-list-kind]');
    if (lk) {
      var sec2 = currentSection();
      if (sec2) { sec2.listKind = lk.dataset.listKind; render(); }
      return;
    }

    var iu = e.target.closest('[data-item-up]');
    if (iu) {
      var s1 = currentSection(), idx1 = parseInt(iu.dataset.itemUp, 10);
      if (s1 && idx1 > 0) { var t1 = s1.items[idx1 - 1]; s1.items[idx1 - 1] = s1.items[idx1]; s1.items[idx1] = t1; render(); }
      return;
    }
    var idn = e.target.closest('[data-item-dn]');
    if (idn) {
      var s2 = currentSection(), idx2 = parseInt(idn.dataset.itemDn, 10);
      if (s2 && idx2 < s2.items.length - 1) { var t2 = s2.items[idx2 + 1]; s2.items[idx2 + 1] = s2.items[idx2]; s2.items[idx2] = t2; render(); }
      return;
    }
    var idel = e.target.closest('[data-item-del]');
    if (idel) {
      var s3 = currentSection(), idx3 = parseInt(idel.dataset.itemDel, 10);
      if (s3) {
        s3.items.splice(idx3, 1);
        if (!s3.items.length) s3.items.push('');
        render();
      }
    }
  });

  document.addEventListener('input', function (e) {
    var ws = document.getElementById('creator-workspace');
    if (!ws || !ws.contains(e.target)) return;
    var el = e.target;
    if (el.dataset.bind === 'doc-title') { state.doc.title = el.value; }
    else if (el.dataset.bind === 'doc-intro') { state.doc.intro = el.value; }
    else if (el.dataset.bind === 'sec-title') {
      var s = currentSection();
      if (s) {
        s.title = el.value;
        var navNm = ws.querySelector('.wf-sec-row.selected .sec-nm');
        if (navNm) navNm.textContent = s.title || 'Untitled';
      }
    } else if (el.dataset.bind === 'sec-text') {
      var s2 = currentSection();
      if (s2) s2.text = el.value;
    } else if (el.dataset.itemIdx != null) {
      var s3 = currentSection();
      var idx = parseInt(el.dataset.itemIdx, 10);
      if (s3 && !isNaN(idx)) {
        s3.items[idx] = el.value;
        el.classList.toggle('has-ph', hasPlaceholder(el.value));
      }
    }
  });

  render();
})();
