# Backend Developer, M13 fixes, 2026-11-18

## M13-1 done
- `SkipPermissions::from_extra_checked` parses per entry; bad entries dropped + warned (tracing code settings.skip); non-object key left untouched in app.json.
- Tests: am-core `one_bad_value_keeps_the_other_entries`, `a_key_that_is_not_an_object_is_unreadable`; am-engine `one_bad_skip_value_keeps_the_saved_false` (fails on old whole-map-default behaviour: verified).

## M13-2 done
- `skip::strip_skip_flags` + `Floor::request_command`: spawn and create requests' `command` loses known skip flags (--dangerously-skip-permissions, --dangerously-bypass-approvals-and-sandbox, --yolo, --force, --auto, --permission-mode bypassPermissions, --approval-mode yolo); logged as `skip_request_ignored` with `stripped`.
- Tests: unit `strips_every_known_skip_flag`; integration `m13_2_request_command_cannot_add_a_skip_flag` (spawn + create; fails on old code: verified).

## M13-3 done
- `Registry::peek` (read-only); `recent_entry` uses it, so only `Floor::open` migrates and logs `skip_migrated`.
- Test: am-app `recent_entry_leaves_an_old_registry_unchanged` (fails with `Registry::load`: verified).
