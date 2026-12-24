//! M27 tester (AMN-178), A9.2: the drift partial-failure case left open in AMN-144. One of three
//! adoption targets cannot be written (read-only file): the others are still adopted, the failed one
//! reports its own error, keeps its bytes and stays in `remaining`, and no temp file is left behind.

mod common;
use common::{cfg, project, tmp, Rig};

use am_core::workflow::WorkflowTarget;
use am_core::FloorLayout;
use am_engine::{
    EngineCommand, EngineEvent, WorkflowEvent, WorkflowResolveAction, WorkflowResolveRequest,
};
use std::time::{Duration, Instant};

fn wait<T>(rig: &mut Rig, cur: &mut usize, mut pick: impl FnMut(&WorkflowEvent) -> Option<T>) -> T {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(15) {
        rig.drain();
        while *cur < rig.events.len() {
            let e = &rig.events[*cur];
            *cur += 1;
            if let EngineEvent::Workflow(w) = e {
                if let Some(v) = pick(w) {
                    return v;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out");
}

#[test]
fn a9_2_one_unwritable_target_fails_alone_and_the_rest_is_adopted() {
    let p = project();
    let layout = FloorLayout::new(&p);
    std::fs::create_dir_all(layout.saved_config_md().parent().unwrap()).unwrap();
    std::fs::create_dir_all(p.join(".claude")).unwrap();
    let master = layout.saved_config_md();
    std::fs::write(&master, "old\n").unwrap();
    for (f, t) in [
        ("AGENTS.md", "new\r\n"),
        ("CLAUDE.md", "claude\n"),
        (".claude/CLAUDE.md", "dot\n"),
    ] {
        std::fs::write(p.join(f), t).unwrap();
    }
    std::fs::File::options()
        .write(true)
        .open(&master)
        .unwrap()
        .set_times(
            std::fs::FileTimes::new()
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(60)),
        )
        .unwrap();
    let mut c = cfg();
    c.workflow_scan_every = Duration::from_millis(80);
    c.app_json = Some(tmp("drift-app-json").join("app.json"));
    let mut rig = Rig::open_with(&p, c);
    let mut cur = 0;
    rig.h.send(EngineCommand::WorkflowStatus);
    let drift = wait(&mut rig, &mut cur, |e| match e {
        WorkflowEvent::Status(s) if s.drift.len() == 3 => Some(s.drift.clone()),
        _ => None,
    });
    let mut revisions = vec![drift[0].master.clone()];
    revisions.extend(drift.iter().map(|d| d.root.clone()));
    // CLAUDE.md becomes read-only after the scan: it verifies (same bytes) but cannot be replaced.
    let ro = p.join("CLAUDE.md");
    let mut perm = std::fs::metadata(&ro).unwrap().permissions();
    perm.set_readonly(true);
    std::fs::set_permissions(&ro, perm).unwrap();
    rig.h.send(EngineCommand::WorkflowResolve(Box::new(
        WorkflowResolveRequest {
            action: WorkflowResolveAction::UseNew,
            source: WorkflowTarget::AgentsMd,
            destinations: vec![WorkflowTarget::ClaudeMd, WorkflowTarget::DotClaudeMd],
            expected: revisions,
        },
    )));
    let res = wait(&mut rig, &mut cur, |e| match e {
        WorkflowEvent::Resolved(r) => Some(r.clone()),
        _ => None,
    });
    println!(
        "OUTCOMES {:?}\nREMAINING {:?}\nERROR {:?}",
        res.outcomes,
        res.remaining.iter().map(|d| d.target).collect::<Vec<_>>(),
        res.error
    );
    let by = |t| res.outcomes.iter().find(|o| o.target == t).unwrap();
    assert!(res.error.is_none(), "the run itself is not refused");
    assert!(by(WorkflowTarget::SavedConfigMd).error.is_none());
    assert!(by(WorkflowTarget::DotClaudeMd).error.is_none());
    assert!(
        by(WorkflowTarget::ClaudeMd).error.is_some(),
        "the read-only file reports its own error"
    );
    assert_eq!(std::fs::read(&master).unwrap(), b"new\r\n");
    assert_eq!(
        std::fs::read(p.join(".claude/CLAUDE.md")).unwrap(),
        b"new\r\n"
    );
    assert_eq!(
        std::fs::read(&ro).unwrap(),
        b"claude\n",
        "nothing overwritten"
    );
    assert_eq!(std::fs::read(p.join("AGENTS.md")).unwrap(), b"new\r\n");
    assert!(
        res.remaining
            .iter()
            .any(|d| d.target == WorkflowTarget::ClaudeMd),
        "the failed target is still drift"
    );
    let leftovers: Vec<_> = std::fs::read_dir(&p)
        .unwrap()
        .chain(std::fs::read_dir(p.join(".claude")).unwrap())
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.contains(".tmp") || n.ends_with(".new") || n.contains("~"))
        .collect();
    assert!(leftovers.is_empty(), "temp files left: {leftovers:?}");
    let mut perm = std::fs::metadata(&ro).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    std::fs::set_permissions(&ro, perm).unwrap();
}
