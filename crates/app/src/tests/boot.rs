//! Startup: which login-shell output counts as a `PATH`, and the dashboard's
//! footer.

use super::*;

/// A login shell's output is not always a `PATH`. Asserted on the parsing
/// rather than on the environment: `inherit_login_path` sets a process-wide
/// variable and forks a shell, and a test doing either would be deciding
/// what `$PATH` is for every other test in the binary.
#[test]
fn only_something_that_looks_like_a_path_replaces_the_one_we_have() {
    assert_eq!(
        usable_path("/opt/homebrew/bin:/usr/bin\n"),
        Some("/opt/homebrew/bin:/usr/bin"),
    );
    // A profile that greets you. The path is in there, and taking it would
    // mean trusting the rest of a shell that is clearly doing other things.
    assert_eq!(usable_path("Welcome!\n/usr/bin:/bin\n"), None);
    // Nothing at all: a shell that failed, or one with no profile.
    assert_eq!(usable_path(""), None);
    assert_eq!(usable_path("   \n"), None);
    // Output with no separator in it is a message, not a path.
    assert_eq!(usable_path("command not found"), None);
}

#[test]
fn dashboard_seeds_a_footer() {
    let mut ed = Editor::new();
    seed_dashboard(&mut ed, Path::new("/tmp/init.lisp"), "metal");
    assert!(ed.dashboard.footer.contains("init.lisp"));
    assert!(ed.dashboard.footer.contains("metal"));
    assert_eq!(ed.mode, zemacs_core::Mode::Dashboard);
}
