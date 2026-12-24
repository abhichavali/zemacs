//! Before the loop: the hints SDL reads at `init`, starting in `$HOME` with
//! the login shell's `PATH`, where the config and the runtime live, the first
//! copy of `init.lisp`, and the dashboard's recent files and footer.

use super::*;

/// Hints that have to be set *before* `sdl3::init`, because SDL reads them
/// while it is registering the application with Cocoa.
///
/// The green button is the one that needs saying out loud: without
/// `FULLSCREEN_SPACES`, SDL marks its windows `FullScreenAuxiliary`, macOS
/// disables zoom, and the button sits there doing nothing. With it, green is
/// native fullscreen, which is what it means everywhere else on the system.
///
/// `MAC_BACKGROUND_APP=0` asks for a *regular* application — one with a dock
/// icon that can be activated. A process launched straight from a terminal can
/// otherwise end up as an accessory, and an accessory's windows do not take
/// keyboard focus properly, which is the same root cause as a new frame not
/// receiving typing.
pub(crate) fn mac_window_hints() {
    sdl3::hint::set("SDL_VIDEO_MAC_FULLSCREEN_SPACES", "1");
    // `SDL_MAC_BACKGROUND_APP`, not `SDL_HINT_MAC_BACKGROUND_APP`: the latter is
    // the *name of the C macro*, and SDL reads the string it expands to. Setting
    // the macro's name sets a hint nothing has ever asked for.
    sdl3::hint::set("SDL_MAC_BACKGROUND_APP", "0");
    // Ctrl-click is a right click on this platform, and taking it would make
    // the trackpad's own secondary click unreachable.
    sdl3::hint::set("SDL_MAC_CTRL_CLICK_EMULATE_RIGHT_CLICK", "1");
}

/// What `launchd` hands an application started from the Dock, the Finder or
/// Spotlight. Not a guess: it is the compiled-in default `_PATH_DEFPATH`, and
/// `launchctl getenv PATH` on a normal Mac prints nothing at all, which is how
/// you can tell nobody has overridden it.
const LAUNCHD_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// Take `$PATH` from a login shell when we plainly did not inherit one.
///
/// A GUI application on macOS does not get your shell environment. Started from
/// a terminal, zemacs inherits everything `~/.zshrc` set up; started from the
/// Dock it gets [`LAUNCHD_PATH`] and nothing else — so `claude`, `cargo`, `rg`
/// and anything else installed under `~/.local/bin` or Homebrew simply is not
/// there. The editor is then subtly and inexplicably less capable depending on
/// how it was launched, which is among the oldest complaints in Mac Emacs and is
/// what `exec-path-from-shell` exists to answer.
///
/// Done here, in the process environment, rather than in Lisp, because three
/// separate things have to agree about it and only this reaches all of them:
/// `executable-find` in `runtime/modes/ai.lisp` reads `$PATH` through ECL, the
/// `which` in `crates/term` reads it through Rust, and a shell or an agent on a
/// PTY inherits it from the process. One `set_var` before anything starts and
/// all three are right.
///
/// Only when the inherited `PATH` is exactly the launchd default. Overwriting a
/// `PATH` we really did inherit would throw away whatever the surrounding
/// terminal had added to it — a `direnv` shim, a virtualenv, a toolchain a
/// project put there on purpose — and those are deliberate in a way a login
/// shell's profile cannot know about.
///
/// Silent on every failure: a login shell that errors, hangs up or prints
/// nothing usable leaves the launchd `PATH` in place, which is exactly where we
/// already were. ponytail: no timeout on the subprocess, so a profile that
/// blocks forever hangs startup. `$SHELL -l -c` is what every editor on this
/// platform already does and a wedged profile hangs those too; the upgrade is a
/// thread and a channel, on the day someone's `.zprofile` actually does it.
/// Start in `$HOME` rather than wherever the launcher happened to leave us.
///
/// `inherit_login_path`'s sibling, and the same bug from the other end: an
/// application bundle opened from the Dock or from Finder inherits `/` as its
/// working directory, so `SPC f f` opened on the root of the disk and a
/// terminal session started there. Nobody keeps their code in `/`.
///
/// Only from `/`, for the reason the `PATH` fix is conditional: a `zemacs`
/// typed at a shell is *in* a directory on purpose, and moving out of it would
/// be worse than the bug. `/` is the one cwd nothing chooses.
pub(crate) fn start_in_home() {
    if std::env::current_dir().is_ok_and(|d| d != Path::new("/")) {
        return;
    }
    if let Some(home) = std::env::var_os("HOME") {
        let _ = std::env::set_current_dir(home);
    }
}

