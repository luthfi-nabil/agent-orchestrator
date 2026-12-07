//! Engine errors in the UI (milestone 9, plan-m9.md 2.2 and 2.8): a toast with the agent and the
//! text, "Details" with the code and time, a drawer with the newest 50, the engine-stopped
//! banner and the one-line recovery notice. State and rules only; drawing is in `screens/faults.rs`.

use crate::bridge::FaultView;
use crate::model::FloorId;

/// Errors kept per floor.
pub const KEEP: usize = 50;
/// Ticks (66 ms) a toast stays: about 8 seconds.
pub const TOAST_TICKS: u32 = 120;

#[derive(Debug, Clone)]
pub struct Fault {
    pub floor: FloorId,
    pub view: FaultView,
}

#[derive(Debug, Clone)]
pub enum FaultMsg {
    DismissToast,
    ToggleDetails,
    ToggleDrawer,
    CloseDrawer,
    ClearAll,
    DismissRecovery,
    ShowRecovery,
}

#[derive(Debug, Default)]
pub struct FaultUi {
    /// Newest last.
    pub list: Vec<Fault>,
    pub toast: Option<Fault>,
    pub toast_left: u32,
    pub details: bool,
    pub drawer: bool,
    /// First line of an engine panic: the red banner. Not dismissible.
    pub stopped: Option<String>,
    /// "Recovered after the last close: ..." until dismissed.
    pub recovery: Option<String>,
}

impl FaultUi {
    pub fn push(&mut self, floor: FloorId, view: FaultView) {
        let f = Fault { floor, view };
        self.list.push(f.clone());
        // Keep the newest KEEP of this floor.
        let n = self.list.iter().filter(|x| x.floor == floor).count();
        if n > KEEP {
            if let Some(i) = self.list.iter().position(|x| x.floor == floor) {
                self.list.remove(i);
            }
        }
        self.toast = Some(f);
        self.toast_left = TOAST_TICKS;
        self.details = false;
    }

    pub fn tick(&mut self) {
        if self.toast_left > 0 {
            self.toast_left -= 1;
            if self.toast_left == 0 && !self.details {
                self.toast = None;
            }
        }
    }

    /// Errors of one floor, newest first.
    pub fn of(&self, floor: Option<FloorId>) -> Vec<&Fault> {
        self.list
            .iter()
            .rev()
            .filter(|f| Some(f.floor) == floor)
            .collect()
    }

    pub fn count(&self, floor: Option<FloorId>) -> usize {
        self.list.iter().filter(|f| Some(f.floor) == floor).count()
    }

    /// Returns true when the recovery notice asked to open the event log.
    pub fn apply(&mut self, m: FaultMsg) -> bool {
        match m {
            FaultMsg::DismissToast => {
                self.toast = None;
                self.toast_left = 0;
                self.details = false;
            }
            FaultMsg::ToggleDetails => {
                self.details = !self.details;
                if self.details {
                    // Reading the details keeps the toast until it is dismissed.
                    self.toast_left = 0;
                }
            }
            FaultMsg::ToggleDrawer => self.drawer = !self.drawer,
            FaultMsg::CloseDrawer => self.drawer = false,
            FaultMsg::ClearAll => {
                self.list.clear();
                self.toast = None;
                self.drawer = false;
            }
            FaultMsg::DismissRecovery => self.recovery = None,
            FaultMsg::ShowRecovery => {
                self.recovery = None;
                return true;
            }
        }
        false
    }
}

/// "Details" text: the code and the time.
pub fn details_line(v: &FaultView) -> String {
    format!("{} · {}", v.code, v.time)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fv(code: &str, agent: Option<&str>) -> FaultView {
        FaultView {
            code: code.into(),
            is_error: true,
            agent: agent.map(str::to_owned),
            text: format!("{code} failed"),
            time: "2026-11-17T10:00:00Z".into(),
        }
    }

    #[test]
    fn keeps_the_newest_fifty_per_floor() {
        let mut u = FaultUi::default();
        for i in 0..60 {
            u.push(1, fv(&format!("queue.e{i}"), None));
        }
        u.push(2, fv("router.x", None));
        assert_eq!(u.count(Some(1)), KEEP);
        assert_eq!(u.count(Some(2)), 1);
        assert_eq!(u.of(Some(1))[0].view.code, "queue.e59");
        assert_eq!(u.of(Some(1)).last().unwrap().view.code, "queue.e10");
    }

    #[test]
    fn toast_expires_unless_details_are_open() {
        let mut u = FaultUi::default();
        u.push(1, fv("queue.full", Some("builder")));
        assert!(u.toast.is_some());
        u.apply(FaultMsg::ToggleDetails);
        for _ in 0..TOAST_TICKS + 2 {
            u.tick();
        }
        assert!(u.toast.is_some(), "stays while details are open");
        u.apply(FaultMsg::DismissToast);
        assert!(u.toast.is_none());
        u.push(1, fv("queue.full", None));
        for _ in 0..TOAST_TICKS + 2 {
            u.tick();
        }
        assert!(u.toast.is_none());
        assert_eq!(u.count(Some(1)), 2, "the drawer keeps them");
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn recovery_show_asks_for_the_log_and_clears_the_line() {
        let mut u = FaultUi::default();
        u.recovery = Some("Recovered after the last close: 1 temp repaired".into());
        assert!(u.apply(FaultMsg::ShowRecovery));
        assert!(u.recovery.is_none());
    }
}
