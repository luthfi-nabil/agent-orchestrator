//! The version of the build: one number for the whole workspace, the git commit and the date
//! of that commit (milestone 9, H4e). The window title, the About dialog, `VERSION.txt` and the
//! `app-start` event all read these.

/// The workspace version (`Cargo.toml`).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Short git commit of the build, or `unknown` outside a checkout.
pub const COMMIT: &str = env!("AM_GIT_COMMIT");
/// Date of that commit (`YYYY-MM-DD`), or `unknown`.
pub const BUILD_DATE: &str = env!("AM_BUILD_DATE");

/// `1.0.0 (abc1234, 2026-11-17)`.
pub fn long() -> String {
    format!("{VERSION} ({COMMIT}, {BUILD_DATE})")
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_version_is_stamped() {
        assert!(super::long().starts_with(super::VERSION));
        assert!(super::long().contains(super::COMMIT));
        assert!(super::long().contains(super::VERSION));
    }
}
