// M3 mockup-only: a tiny markdown renderer for Ask me and the plan board.
// Covers what the Iced markdown widget draws: headings, paragraphs, bold, italic,
// inline code, code blocks, lists, task lists, quotes, rules and links. No tables, no raw HTML.
(function () {
  function esc(s) { return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;'); }
  function inline(s) {
    return esc(s)
      .replace(/`([^`]+)`/g, '<code>$1</code>')
      .replace(/\*\*([^*]+)\*\*/g, '<b>$1</b>')
      .replace(/(^|[^*])\*([^*]+)\*/g, '$1<i>$2</i>')
      .replace(/\[([^\]]+)\]\(([^)]+)\)/g, '<a href="$2">$1</a>');
  }
  window.amMarkdown = function (src) {
    var lines = src.replace(/\r/g, '').split('\n'), out = [], i = 0, list = null, para = [];
    function flushPara() { if (para.length) { out.push('<p>' + inline(para.join(' ')) + '</p>'); para = []; } }
    function closeList() { if (list) { out.push('</' + list + '>'); list = null; } }
    function openList(t) { if (list !== t) { closeList(); out.push('<' + t + '>'); list = t; } }
    while (i < lines.length) {
      var l = lines[i], m;
      if (/^```/.test(l)) {
        flushPara(); closeList(); var code = []; i++;
        while (i < lines.length && !/^```/.test(lines[i])) code.push(esc(lines[i++]));
        out.push('<pre><code>' + code.join('\n') + '</code></pre>'); i++; continue;
      }
      if (!l.trim()) { flushPara(); closeList(); i++; continue; }
      if ((m = /^(#{1,3})\s+(.*)$/.exec(l))) { flushPara(); closeList(); var n = m[1].length; out.push('<h' + n + '>' + inline(m[2]) + '</h' + n + '>'); i++; continue; }
      if (/^---+$/.test(l.trim())) { flushPara(); closeList(); out.push('<hr>'); i++; continue; }
      if ((m = /^>\s?(.*)$/.exec(l))) { flushPara(); closeList(); out.push('<blockquote>' + inline(m[1]) + '</blockquote>'); i++; continue; }
      if ((m = /^\s*[-*]\s+\[( |x)\]\s+(.*)$/.exec(l))) {
        flushPara(); openList('ul');
        out.push('<li class="task' + (m[1] === 'x' ? ' on' : '') + '"><span class="box">' + (m[1] === 'x' ? '✓' : '') + '</span>' + inline(m[2]) + '</li>');
        i++; continue;
      }
      if ((m = /^\s*[-*]\s+(.*)$/.exec(l))) { flushPara(); openList('ul'); out.push('<li>' + inline(m[1]) + '</li>'); i++; continue; }
      if ((m = /^\s*\d+[.)]\s+(.*)$/.exec(l))) { flushPara(); openList('ol'); out.push('<li>' + inline(m[1]) + '</li>'); i++; continue; }
      closeList(); para.push(l.trim()); i++;
    }
    flushPara(); closeList();
    return out.join('\n');
  };
})();
