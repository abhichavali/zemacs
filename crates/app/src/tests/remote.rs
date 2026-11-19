//! Remote files: the routing between the local path and the ssh worker,
//! remote saves, frame titles over ssh, and auto-save of a remote buffer.

use super::*;

// --- remote files ----------------------------------------------------
//
// The syntax itself, and every way of writing a local name that merely
// looks remote, is pinned in `crates/tramp`'s `path` module — see
// `a_local_path_is_recognised_as_local` there, which covers `/ssh:`, a
// Windows drive letter, and a relative name full of colons. What is tested
// here is the *routing*: which branch this layer takes, and what it costs
// the local path to have the other one exist.
//
// `0.0.0.0#1` is the host wherever one is needed. It is not a name that has
// to resolve and not a port anything listens on, so `connect(2)` refuses at
// once — the same trick `crates/tramp`'s own always-runs test uses to get a
// real failure without a real server.

/// The one that would be a bug in every session: a local file must not pay
/// for remote files existing. No ssh thread, no queued job, no round trip.
#[test]
fn a_local_file_never_reaches_the_ssh_worker() {
    let path = scratch("purely_local.txt", "one\n");
    let mut remote = Remote::default();
    let mut ed = Editor::new();

    open_file(&mut ed, &path, &resolve_init_path(), &mut remote);
    assert_eq!(ed.buffer.text.to_string(), "one\n", "{}", ed.status);
    ed.apply(EditorCommand::InsertText("two ".into()));
    save_file(&mut ed, None, Save::Guarded, &mut remote);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "two one\n");

    assert!(remote.worker.is_none(), "a thread was spawned for a local file");
    assert!(remote.jobs.is_empty(), "a job was queued for a local file");

    // ...and so does every near miss. Each of these is a file on *this*
    // machine that happens to be spelled like a host, so each must take the
    // local branch and report the local failure — a missing file — rather
    // than trying to reach somebody. The syntax itself is `tramp`'s to
    // decide; what is asserted here is that this layer believes it.
    for near in [
        "/ssh",
        "/ssh:",             // no host and no second colon
        "/ssh:host",         // never closed
        "/ssh:/etc/passwd",  // empty host
        "/SSH:host:/x",      // the method is spelled in lower case
        "/sudo:root@host:/x",
    ] {
        open_file(&mut ed, Path::new(near), &resolve_init_path(), &mut remote);
        assert!(remote.worker.is_none(), "{near} was taken for a remote name");
        assert!(remote.jobs.is_empty(), "{near} queued a job");
    }
    let _ = std::fs::remove_file(&path);
}

/// `find-file /ssh:…` must not read anything on this machine and must not
/// block: it queues one `stat` and returns, and the buffer is whatever it
/// was until an answer arrives frames later.
#[test]
fn a_remote_name_is_queued_rather_than_opened() {
    let mut remote = Remote::default();
    let mut ed = Editor::new();
    let before = ed.buffer.text.to_string();

    open_file(
        &mut ed,
        Path::new("/ssh:0.0.0.0#1:/etc/hosts"),
        &resolve_init_path(),
        &mut remote,
    );

    assert_eq!(ed.buffer.text.to_string(), before, "the buffer was replaced");
    assert_eq!(remote.jobs.len(), 1, "nothing was queued");
    assert!(matches!(
        remote.jobs.values().next(),
        Some(Job::Probe(p, _)) if p.host == "0.0.0.0" && p.path == "/etc/hosts"
    ));
    assert!(ed.status.contains("opening"), "{}", ed.status);
}

