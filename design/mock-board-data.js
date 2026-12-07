// M3 mockup-only sample data, shared by board.html and ask-me.html.
// Shape follows plan.md 3.x task card: { id, title, status, assignee, priority, deps[], humanQA[] }
// plus fields the app derives for display (history comes from log.jsonl, see decisions on index.html).
// humanQA entry: { q, askedAt, from, a, answeredAt } ; extra display-only field: delivered.
window.AM_AGENTS = {
  'lead':        { av: 'LD', cls: 'lead', role: 'orchestrator' },
  'api-dev':     { av: 'AD', cls: '',     role: 'Backend developer' },
  'ui-dev':      { av: 'UD', cls: '',     role: 'Frontend developer' },
  'qa':          { av: 'QA', cls: '',     role: 'Tester' },
  'reviewer':    { av: 'RV', cls: '',     role: 'Code reviewer' },
  'researcher':  { av: 'RS', cls: '',     role: 'Library research' },
  'temp-7f3a':   { av: 'T',  cls: 'temp', role: 'temp', gone: false },
  'temp-51c0':   { av: 'T',  cls: 'temp', role: 'temp', gone: true, note: 'temp ended 2 days ago' },
  'planner':     { av: 'PL', cls: '',     role: 'Planner', gone: true, note: 'archived' },
  'docs-writer': { av: 'DW', cls: '',     role: 'Documentation', gone: true, note: 'archived' }
};

window.AM_CARDS = [
  { id: 'INV-17', title: 'PDF export for invoices', status: 'todo', assignee: null, priority: 2, deps: ['INV-11'], humanQA: [], created: 'lead · today 09:40' },
  { id: 'INV-18', title: 'Rate-limit the public invoice API', status: 'todo', assignee: 'api-dev', priority: 2, deps: [], humanQA: [], created: 'lead · today 09:41' },
  { id: 'INV-19', title: 'Empty state for the invoice list', status: 'todo', assignee: 'ui-dev', priority: 3, deps: ['INV-15'], humanQA: [], created: 'you · today 10:05' },

  { id: 'INV-15', title: 'Show VAT on the invoice list', status: 'doing', assignee: 'ui-dev', priority: 1, deps: ['INV-16'], humanQA: [], created: 'lead · yesterday 16:12' },
  { id: 'INV-16', title: 'Add vat_rate column with migration and backfill', status: 'doing', assignee: 'temp-7f3a', priority: 1, deps: [], humanQA: [], created: 'lead · today 11:02' },
  { id: 'INV-13', title: 'Review rounding in totals', status: 'doing', assignee: 'reviewer', priority: 2, deps: ['INV-14'], humanQA: [
      { q: 'Banker\'s rounding or half-up for totals?', askedAt: 'yesterday 15:20', from: 'reviewer',
        a: 'Half-even (banker\'s), same as the accounting export.', answeredAt: 'yesterday 15:31', delivered: 'delivered · hook' } ],
    created: 'lead · yesterday 14:50' },

  { id: 'INV-12', title: 'Currency for EU customers', status: 'blocked', assignee: 'api-dev', priority: 1, deps: [], created: 'lead · today 08:55',
    humanQA: [ { from: 'api-dev', askedAt: '12 min ago', a: null, answeredAt: null,
      q: '## Which currency do EU invoices use?\n\nThe customer table has `country` but no currency. I see three ways to go:\n\n1. **Always EUR** for EU countries, convert at invoice time.\n2. **Customer setting**: add a `currency` column, default EUR, editable per customer.\n3. **Per invoice**: pick the currency when the invoice is created.\n\nOption 2 is my pick: one migration, and the totals code already takes a currency code.\n\n```sql\nALTER TABLE customers ADD COLUMN currency CHAR(3) NOT NULL DEFAULT \'EUR\';\n```\n\n> Blocked until you choose. INV-17 (PDF export) waits on the same answer.' } ] },
  { id: 'INV-11', title: 'Invoice number format', status: 'blocked', assignee: 'reviewer', priority: 2, deps: [], created: 'lead · yesterday 17:30',
    humanQA: [ { from: 'reviewer', askedAt: '41 min ago', a: null, answeredAt: null,
      q: 'The spec says invoice numbers are *sequential*, but the code uses `INV-{year}-{uuid8}`.\n\nShould I:\n\n- [ ] keep the UUID suffix (no gaps check needed), or\n- [ ] switch to a gap-free counter per year, like `2026-000123`?\n\nTax rules in some EU countries require gap-free numbering. See [the review note](agent-detail.html).' } ] },
  { id: 'INV-20', title: 'Release plan for v0.4', status: 'blocked', assignee: 'lead', priority: 2, deps: [], created: 'lead · today 12:10',
    humanQA: [ { from: 'lead', askedAt: '2 h ago', a: null, answeredAt: null,
      q: 'Can v0.4 ship **without** PDF export (INV-17)?\n\nEverything else is on track for Friday. PDF export depends on the currency answer on INV-12, so it may slip a week.\n\nReply *yes* to ship without it, or *no* to hold the release.' } ] },
  { id: 'INV-10', title: 'Seed data for the demo tenant', status: 'blocked', assignee: 'qa', priority: 3, deps: ['INV-16'], humanQA: [], created: 'lead · yesterday 11:00', blockedBy: 'dependency INV-16' },

  { id: 'INV-14', title: 'Invoice totals endpoint', status: 'done', assignee: 'api-dev', priority: 1, deps: [], humanQA: [], created: 'lead · yesterday 10:00' },
  { id: 'INV-9',  title: 'Line items table', status: 'done', assignee: 'ui-dev', priority: 2, deps: [], humanQA: [
      { q: 'Show line items as a table or as cards on narrow windows?', askedAt: '2 days ago', from: 'ui-dev', a: 'Table; let it scroll sideways under 700 px.', answeredAt: '2 days ago', delivered: 'delivered · screen' } ],
    created: 'lead · 3 days ago' },
  { id: 'INV-8',  title: 'Draft the build plan', status: 'done', assignee: 'planner', priority: 1, deps: [], humanQA: [], created: 'you · 5 days ago' },
  { id: 'INV-7',  title: 'Schema for invoices and customers', status: 'done', assignee: 'temp-51c0', priority: 1, deps: [], humanQA: [], created: 'lead · 4 days ago' },
  { id: 'INV-6',  title: 'README and run guide', status: 'done', assignee: 'docs-writer', priority: 3, deps: [], humanQA: [], created: 'lead · 5 days ago' }
];
