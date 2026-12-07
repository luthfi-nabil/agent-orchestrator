//! `am-helper.exe`: the small console program agent CLIs call (milestone 9, plan-m9.md 2.5).
//!
//! `agent-monitor.exe` is a windowed program with no console, so a hook or a secret command
//! cannot read standard input or print through it. This helper does both and starts in
//! milliseconds (no window, no GPU).
//!
//! - `am-helper hook <event>`: append a CLI's hook or status-line JSON to the agent's telemetry.
//! - `am-helper secret run NAME -- <command>`: run a command with a saved secret in its
//!   environment; the value is never printed.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let code = match args.get(1).map(String::as_str) {
        Some("hook") => am_engine::hook::run(args.get(2).map(String::as_str).unwrap_or("")),
        Some("secret") => am_engine::secrets::run_helper(&args[2..]),
        _ => {
            eprintln!(
                "am-helper: usage: am-helper hook <event> | am-helper secret run NAME -- <command>"
            );
            2
        }
    };
    std::process::exit(code);
}