/// A frame is called after its project, or its file outside one. Over ssh
/// the project is whatever the climb sent off at open said, and until it
/// answers the file's name stands in and is not kept.
#[test]
fn a_frame_is_named_for_its_project_else_its_file() {
    let base = std::env::temp_dir().join(format!("zemacs_title-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("app/.git")).unwrap();
    std::fs::create_dir_all(base.join("app/src")).unwrap();
    let mut roots = std::collections::HashMap::new();

    assert_eq!(frame_title(&base.join("app/src/main.rs"), &roots), ("app".into(), true));
    assert_eq!(frame_title(&base.join("loose.txt"), &roots), ("loose.txt".into(), true));

    let far = Path::new("/ssh:box:/srv/app/src/main.rs");
    assert_eq!(frame_title(far, &roots), ("main.rs".into(), false));
    roots.insert("/ssh:box:/srv/app/src".to_string(), Some("app".to_string()));
    assert_eq!(frame_title(far, &roots), ("app".into(), true));
    // A listing asks from itself, and no project is an answer too.
    roots.insert("/ssh:box:/tmp".to_string(), None);
    assert_eq!(frame_title(Path::new("/ssh:box:/tmp"), &roots), ("tmp".into(), true));

    let _ = std::fs::remove_dir_all(&base);
}

/// `SPC p o` on another machine: while the host is being typed the prompt
/// offers hosts and never this machine's `/`; once there is one, the
/// directory is asked of it off the frame, and the answer is poured in
/// only while the prompt is still typing into that directory.
#[test]
fn the_file_prompt_browses_a_host_without_blocking() {
    let entry = |name: &str, is_dir| tramp::RemoteEntry {
        name: name.into(),
        is_dir,
        is_symlink: false,
        len: 0,
        mode: 0o644,
        modified: None,
    };
    let listing = || vec![entry("app", true), entry("notes.org", false), entry(".git", true)];
    let mut remote = Remote::default();
    let mut ed = Editor::new();
    let mut last = None;
    ed.open_prompt(PromptKind::File);

    ed.prompt.as_mut().unwrap().text = "/ssh:me@bo".into();
    refresh_file_completions(&mut ed, &mut last, &mut remote);
    let items = &ed.prompt.as_ref().unwrap().items;
    assert!(items.iter().all(|i| i.starts_with("/ssh:me@")), "{items:?}");
    assert!(remote.jobs.is_empty(), "no host yet, and a round trip went out");

    ed.prompt.as_mut().unwrap().text = "/ssh:me@0.0.0.0#1:/srv/ap".into();
    refresh_file_completions(&mut ed, &mut last, &mut remote);
    assert!(ed.prompt.as_ref().unwrap().items.is_empty());
    let (&id, _) = remote.jobs.iter().next().expect("the directory was not asked for");
    let Some(Job::Complete(dir, key)) = remote.jobs.remove(&id) else {
        panic!("queued something other than a listing");
    };
    assert_eq!(dir.path, "/srv/");
    // The same directory again is the same question: nothing more goes out.
    ed.prompt.as_mut().unwrap().text = "/ssh:me@0.0.0.0#1:/srv/app".into();
    refresh_file_completions(&mut ed, &mut last, &mut remote);
    assert!(remote.jobs.is_empty());

    let (mut dired, mut project) = (Dired::default(), Project::default());
    let job = Job::Complete(dir.clone(), key.clone());
    remote.finish(&mut ed, &mut dired, &mut project, job, tramp::Reply::List(listing()));
    assert_eq!(
        ed.prompt.as_ref().unwrap().items,
        ["/ssh:me@0.0.0.0#1:/srv/app/", "/ssh:me@0.0.0.0#1:/srv/notes.org"]
    );

    // Typed on into `app/` before the answer came: it is not this prompt's.
    ed.prompt.as_mut().unwrap().text = "/ssh:me@0.0.0.0#1:/srv/app/".into();
    refresh_file_completions(&mut ed, &mut last, &mut remote);
    let job = Job::Complete(dir, key);
    remote.finish(&mut ed, &mut dired, &mut project, job, tramp::Reply::List(listing()));
    assert!(ed.prompt.as_ref().unwrap().items.is_empty());
}

/// The promise a remote save is entirely about: **sent is not written**.
/// The connection is refused, so this needs no server — only a socket that
/// says no — and the buffer has to come out of it still dirty.
#[test]
fn a_remote_save_that_fails_leaves_the_buffer_modified() {
    let mut remote = Remote::default();
    let mut ed = Editor::new();
    ed.load("secrets\n", Some(PathBuf::from("/ssh:0.0.0.0#1:/tmp/zemacs")), None);
    ed.apply(EditorCommand::InsertText("more ".into()));
    assert!(ed.buffer.modified);

    save_file(&mut ed, None, Save::Guarded, &mut remote);
    assert!(ed.buffer.modified, "cleared before the host had answered");
    assert_eq!(remote.jobs.len(), 1);

    // Wait for the refusal. Generous, because it is a wall clock on
    // somebody else's CI; the point is that it is well inside
    // `tramp::TIMEOUT` and that the answer is a message rather than a
    // panic.
    let mut dired = Dired::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !remote.jobs.is_empty() && Instant::now() < deadline {
        remote.poll(&mut ed, &mut dired, &mut Project::default());
        std::thread::yield_now();
    }

    assert!(remote.jobs.is_empty(), "no reply inside 30s");
    assert!(ed.buffer.modified, "a buffer that was never written looks saved");
    assert!(
        ed.status.contains("0.0.0.0"),
        "the failure did not name the host: {}",
        ed.status
    );
    // And nothing was written to a *local* file of that name, which is what
    // a missing `parse` would have done.
    assert!(!Path::new("/ssh:0.0.0.0#1:/tmp/zemacs").exists());
}

/// The sweep is four `stat`s a second per open file. Over ssh that is a
/// network round trip on a timer, so a remote buffer is not in it at all.
#[test]
fn auto_revert_does_not_sweep_a_remote_buffer() {
    let local = scratch("swept.txt", "x\n");
    let mut ed = Editor::new();
    ed.load("x\n", Some(local.clone()), None);
    ed.load("remote\n", Some(PathBuf::from("/ssh:host:/etc/nginx.conf")), None);

    let mut watch = Revert::default();
    watch.poll(&mut ed);

    assert!(watch.seen.contains_key(&local), "the local buffer is still swept");
    assert_eq!(watch.seen.len(), 1, "a remote path was stat'd: {:?}", watch.seen);
    let _ = std::fs::remove_file(&local);
}

/// A remote file's crash copy is a *local* file, which is the whole point —
/// it is on the machine that crashed. The path mangler needs no help, and
/// the copy is offered back against the mtime the host sent.
#[test]
fn a_remote_buffer_auto_saves_locally_and_is_offered_back() {
    let name = PathBuf::from("/ssh:host:/etc/nginx.conf");
    let copy = autosave_file(&name).expect("a home directory");
    let _ = std::fs::remove_file(&copy);

    let mut ed = Editor::new();
    ed.load("listen 80;\n", Some(name.clone()), None);
    ed.apply(EditorCommand::InsertText("# ".into()));
    autosave_all(&ed);
    // The sweep queues; the thread writes. Same wait `main` does on its way
    // out, and the only thing between "auto-save ran" and "auto-save is on
    // disk" now.
    autosave_flush();

    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "# listen 80;\n");
    // Older on the host than the copy: recoverable. Newer: superseded.
    assert_eq!(
        recovery_against(&name, std::time::UNIX_EPOCH),
        Some(copy.clone())
    );
    assert_eq!(recovery_against(&name, std::time::SystemTime::now()), None);
    let _ = std::fs::remove_file(&copy);
}
