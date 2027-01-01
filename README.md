<div align="center">

<img src="assets/zemacs.png" width="128" alt="The zemacs logo: a white Z on a purple disc">

# zemacs

**A Common Lisp machine that edits text.**

A fast modal editor in Rust, with a live Lisp image inside that you can reprogram while you type.

[![macOS build](https://img.shields.io/github/actions/workflow/status/abhichavali/zemacs/macos.yml?branch=main&style=flat-square&label=build)](https://github.com/abhichavali/zemacs/actions/workflows/macos.yml)
![Platform: macOS](https://img.shields.io/badge/platform-macOS-1a1b26?style=flat-square&logo=apple&logoColor=white)
![Rust 1.89+](https://img.shields.io/badge/rust-1.89%2B-f7768e?style=flat-square&logo=rust&logoColor=white)
![Common Lisp: ECL](https://img.shields.io/badge/common%20lisp-ECL-bb9af7?style=flat-square)
![Rendering: SDL3](https://img.shields.io/badge/rendering-SDL3-7aa2f7?style=flat-square)

[Install](#install) · [First five minutes](#first-five-minutes) · [Configure](#make-it-yours) · [Agents](#coding-agents) · [How it works](#how-it-works) · [Docs](#documentation)

<img src="assets/readme/dashboards.gif" width="900" alt="The zemacs dashboard in five themes, each with its own animation: a train in the rain, a synthwave sunset, the deep sea, a Mars rover and two arcade fighters">

<sub>The dashboard. Each of the 75 themes comes with its own animation, and its own way of drawing the editor.</sub>

</div>

## What it is

zemacs has vim's keys and Emacs's idea of what an editor is. Rust does the work that has to be fast: the text, the
window, parsing, processes. Nearly everything you would want to change is Common Lisp: key bindings, modes, themes, the
git interface, the debugger's panels. That Lisp runs in an image that stays up as long as the editor does, so you
change the editor from inside it, without restarting.

<table>
<tr>
<td width="50%" valign="top">
<img src="assets/readme/live-lisp.gif" alt="Evaluating Lisp forms in a buffer: the theme changes at once, then a new command is defined, bound to a key and used">
<h3>Live Common Lisp</h3>
Press <code>C-c C-c</code> on a form and the running editor changes. Here a command is written, bound to <code>SPC x</code> and used, all in one session.
</td>
<td width="50%" valign="top">
<img src="assets/readme/picker.png" alt="The file picker: a fuzzy search for 'evil' on the left, a coloured preview of the highlighted file on the right">
<h3>Find anything</h3>
One fuzzy prompt for files, buffers, commands, lines and project-wide search, with a preview beside the list.
</td>
</tr>
<tr>
<td valign="top">
<img src="assets/readme/debugger.png" alt="A Python program stopped at a breakpoint, with the call stack, the variables and a console beside the code">
<h3>A real debugger</h3>
Breakpoints, stepping, variables and a console for Python, C and C++, through <code>debugpy</code> and <code>lldb-dap</code>. Start with <code>SPC d d</code>.
</td>
<td valign="top">
<img src="assets/readme/git.png" alt="A magit status page: the branch, a row of keys, the untracked files, and a diff with the words that changed marked">
<h3>Git, the magit way</h3>
Magit's keys, panels and pages from <code>SPC g g</code>: stage a line, fix up an older commit, rebase, bisect, blame. Changed lines are marked in the file as you type.
</td>
</tr>
<tr>
<td valign="top">
<img src="assets/readme/org.png" alt="An org file being edited, drawn as a paper: a centred title, an abstract in a box, a numbered equation, a comment, a theorem and a figure with its caption">
<h3>Org, written the way it looks</h3>
Titles, theorems, equations, figures with captions, comments and citations, drawn as you type them. <code>/</code> puts something in, <code>@</code> refers to it.
</td>
<td valign="top">
<img src="assets/readme/arcade.gif" alt="Two ASCII fighters trading blows on the dashboard of the arcade theme">
<h3>Yes, it has a fighting game</h3>
Pick the <code>arcade</code> theme with <code>SPC t t</code>, press <code>i</code> on the dashboard, and fight your editor.
</td>
</tr>
<tr>
<td valign="top">
<img src="assets/readme/leetcode.png" alt="A solution in Python on the left, and beside it the problem's page with an accepted result and its test cases">
<h3>Pages, not only text</h3>
LeetCode problems, help, notebooks and the debugger are pages with buttons and tabs, drawn by the editor on the graphics card. There is no browser in it, and <a href="docs/graphics.org">your own Lisp can draw one</a>.
</td>
<td valign="top">
<img src="assets/readme/themes.png" alt="The same git page in four themes: black and white like a Lisp machine, a green phosphor screen, newsprint and synthwave">
<h3>Themes you can feel</h3>
A theme is more than colours: borders, buttons, the cursor, the paper under the text, even the glass of an old screen. <code>SPC t t</code> shows each one as you move through them.
</td>
</tr>
</table>

There is more: several cursors, floating and docked windows, language servers, terminals, a file manager, Jupyter
notebooks, PDFs, files over SSH, and an interactive tutorial. Videos play in a window like any other, and in place inside
org files and notebooks that have a `<video>` in them. The [user guide](docs/guide.org) and the
[reference](docs/reference.org) cover them all.

## Install

zemacs is built and used on macOS. Nothing else is tested, and there are no prebuilt releases yet, so you build it from source.

```sh
brew install ecl sdl3 sdl3_ttf pkgconf     # and Rust 1.89 or later, from https://rustup.rs
git clone https://github.com/abhichavali/zemacs.git
cd zemacs
scripts/install.sh
```

That makes `~/Applications/zemacs.app` and a `zemacs` command in `~/.local/bin`. No `sudo` needed.

```sh
zemacs              # the dashboard
zemacs .            # this directory
zemacs notes.org    # a file, new or not
```

> [!IMPORTANT]
> Keep the clone where it is: the app reads its Lisp from there. To update, `git pull` and run `scripts/install.sh` again.

To try it without installing, use `cargo run -p zemacs-app`.

<details>
<summary><b>Optional tools</b>, each needed by one feature</summary>

<br>

| Tool | For |
|---|---|
| `git` | Everything under `SPC g` |
| `rg` ([ripgrep](https://github.com/BurntSushi/ripgrep)) | Searching a project |
| `pylsp`, `clangd` | Code intelligence in Python, C and C++ |
| `mutool` | Reading PDFs |
| `latex`, `dvipng` | LaTeX previews in org |
| `python3` | Notebooks, the debugger, asking Claude |
| `debugpy`, `lldb-dap` | Debugging. `M-x debug-setup` installs the first, and Xcode's command line tools have the second |
| [`ant`](https://github.com/anthropics/homebrew-tap) | Asking Claude with `SPC a c` |

</details>

## First five minutes

It is vim's grammar, so `d2w`, `ci(`, `.` and macros do what you expect. Everything else is behind the space bar.
**Press `SPC` and wait**: a panel shows what comes next.

| Keys | What you get |
|---|---|
| `SPC h t` | The interactive tutorial |
| `SPC h h` | Help on any feature, as a page beside your work |
| `M-x` | Any command by name (`M` is <kbd>⌘</kbd>) |
| `SPC f f` · `SPC p f` | Find a file · find one in this project |
| `SPC p g` | Search the whole project |
| `SPC j j` | Switch buffer |
| `SPC g g` | Git status |
| `SPC o t` | A terminal |
| `C-<ret>` · `C-w w` | Split side by side · next window |
| `⌘D` | Another cursor on the next match |
| `SPC t t` | Pick a theme, previewed as you move |
| `SPC q q` | Quit |

The rest is in the [user guide](docs/guide.org), and `SPC h h` shows it in the editor.

## Make it yours

Your configuration is `~/.zemacs.d/init.lisp`. It is a program that runs in the editor. zemacs writes a
starter copy the first time it runs and never touches it again.

```lisp
(load-theme "tokyo-night")
(set-relative-line-numbers t)
(set-completion-style "center")

;; A command is a function with no required arguments.
(defun insert-date ()
  "Insert today's date."
  (multiple-value-bind (s m h day month year) (get-decoded-time)
    (declare (ignore s m h))
    (insert (format nil "~d-~2,'0d-~2,'0d" year month day))))

(define-leader "SPC i d" "insert-date")
```

`C-c i` opens the file and `SPC h r` reloads it. A mistake in it never stops the editor from starting: the status line says what
went wrong. Every setting is on [one page](docs/config.org), and [the recipes](docs/recipes.org) have examples to copy.

## Coding agents

zemacs works with agents in both directions: you can use them in the editor, and they can use the editor.

### Use an agent in zemacs

| Keys | What it does |
|---|---|
| `SPC a a` | Runs Claude Code, Codex, Cursor or opencode in a buffer. Files the agent changes reload by themselves |
| `SPC a c` | Asks Claude to edit this buffer or change the editor itself: "make comments italic", "bind this to `SPC x`". Run `M-x claude-login` once first |
| `SPC a =` | Has Claude tidy the layout of the buffer or the selection. One `u` undoes it |

### Let an agent use zemacs

An [MCP](https://modelcontextprotocol.io) server lets an agent evaluate Lisp in your running editor, read its state and messages, and
take screenshots. Add `(server-start)` to your `init.lisp`, then register it from the clone:

```sh
claude mcp add zemacs -- python3 "$PWD/scripts/zemacs_mcp.py"
```

> [!WARNING]
> Whatever connects can run any Lisp as you, which includes reading and writing your files. The socket is
> open to your user account only.

Scripts can also run the real editor with no window. The pictures on this page were made this way:

```python
import sys; sys.path.insert(0, "scripts")
from zemacs_ctl import Zemacs

with Zemacs(args=["AGENTS.md"]) as z:
    z.keys("SPC g g")                    # type keys
    print(z.eval_value("(+ 1 2)"))       # evaluate Lisp
    print(z.state()["mode"])             # look at the result
    z.screenshot("/tmp/zemacs.png")      # and take its picture
```

The protocol is newline-delimited JSON, described in [control-mode.md](docs/control-mode.md).

### Have an agent work on zemacs

[`AGENTS.md`](AGENTS.md) is written for them, and Claude Code picks it up through `CLAUDE.md`. It has the repo map,
where a change belongs, how to build, test and check it in the real editor, known traps, and which document each kind of change must update.
A prompt to start from:

```text
Read AGENTS.md. I want zemacs to <what you want>.
Decide whether it belongs in Lisp or Rust using docs/boundary.org, add a test,
check it in the real editor with scripts/zemacs_ctl.py, and update the docs.
```

## How it works

```mermaid
flowchart LR
    keys([Keys and mouse]) --> main
    subgraph rust [Rust]
        main["Main thread<br/>input, drawing"]
        editor[("Editor<br/>buffers, windows")]
        syntax["Syntax thread<br/>tree-sitter"]
        helpers["Helper threads<br/>language servers, terminals, search"]
    end
    subgraph lisp [Common Lisp]
        image["ECL image<br/>keys, modes, commands"]
    end
    main <--> editor
    editor <--> image
    syntax --> main
    helpers --> main
    main --> screen([SDL3 on the GPU])
```

- **Lisp has its own thread.** A slow command holds up other Lisp, but not typing or drawing.
- **Every change to a document is one kind of value**, an `EditorCommand`, applied in one place, whether it came from a key or from Lisp.
- **Parsing never falls behind.** A burst of typing is parsed once, for the newest text.

The Rust lives in `crates/` and the Lisp in `runtime/`. [architecture.org](docs/architecture.org) follows one keystroke through all of it.

## Documentation

| Read | For |
|---|---|
| [User guide](docs/guide.org) | What the editor does and the keys that do it |
| [Configuration](docs/config.org) | Every setting, on one page |
| [Recipes](docs/recipes.org) | Commands, hooks, modes and themes to copy |
| [Reference](docs/reference.org) | Every Lisp function, and notebooks and PDFs in detail |
| [Architecture](docs/architecture.org) | Crates, threads and data flow |
| [Lisp or Rust?](docs/boundary.org) | Where a new feature goes, and the known limits |
| [AGENTS.md](AGENTS.md) | Working on the code, for people and agents |
| [TODO.org](TODO.org) | What is done, what is open, and why |

<details>
<summary><b>Environment variables</b>, for trying things without touching your config</summary>

<br>

| Variable | Meaning |
|---|---|
| `ZEMACS_INIT` | An init file to use in place of `~/.zemacs.d/init.lisp` |
| `ZEMACS_RUNTIME` | The `runtime/` directory to read, in place of the one in the clone it was built from |
| `ZEMACS_FONT` | A monospace `.ttf` or `.ttc`, in place of the JetBrains Mono it comes with |
| `ZEMACS_PROSE_FONT` | The proportional font for typeset pages |
| `ZEMACS_PERF` | Seconds between frame-timing reports on stderr. [How to read them](docs/testing.org) |
| `ZEMACS_CLAUDE_MODEL` | The model `SPC a c` asks, in place of `claude-opus-5-6` |
| `ANTHROPIC_API_KEY` | An API key for `SPC a c`, in place of signing in |

</details>

## Contributing

Bug reports and pull requests are welcome. Start with [AGENTS.md](AGENTS.md), which is as useful to a person as to an agent. Most features are
Lisp, so you can often write one without compiling anything. To run a single test file:

```sh
cargo test -p zemacs-lisp --test pdf_mode
```

`cargo test --workspace` runs everything and takes several minutes. GitHub runs it too, on macOS 15 and 26, for every
push to `main` and every pull request. [testing.org](docs/testing.org) explains the layout.

## License

MIT, as declared in [`Cargo.toml`](Cargo.toml).
