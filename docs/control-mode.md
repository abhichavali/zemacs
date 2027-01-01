# Control mode

`zemacs --control` runs the editor headless (`SDL_VIDEODRIVER=dummy`, no
window on your screen) and speaks newline-delimited JSON on stdin/stdout:
requests in, responses and events out. Warnings and panics go to stderr,
never stdout — stdout is the wire format. This is how an AI agent (or a
script) drives and debugs the editor without a human at the keyboard.

`zemacs --control --show` runs the same protocol but also opens a real
window, for when you want to watch it work.

`(server-start)` in your init file serves the same protocol on a Unix socket,
so a program can attach to the editor you are actually sitting in — see
[Attaching to a running editor](#attaching-to-a-running-editor).

## Protocol

```
Request:  {"id": <int>, "op": "<name>", ...args}
Response: {"id": <int>, "ok": true, "result": <json>}
          {"id": <int>, "ok": false, "error": "<string>"}
Event:    {"event": "<name>", ...}          # never carries an id
```

Every request gets exactly one response, matched by `id`. Events arrive
independently and interleaved with responses — a slow `eval` doesn't block a
`message` event from something else.

### Ops

| op | args | result | notes |
|---|---|---|---|
| `keys` | `{"keys": "SPC p m"}` | `{"fed": <int>}` | key sequence in the editor's token vocabulary: `SPC`, `<ret>`, `<tab>`, `<esc>`, `C-c`, `M-x`, `C-M-p`, bare chars |
| `action` | `{"name": "project-make"}` | `{"ok": true}` | run a named command, same door a keybinding or M-x uses |
| `eval` | `{"form": "(+ 1 2)"}` | `{"queued": true}` | **asynchronous** — the value or error arrives later as a `message` event, never in this response |
| `eval_value` | `{"form": "(+ 1 2)", "timeout": 10}` (`timeout` optional, seconds, default 10) | `{"value": "3"}` | **synchronous**: the forms run in package `ZEMACS`; `value` is what they printed followed by the last value printed with `~s` (`(princ "hi") :done` answers `"hi:DONE"`). A Lisp error is an error response whose `error` is the condition's text. Past `timeout` the answer is an error saying the form is still running — it cannot be stopped, and everything queued behind it in the image waits too |
| `state` | — | `{"mode","buffer","path","major_mode","line","col","lines","modified","status","frames","windows","panes","tabs","top","slide"}` | `mode` is upper-case (`"NORMAL"`, `"DASHBOARD"`); `status` is the status line, which is where a `message` lands; `top` is where the view starts, as `[line, row of it, pixel of that]` from 0; `slide` is how many pixels short of there the last frame was drawn (0 at rest, see `set-scroll-animation`); `panes` is every window on screen in the focused frame, lowest first, as `{"window","buffer","floating","x","y","w","h"}` in the pixels `mouse` and `drag` take. That is the window's text and modeline: a floating one's title bar is just above `y`. `tabs` is the strip along the top, left to right, as `{"label","detail","current","unsaved","at","close"}`: `detail` is the directory that tells two files of a name apart, `at` and `close` are `[x, y, w, h]` of the tab and of its cross |
| `text` | `{"buffer": "<name>"}` optional | `{"text": "..."}` | defaults to current buffer |
| `messages` | `{"since": <int>}` optional, default 0 | `{"messages": [...], "total": <int>}` | the *Messages* log; Lisp errors and init.lisp load failures show up here as `"lisp error: ..."` / `"init.lisp error: ..."` |
| `mouse` | `{"x": <px>, "y": <px>}` | `{"x","y","line","tooltip","over","hand"}` | move the pointer, in **pixels of the focused frame**. `line` is the 1-based buffer line under it (`null` outside a pane), `tooltip` is what hovering there put on screen (`null` for nothing). `over` is what of a floating surface is there, and `null` over the page, except that a row of the dashboard is `{"dashboard": 3}`, counted from 0: `{"candidate": 3}` for a row of the palette counted from 0, `{"completion": 3}` for one of the completion at the cursor, `{"keys": "f"}` for the next key as which-key or a transient has it, `{"menu": "Split Right"}`, `{"notice": "close"}`, and `{"panel": "palette"}` where there is nothing to press. A `drag` of one point there presses it. `hand` is whether the pointer is over something of the page itself to press: a button on one of magit's rows, or on a scene |
| `drag` | `{"points": [[<px>, <px>], …], "hold": <bool>, "meta": <bool>, "alt": <bool>, "clicks": <int>, "button": "middle"}` | `{"ok": true}` | press the left button, or the `button` named (`"middle"`, or `"right"`, which opens the menu), at the first point, move through the rest and let go at the last, through the same handlers as a real mouse, in pixels of the focused frame. One point is a click. `hold` leaves the button down, to look at a drag in progress, and the next `drag` goes on with it; `meta` holds ⌘ and `alt` ⌥; `clicks` is 2 for the second click of a double one. From a file's row in dired it lifts the file, and letting go on a directory or another window does what it would by hand; macOS is not asked to carry anything out of the window |
| `drop` | `{"x": <px>, "y": <px>, "paths": [<path>, …]}` | `{"ok": true}` | let go of files dragged from another application at a point of the focused frame: moved into the directory there on a dired listing, typed into a terminal, opened anywhere else |
| `wheel` | `{"y": <notches>, "at": [<px>, <px>]}` | `{"ok": true}` | turn the mouse wheel over the focused frame, at the pixel `at` or in its middle, through the same handler as a real one; positive scrolls toward the end of the buffer. A document then glides there over the next frames (`App::glide`), so wait a few hundred ms before reading the result. A fraction (`0.3`) is a trackpad's and lands within a few frames |
| `screen` | — | `{"screen": "<text rendering of the visible panes>"}` | cheap inspection path; works even when screenshots don't. A panel (`P` in magit) is listed at its foot, `transient: GROUP` and then `transient:  * KEY LABEL ARG`, with the `*` on what is on |
| `screenshot` | `{"path": "/tmp/shot.png", "settle": true}` (`settle` optional) | `{"path","w","h"}` | works headless on macOS with the dummy driver; an error response on a backend that can't read pixels back is expected, not a crash. A view sliding to where a key moved it is finished first; `"settle": false` takes the frame as it is |
| `quit` | — | — | editor exits |

### Events

| event | fields | notes |
|---|---|---|
| `ready` | `pid`, `init` (path to init.lisp) | emitted once per client, after init.lisp has loaded (at once to a client that attaches later). A client MUST wait for this before sending anything |
| `message` | `text` | every editor/Lisp message, as it happens — this is where `eval` results land |
| `exit` | `code` | editor process is going down |

## Python quickstart

`scripts/zemacs_ctl.py` is a stdlib-only client. `scripts/zemacs-ctl` is the
same thing as a CLI.

```python
from zemacs_ctl import Zemacs

with Zemacs() as z:              # spawns ./target/release/zemacs (or debug/), waits for `ready`
    z.keys("SPC p m")
    z.eval('(message "hi")')
    print(z.state())
    print(z.messages(since=0))
    print(z.mouse(4, 36))            # hover the gutter: {"line": 2, "tooltip": "error: ..."}
    z.screenshot("/tmp/shot.png")
```

- The binary is `./target/release/zemacs`, falling back to
  `./target/debug/zemacs`, overridable via `Zemacs(binary=...)` or the
  `ZEMACS_BIN` env var.
- A background thread continuously drains stdout so events are never lost
  while a request is in flight; responses are matched to pending requests by
  `id`, events go to a queue you read with `drain_events()` or
  `wait_for_message()`.
- A second thread mirrors the child's stderr to your stderr, so a Rust panic
  is visible instead of swallowed.
- `wait_for_message(predicate, timeout=10)` checks the backlog (messages that
  already arrived) before blocking on new ones — safe to call after the fact
  without racing the event.
- Requests time out after 10s by default and raise `ZemacsError` rather than
  hanging.
- `with` block: `__exit__` sends `quit`, waits briefly, then `terminate()`.
- `Zemacs.attach(path=None)` connects to a running editor's socket instead
  (below), with the same methods; leaving its `with` block hangs up and never
  quits. `eval_value(form, timeout=None)` returns the value string and raises
  `ZemacsError` with the Lisp error.

Shell one-liners — each spawns, waits for `ready`, runs one op, prints the
JSON result, quits:

```
scripts/zemacs-ctl keys "SPC p m"
scripts/zemacs-ctl eval '(+ 1 2)'
scripts/zemacs-ctl eval-value '(buffer-name)'
scripts/zemacs-ctl --attach state   # the running editor's, instead of a new one
scripts/zemacs-ctl state
scripts/zemacs-ctl messages 0
scripts/zemacs-ctl screen
scripts/zemacs-ctl repl          # interactive: type {"op": ...} lines, watch events stream
```

## Attaching to a running editor

```lisp
(server-start)          ; in ~/.zemacs.d/init.lisp, e.g. at the end
```

The editor then listens on `~/.zemacs.d/server/server.sock`, and every
connection speaks exactly the protocol above: it gets `ready`, sends requests,
and receives every event (`message`, `exit`) the editor emits. Several clients
may be attached at once. `(server-start "work")` listens on `work.sock`
instead — a second editor needs its own name, because `server-start` refuses a
socket another editor is still answering on, and replaces one left behind by an
editor that crashed. `(server-stop)` closes the socket and hangs up every
client; quitting the editor removes it too. `(server-socket)` names the path
while it is listening and `(server-running-p)` says whether it is (both a frame
after `server-start`, like any app-bound command).

**Anything that can connect can evaluate any Lisp as you** — read and write
your files, run programs, see what you are editing. The socket is created mode
0600 in a directory (`~/.zemacs.d/server`) made 0700, and `server-start`
refuses a directory that is a symlink or not yours; no other check is made.
Do not loosen those permissions, and do not run `server-start` on a machine
whose other users you would not hand a shell to.

Clients find the socket at `$ZEMACS_SERVER` if set, else the default path:

```python
from zemacs_ctl import Zemacs
with Zemacs.attach() as z:                 # or Zemacs.attach("/path/to/work.sock")
    print(z.eval_value("(buffer-name)"))   # '"init.lisp"'
    print(z.state()["mode"])
```

- An attached client is driving *your* editor: `keys` types into it, and
  `quit` quits it.
- Socket paths are capped at about 104 bytes, so a very long `$HOME` makes
  `server-start` fail with a message saying so.

### MCP: letting a coding agent drive it

`scripts/zemacs_mcp.py` is a stdio [MCP](https://modelcontextprotocol.io)
server (standard library only) that attaches per tool call and exposes
`eval_lisp` (`eval_value`), `editor_state` (`state`), `messages` (the last
`last` log entries, default 50) and `screenshot` (writes a PNG to `path` or a
temp file, returns the path). With no editor listening, each tool answers an
error saying to put `(server-start)` in init.lisp. It implements MCP revision
2025-11-25 with the `initialize` handshake, and answers clients asking for
2025-06-18, 2025-03-26 or 2024-11-05 in their own version. Register it with
Claude Code:

```
claude mcp add zemacs -- python3 /path/to/zemacs/scripts/zemacs_mcp.py
```

(`-e ZEMACS_SERVER=/path/to/work.sock` before the `--` to aim it at a named
server.)

## Worked example: reproducing a bug

Say a bug report claims editing `foo.lisp` and pressing `M-x project-make`
throws a Lisp error. Reproduce it headless:

```python
from zemacs_ctl import Zemacs

with Zemacs() as z:
    z.keys("SPC f f")                       # find-file
    z.eval('(insert "foo.lisp")')
    z.keys("<ret>")

    before = z.messages(since=0)["total"]
    z.action("project-make")

    # eval/action side effects land as `message` events; poll for them
    evt = z.wait_for_message(lambda t: "error" in t.lower(), timeout=5)
    print("caught:", evt["text"])

    print(z.screen()["screen"])             # see the state that produced it
    try:
        z.screenshot("/tmp/bug.png")
    except Exception as e:
        print("screenshot unavailable headless:", e)

    print(z.state())
    z.quit()
```

This gets you the exact error text, a text snapshot of what the editor
looked like when it happened, and optionally a pixel screenshot — all
without a window ever appearing, and all scriptable from an agent loop.

## Gotchas

- **stdout is the protocol** (under `--control`; a socket client has its own
  stream). Never `print()` into it from Lisp or anywhere
  else in this pipeline — it corrupts the stream. Debug output belongs on
  stderr.
- **`eval` is asynchronous.** Its response is just `{"queued": true}`; the
  actual value or error shows up later as a `message` event. Poll `messages`
  or use `wait_for_message`, don't expect it in the `eval` response — or use
  `eval_value`, which answers with the value.
- **`(load-new-build)` under `--control` `exec`s in place**: the same PID, the
  same pipes, and a second `ready` once the new binary has loaded its init and
  restored the session. There is no `exit` event, because nothing exited. A
  client that sent it waits for that `ready` again before anything else.
- **Always wait for `ready`** before sending anything — `Zemacs.start()` /
  the `with` block does this for you; don't skip it if you're talking to the
  process directly.
- **Videos are muted** under plain `--control`, whatever the config says, since
  nobody is there to hear them. With `--show` they sound.
- **`screenshot` works headless** on macOS (checked Sept 2026), but a backend
  that can't read pixels back from the dummy video driver answers with an error.
  Treat that as expected, not a crash — fall back to `screen`, which always
  works.
- **How `keys` splits a string** (`normalize_keys` in `crates/core/src/keys.rs`):
  with spaces, every word must be exactly one token — `"i h i <esc>"` works,
  while `"i hi <esc>"` is refused as an unknown token and nothing is fed. With
  no spaces, the string is split into single characters unless it is bracketed,
  a chord containing `-`, or `SPC` — so `"gg"` is `g g`, and a bare `"ESC"` is
  the three letters `E`, `S`, `C`. Write named keys as `<esc>`, `<ret>`,
  `<tab>`. To type a word, `eval` an `(insert "...")` instead.
- **A key fed with `keys` is pressed and never held.** Only a game in a theme's
  picture can tell (`i` on the `arcade` dashboard): `l` there is one step, and a
  block lasts one frame.
- **The editor starts on the dashboard**, where single letters run dashboard
  items (`q` is Quit). Give it a buffer first — `z.eval('(create-buffer
  "*probe*")')` or `z.eval('(find-file "/path")')` — before typing text.
- **It loads your real config**, `~/.zemacs.d/init.lisp`, and records recent
  files as usual. To test against the shipped defaults instead, set
  `ZEMACS_INIT=/path/to/checkout/runtime/init.lisp` in the environment before
  starting it (the `ready` event's `init` field says which file loaded).
- **Bare `--control` is for behaviour, not timing.** It runs SDL's dummy video
  driver, whose idle loop does not behave like a real window's. Measure
  performance with `--control --show` (or the real app) with the window
  frontmost, and `ZEMACS_PERF=1` for frame timings on stderr.
- Headless, the display has a pixel to a point. `ZEMACS_DENSITY=2` in the environment
  pretends it is a Retina one: the window is twice as many pixels across and
  everything in it twice as big, which is what a screenshot should be judged at.
- **`mouse` takes pixels, not a line and column**, and that is the point of it:
  everything interesting about a pointer is the arithmetic between a pixel and a
  character (a gutter's width comes from the font, a wrapped line spends several
  rows, a folded one spends none). Don't hard-code a pixel for a row — the font
  differs per box. Sweep `y` and read the `line` back, or move to a `y` you got
  from an earlier reply. There is no `xrel`/`yrel` and no click op yet: this is
  the *motion* handler, so it drives hover and nothing else.
