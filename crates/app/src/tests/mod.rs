//! The binary's unit tests, one file per topic, named for the code file they
//! test. The fixture helpers here are shared by the topics that write files.

use super::*;

mod auto_revert;
mod autosave;
mod boot;
mod events;
mod files;
mod git_gutter;
mod keys;
mod phases;
mod prompt;
mod readers;
mod remote;
mod repeat;

/// Push a file's mtime forward so a revert poll has something to notice.
/// Written rather than slept for: two `fs::write`s in the same millisecond
/// can share a stamp on a coarse filesystem, and a test that passes because
/// nothing happened is worse than no test.
fn touch_forward(path: &Path) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    let later = std::time::SystemTime::now() + Duration::from_secs(10);
    file.set_times(std::fs::FileTimes::new().set_modified(later))
        .unwrap();
}

/// A fixture directory nobody else is writing into.
///
/// The process id is the whole of it, and it is not paranoia: these tests
/// used to build `$TMPDIR/zemacs_revert_test/unsaved.txt` at a path fixed at
/// compile time, so a second `cargo test` running at the same time — two
/// agents, a watch loop, a CI shard — wrote the same files under the same
/// names while the first was asserting about them. The failures that
/// produced were spectacular and useless: a saved file reading
/// `"three three two"`, a backup numbered v8 where v20 was expected, an
/// atomic write that had "lost" its exec bit to somebody else's `0644`.
///
/// It looked exactly like a real bug in save, revert and backup, which is
/// the expensive part — two agents chased it today before it was pinned to
/// the path. A suite that goes red for reasons unrelated to your change
/// teaches you to stop reading red.
fn fixture(name: &str) -> String {
    format!("zemacs_{name}_test-{}", std::process::id())
}

fn scratch(name: &str, body: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(fixture("revert"));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    path
}