pub(crate) fn inherit_login_path() {
    if std::env::var("PATH").unwrap_or_default() != LAUNCHD_PATH {
        return;
    }
    let Some(shell) = std::env::var_os("SHELL") else {
        return;
    };
    // `-l` so the profile that sets the interesting parts of `PATH` is read at
    // all. `printf` and not `echo` because a `PATH` is not a line of text and
    // some shells' `echo` will happily mangle a backslash in one.
    let Ok(out) = std::process::Command::new(shell)
        .args(["-l", "-c", "printf %s \"$PATH\""])
        .output()
    else {
        return;
    };
    let Ok(out) = String::from_utf8(out.stdout) else {
        return;
    };
    if let Some(path) = usable_path(&out) {
        std::env::set_var("PATH", path);
    }
}

/// The `PATH` in a login shell's output, or `None` if it does not look like
/// one.
///
/// A profile that prints a banner, warns about a missing tool or asks a question
/// is the normal reason this is not a path, and the answer is to keep the one we
/// have. Deliberately not "take the last line": a `PATH` that arrived with
/// somebody's fortune cookie glued to the front of it is not a `PATH` to trust
/// the rest of.
pub(crate) fn usable_path(out: &str) -> Option<&str> {
    let path = out.trim();
    (path.contains('/') && !path.contains('\n')).then_some(path)
}

/// Everything zemacs keeps for you: the config, and the state it writes beside
/// it. `~/.zemacs.d`, the way Emacs spells `~/.emacs.d`, rather than under
/// `~/.config` — a Lisp machine's directory is a place you *live in* and open
/// files from, not a settings folder you visit twice a year, and Lisp on this
/// side of the boundary reaches it as `(zemacs-file "repl.lisp")`.
///
/// `None` only with no `$HOME`, which in practice means a build sandbox. Every
/// caller degrades to doing nothing rather than to writing somewhere else.
///
/// ponytail: no XDG fallback and no migration from the old `~/.config/zemacs`.
/// Moving the directory is a `mv`, saying so once beats a lookup order nobody
/// can predict, and a fallback that silently kept finding the old path would
/// make this change invisible — which is the one outcome it must not have.
pub fn config_dir() -> Option<PathBuf> {
    Some(state_home()?.join(".zemacs.d"))
}

/// The home directory that what zemacs writes for itself is under. A unit test has
/// one of its own: tests open and save files, and with the real one `cargo test`
/// left their backups in the developer's `~/.zemacs.d` and their names on the
/// dashboard as recent files.
pub(crate) fn state_home() -> Option<PathBuf> {
    match cfg!(test) {
        true => Some(std::env::temp_dir().join(format!("zemacs_home_test-{}", std::process::id()))),
        false => std::env::var_os("HOME").map(PathBuf::from),
    }
}

/// Put `root` at the top of the recent projects. Not in a unit test, for the reason
/// at [`state_home`]: that list is another crate's file, under the real home.
pub(crate) fn remember_project(root: &Path) {
    if !cfg!(test) {
        zemacs_project::remember(root);
    }
}

/// Where the *shipped* Lisp lives — `library.lisp`, `themes/`, `modes/`, the LSP
/// client. Distinct from [`config_dir`], and the distinction is the whole point:
/// your `init.lisp` lives in `~/.zemacs.d` and has none of that beside it, so
/// the image cannot find the runtime by looking next to the config it just read.
///
/// `$ZEMACS_RUNTIME` first, so one binary can be pointed at a checkout, an
/// install prefix or a bundle; the compiled-in path otherwise, so `cargo run`
/// works out of the box. Handed to the image through the environment — see
/// `PATHS_FORM` in `crates/lisp/src/shim.c`, which is the other half of this.
pub(crate) fn runtime_dir() -> PathBuf {
    if let Some(explicit) = std::env::var_os("ZEMACS_RUNTIME") {
        return PathBuf::from(explicit);
    }
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../runtime"))
}

