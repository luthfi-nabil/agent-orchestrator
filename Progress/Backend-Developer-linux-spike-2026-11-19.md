# Backend Developer (Linux spike) 2026-11-19

- Done: copy of am-core, am-term, am-engine (no media), am-helper built and tested in Docker `rust:1-bookworm` (-j 2, 3 GB). 0 compile errors. Tests 658 pass / 11 fail / 2 ignored.
- Probes: portable-pty works; kill only ends the direct child plus session hangup (setsid, nohup, trap-HUP children survive); keyring is a mock store on Linux (set ok, get NoEntry).
- Report: `app/docs/spike-linux.md` (breaks, fixes, about 27 h). No product code changed, nothing committed.
- Next: lead decides on the server front end; fixes are listed in section 6 of the report.