/// Put your config where you can edit it, once, the first time zemacs runs.
///
/// The shipped `runtime/init.lisp` is a *default*, not the config: copying it to
/// `~/.zemacs.d/init.lisp` is what makes "edit your configuration" mean editing
/// a file that belongs to you rather than one inside a checkout that `git pull`
/// will overwrite. Only the config moves — the library, the themes and the modes
/// it calls stay in the runtime and are upgraded with the editor, which is why
/// this copy is a one-line file to keep rather than a fork of the whole runtime.
///
/// Never overwrites: an existing file is the answer, whatever is in it. Every
/// failure is silent and leaves the shipped copy in play — a read-only `$HOME`
/// is a reason to run with the defaults, not a reason not to start.
///
/// Deliberately *not* called from [`resolve_init_path`], which the test module
/// calls a dozen times: seeding there would have `cargo test` writing into the
/// developer's own home directory.
pub(crate) fn seed_user_init() {
    let Some(dir) = config_dir() else { return };
    let user = dir.join("init.lisp");
    if user.exists() {
        return;
    }
    let shipped = runtime_dir().join("init.lisp");
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::copy(&shipped, &user);
    }
}

/// `$ZEMACS_INIT`, else `~/.zemacs.d/init.lisp` if it exists, else the copy
/// shipped in the repo — so a build sandbox with no `$HOME` still starts.
pub(crate) fn resolve_init_path() -> PathBuf {
    if let Some(explicit) = std::env::var_os("ZEMACS_INIT") {
        return PathBuf::from(explicit);
    }
    if let Some(user) = config_dir().map(|d| d.join("init.lisp")) {
        if user.exists() {
            return user;
        }
    }
    runtime_dir().join("init.lisp")
}

// --- dashboard -----------------------------------------------------------

/// Put recently-opened files on the dashboard, then a footer. Runs before
/// `init.lisp` loads; recents live in their own list, so a config that calls
/// `clear-dashboard-items` still keeps them.
pub(crate) fn seed_dashboard(editor: &mut Editor, init_path: &Path, backend: &str) {
    editor.dashboard.recents = read_recent()
        .into_iter()
        .take(RECENT_ON_DASHBOARD)
        .enumerate()
        .map(|(i, p)| zemacs_core::dashboard::Item {
            key: char::from_digit(i as u32 + 1, 10).unwrap_or('?'),
            // The name is the label and the directory is the hint, which is the
            // split the eye actually wants: you recognise a file by its name,
            // and you only need the path to tell two `mod.rs` apart. Whole path
            // in the label made every row a different length and buried the one
            // distinguishing word at the far end of it.
            label: p
                .file_name()
                .map_or_else(|| display_path(&p), |n| n.to_string_lossy().into_owned()),
            action: format!("open:{}", p.display()),
            hint: p.parent().map(display_path).map_or_else(String::new, elide),
        })
        .collect();
    editor.dashboard.footer = format!(
        "{} · {backend} · j/k to move, RET to open",
        display_path(init_path)
    );
}

/// Longest directory the dashboard will set in its hint column, in characters.
/// The block is as wide as its widest row, so one deeply-nested recent file
/// would otherwise stretch the whole menu across the window.
const HINT_MAX: usize = 44;

/// `…` and the tail, when a path is too long. The tail rather than the head:
/// what distinguishes two paths is nearly always the end of them, and `/Users/
/// you/Code/some-org/…` names no directory at all.
fn elide(s: String) -> String {
    if s.chars().count() <= HINT_MAX {
        return s;
    }
    let tail: String = s
        .chars()
        .skip(s.chars().count() - (HINT_MAX - 1))
        .collect();
    format!("…{tail}")
}
