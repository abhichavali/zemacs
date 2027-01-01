#!/usr/bin/env python3
"""End to end: magit's keys in the real editor, on repositories made for it.

    python3 scripts/test_magit.py           # ZEMACS_BIN overrides target/debug/zemacs
    python3 scripts/test_magit.py rebase    # only the parts whose name has that in it

What the tests of the parts cannot say: that `c F` on a commit three back, with
its panel, its two git commands and the message buffer it must not open, ends with
the commit changed. Each part makes a repository of its own in a temp directory,
with a bare one beside it for a remote, presses what a person would and then asks
*git* what happened. The editor runs headless on the shipped config with a home of
its own, so neither your repositories nor your git configuration are touched.

Half a minute. Exits 1 when a check fails. Needs a built editor, git and the
standard library. ZEMACS_SHOTS, a directory, keeps pictures of the pages.
"""

import os
import shutil
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "scripts"))
from zemacs_ctl import Zemacs, ZemacsError  # noqa: E402

BINARY = os.environ.get("ZEMACS_BIN") or os.path.join(ROOT, "target/debug/zemacs")
SHOTS = os.environ.get("ZEMACS_SHOTS")
if not os.path.exists(BINARY):
    print("FAIL: no editor binary at %s (cargo build, or set ZEMACS_BIN)" % BINARY)
    sys.exit(1)

# Short: the editor's control socket lives under this home, and a socket's path
# has about a hundred characters.
TMP = os.path.realpath(tempfile.mkdtemp(prefix="zmagit-", dir="/tmp"))
os.environ.update(
    HOME=os.path.join(TMP, "home"),
    ZEMACS_INIT=os.path.join(ROOT, "runtime/init.lisp"),
    ZEMACS_RUNTIME=os.path.join(ROOT, "runtime"),
    GIT_CONFIG_NOSYSTEM="1",
)
for name in list(os.environ):
    if name.startswith("GIT_") and name != "GIT_CONFIG_NOSYSTEM":
        del os.environ[name]
os.makedirs(os.environ["HOME"])
with open(os.path.join(os.environ["HOME"], ".gitconfig"), "w") as f:
    f.write("[user]\n\tname = Ada Lovelace\n\temail = ada@example.com\n"
            "[init]\n\tdefaultBranch = main\n[advice]\n\tdetachedHead = false\n"
            # A submodule from a directory beside it, which git refuses unasked.
            "[protocol \"file\"]\n\tallow = always\n")

failures = []
PARTS = []


def part(f):
    PARTS.append(f)
    return f


def check(ok, what):
    print(("  ok    " if ok else "  FAIL  ") + what)
    if not ok:
        failures.append(what)
    return ok


class Repo:
    """A repository on screen: git by hand on one side, keys on the other."""

    def __init__(self, z, name, commits=3):
        self.z, self.dir = z, os.path.join(TMP, name)
        os.makedirs(self.dir)
        self.git("init", "-q")
        for n in range(1, commits + 1):
            self.write("f%d.txt" % n, "".join("line %d\n" % i for i in range(1, 21)))
            self.git("add", "-A")
            self.git("commit", "-q", "-m", "commit %d" % n)

    def git(self, *args, ok=True):
        # Asking must not take the lock that the editor's own command needs.
        env = dict(os.environ, GIT_OPTIONAL_LOCKS="0")
        out = subprocess.run(["git", *args], cwd=self.dir, capture_output=True, text=True, env=env)
        if ok and out.returncode:
            raise AssertionError("git %s: %s" % (" ".join(args), out.stderr))
        return out.stdout.strip()

    def remote(self):
        bare = self.dir + ".git"
        subprocess.run(["git", "init", "-q", "--bare", bare], check=True)
        self.git("remote", "add", "origin", bare)
        self.git("push", "-q", "-u", "origin", "main")
        return bare

    def write(self, path, text):
        os.makedirs(os.path.dirname(os.path.join(self.dir, path)), exist_ok=True)
        with open(os.path.join(self.dir, path), "w") as f:
            f.write(text)

    def read(self, path):
        with open(os.path.join(self.dir, path)) as f:
            return f.read()

    def edit(self, path, old, new):
        self.write(path, self.read(path).replace(old, new, 1))

    def log(self, *args):
        return self.git("log", "--format=%s", *args).split("\n")

    # --- the screen

    def status(self):
        """Its status page, freshly read."""
        self.z.eval('(%%magit-verb "status" "%s")' % self.dir)
        want = "magit: " + os.path.basename(self.dir)
        self.until(lambda: self.z.state()["buffer"] == want, "the status page")
        self.z.keys("g r")
        time.sleep(0.15)
        return self

    def text(self):
        return self.z.text()["text"]

    def until(self, what, why, timeout=8):
        end = time.time() + timeout
        while time.time() < end:
            if what():
                return True
            time.sleep(0.02)
        state = self.z.state()
        raise AssertionError("waited in vain for %s; status %r in\n%s" % (why, state["status"], self.text()[:1500]))

    def shows(self, what):
        return self.until(lambda: what in self.text(), "%r on the page" % what)

    def on(self, what):
        """The cursor on the last line that has `what` in it: the headers at the
        top of a page name the commits and branches that are below."""
        self.shows(what)
        row = max(i for i, l in enumerate(self.text().split("\n")) if what in l)
        self.z.eval_value("(progn (goto-line %d) t)" % (row + 1))
        return self

    def keys(self, keys):
        self.z.keys(keys)
        return self

    def asked(self):
        """The line at the bottom: a prompt or a question, and what is typed."""
        return [l for l in self.z.screen()["screen"].split("\n") if l and not l.startswith("transient:")][-1]

    def prompt(self, label):
        self.until(lambda: label in self.asked(), "a prompt with %r" % label)
        return self

    def answer(self, label, text):
        """Type an answer into the prompt that has `label` in it."""
        self.prompt(label)
        if text:
            self.z.keys(" ".join("SPC" if c == " " else c for c in text))
        time.sleep(0.05)
        self.z.keys("<ret>")
        return self

    def yes(self, about):
        self.prompt("(yes or no)").prompt(about)
        self.z.keys("y e s <ret>")
        self.until(lambda: "(yes or no)" not in self.asked(), "the question to go")
        return self

    def message(self, text):
        """Write and finish the message git is waiting for."""
        self.until(lambda: self.z.state()["buffer"].endswith("_EDITMSG"), "a message to write")
        self.z.eval_value('(progn (replace-region 0 (point-max) "%s") t)' % text)
        self.z.keys("<esc> C-c C-c")
        self.until(lambda: not self.z.state()["buffer"].endswith("_EDITMSG"), "the message to be taken")
        return self

    def git_says(self, want, *args):
        """git answers `want` before long: the command has run."""
        got = [None]

        def same():
            got[0] = self.git(*args, ok=False)
            return want(got[0]) if callable(want) else got[0] == want
        try:
            return self.until(same, "git %s" % " ".join(args))
        except AssertionError as e:
            raise AssertionError("git %s says %r; %s" % (" ".join(args), got[0], e))


def shot(z, name):
    if SHOTS:
        os.makedirs(SHOTS, exist_ok=True)
        z.screenshot(os.path.join(SHOTS, name))


@part
def staging(z):
    r = Repo(z, "staging")
    r.edit("f1.txt", "line 2\n", "line two\nline two and a half\n")
    r.edit("f1.txt", "line 18\n", "line eighteen\n")
    r.write("new.txt", "new\n")
    r.status().on("f1.txt").keys("<tab>").on("line eighteen").keys("s")
    r.git_says(lambda d: "+line eighteen" in d and "half" not in d, "diff", "--cached")
    check(True, "s on a hunk stages that hunk")
    r.on("+line two and a half").keys("v s")
    r.git_says(lambda d: "half" in d and "-line 2\n" not in d, "diff", "--cached")
    check(True, "s on one selected line stages that line")
    shot(z, "staging.png")
    r.keys("g u").on("Unstaged").keys("s")
    r.git_says("", "diff")
    r.on("Untracked").keys("s")
    r.git_says("f1.txt\nnew.txt", "diff", "--cached", "--name-only")
    check(True, "s on a heading stages all under it")
    r.on("new file").keys("u")
    r.git_says("f1.txt", "diff", "--cached", "--name-only")
    r.on("f1.txt").keys("x").yes("Discard").git_says("", "diff", "--cached")
    check(r.read("f1.txt").count("\n") == 20, "x on a staged file puts it back")
    r.on("new.txt").keys("x").yes("trash").until(lambda: not os.path.exists(os.path.join(r.dir, "new.txt")), "the file to go")
    check(os.path.exists(os.path.join(os.environ["HOME"], ".Trash", "new.txt")) or sys.platform != "darwin",
          "x on a file git does not know moves it to the trash")


@part
def committing(z):
    r = Repo(z, "committing")
    r.edit("f1.txt", "line 1\n", "line one\n")
    r.git("add", "-A")
    r.status().keys("c c")
    r.until(lambda: r.z.state()["buffer"] == "COMMIT_EDITMSG", "the message buffer")
    r.until(lambda: "Staged changes" in str(z.screen()) and "line one" in str(z.screen()), "the diff beside it")
    check(True, "the diff being committed is shown beside its message")
    shot(z, "commit.png")
    r.message("First line").git_says("First line", "log", "-1", "--format=%s")
    r.edit("f2.txt", "line 1\n", "line one\n")
    r.git("add", "-A")
    r.status().keys("c e").git_says("f1.txt\nf2.txt", "show", "--format=", "--name-only")
    check(len(r.log()) == 4, "c e extends the last commit")
    r.keys("c w").message("Reworded").git_says("Reworded", "log", "-1", "--format=%s")
    r.keys("c a").message("Amended").git_says("Amended", "log", "-1", "--format=%s")
    check(len(r.log()) == 4, "c w and c a change it and add none")
    r.keys("c c").until(lambda: "nothing to commit" in z.state()["status"], "to be told that there is nothing")
    r.keys("c - e c").message("Empty").git_says("Empty", "log", "-1", "--format=%s")
    check(True, "a switch turned on in the panel reaches git")
    r.edit("f3.txt", "line 1\n", "line one\n")
    r.status().keys("c c").yes("Commit every change?").message("Everything").git_says("Everything", "log", "-1", "--format=%s")
    check(r.git("status", "--porcelain") == "", "with nothing staged, c c offers to commit everything")
    r.edit("f3.txt", "line 2\n", "line two\n")
    r.git("add", "-A")
    r.status().keys("c c")
    r.until(lambda: r.z.state()["buffer"] == "COMMIT_EDITMSG", "the message buffer")
    r.z.eval_value('(progn (replace-region 0 (point-max) "kept") t)')
    r.keys("<esc> C-c C-k").until(lambda: r.z.state()["buffer"].startswith("magit:"), "the page again")
    r.keys("c c").until(lambda: r.z.state()["buffer"] == "COMMIT_EDITMSG", "the message buffer")
    r.keys("<esc> M-p").shows("kept")
    r.keys("C-c C-c").git_says("kept", "log", "-1", "--format=%s")
    check(True, "a message given up on comes back with M-p")
    r.edit("f3.txt", "line 3\n", "line three\n")
    r.git("add", "-A")
    r.status().keys("c c").until(lambda: r.z.state()["buffer"] == "COMMIT_EDITMSG", "the message buffer")
    r.keys("L o s t <esc>").until(lambda: "Lost" in r.z.text()["text"], "it typed")
    r.keys("SPC b k").until(lambda: r.z.state()["buffer"] != "COMMIT_EDITMSG", "it gone")
    r.status().keys("c c").until(lambda: r.z.state()["buffer"] == "COMMIT_EDITMSG", "the message buffer")
    r.keys("<esc> M-p").shows("Lost")
    r.keys("C-c C-c").git_says("Lost", "log", "-1", "--format=%s")
    check(True, "and so does one whose tab was closed")


@part
def fixing_up(z):
    r = Repo(z, "fixup", commits=5)
    r.edit("f2.txt", "line 1\n", "line one\n")
    r.git("add", "-A")
    r.status().on("commit 2").keys("c f").git_says("fixup! commit 2", "log", "-1", "--format=%s")
    r.on("commit 1").keys("r i")
    r.until(lambda: r.z.state()["buffer"] == "git-rebase-todo", "the list")
    r.keys("C-c C-k").until(lambda: r.z.state()["buffer"].startswith("magit:"), "the page again")
    check(r.log()[0] == "fixup! commit 2", "C-c C-k in the list changes nothing")
    r.on("commit 2").keys("r f")
    r.git_says("commit 5\ncommit 4\ncommit 3\ncommit 2\ncommit 1", "log", "--format=%s")
    check("line one" in r.git("show", ":/^commit 2"), "r f folds a fixup into its commit")
    r.edit("f3.txt", "line 1\n", "line one\n")
    r.git("add", "-A")
    r.status().on("commit 3").keys("c F")
    r.git_says(lambda d: "+line one\n" in d and "+line 1\n" not in d, "show", "--format=", ":/^commit 3")
    check(r.log() == ["commit 5", "commit 4", "commit 3", "commit 2", "commit 1"], "c F does both at once")


@part
def branches(z):
    r = Repo(z, "branches")
    r.status().keys("b c").answer("starting at", "").answer("Name for the new branch", "topic")
    r.git_says("topic", "branch", "--show-current")
    r.git("commit", "-q", "--allow-empty", "-m", "on topic")
    r.status().keys("b b").answer("Checkout", "main").git_says("main", "branch", "--show-current")
    r.keys("b n").answer("starting at", "topic").answer("Name for the new branch", "other")
    r.git_says("main\nother\ntopic", "for-each-ref", "--format=%(refname:short)", "refs/heads")
    r.keys("b m").answer("Rename branch", "other").answer("Rename other to", "renamed")
    r.git_says("main\nrenamed\ntopic", "for-each-ref", "--format=%(refname:short)", "refs/heads")
    check(True, "b c, b b, b n and b m")
    r.keys("y r").on("  topic ").keys("x").yes("topic").git_says("main\nrenamed", "for-each-ref", "--format=%(refname:short)", "refs/heads")
    check(True, "x on a branch that is not merged asks, and deletes it")
    shot(z, "refs.png")
    r.keys("q")
    r.remote()
    r.git("commit", "-q", "--allow-empty", "-m", "spun")
    r.status().keys("b s").answer("Spin off", "spin").git_says("spin", "branch", "--show-current")
    r.git_says("commit 3", "log", "-1", "--format=%s", "main")
    check(r.log()[0] == "spun", "b s takes the commits not pushed to a new branch")
    r.git("push", "-q", "origin", "spin:far")
    r.git("fetch", "-q")
    r.status().keys("b b").answer("Checkout", "origin/far").git_says("far", "branch", "--show-current")
    check(r.git("rev-parse", "--abbrev-ref", "far@{upstream}") == "origin/far", "b b on a remote's branch follows it")


@part
def conflicts(z):
    r = Repo(z, "conflicts")
    r.git("checkout", "-q", "-b", "theirs")
    r.edit("f1.txt", "line 5\n", "their line\n")
    r.git("commit", "-qam", "theirs")
    r.git("checkout", "-q", "main")
    r.edit("f1.txt", "line 5\n", "our line\n")
    r.git("commit", "-qam", "ours")
    r.status().keys("m m").answer("Merge", "theirs").shows("Merging")
    r.shows("unmerged")
    shot(z, "conflict.png")
    r.keys("m a").yes("bort").git_says("", "status", "--porcelain")
    check(r.log()[0] == "ours", "m m stops at a conflict and m a gives it up")
    r.keys("m m").answer("Merge", "theirs").on("unmerged").keys("e t").yes("Take their side of")
    r.git_says(lambda s: "UU" not in s, "status", "--porcelain")
    r.keys("m m").message("Merged").git_says("Merged", "log", "-1", "--format=%s")
    check("their line" in r.read("f1.txt"), "e t takes their side and m m commits the merge")
    # A rebase that stops, and goes on.
    r.git("reset", "-q", "--hard", "HEAD~1")
    r.status().keys("r e").answer("Rebase onto", "theirs").shows("Rebasing")
    r.write("f1.txt", "both\n")
    r.keys("g r").on("unmerged").keys("s").git_says(lambda s: "UU" not in s, "status", "--porcelain")
    r.keys("r r").message("both").git_says("both", "log", "-1", "--format=%s")
    check(r.log()[1] == "theirs", "r e stops at a conflict, s resolves it and r r goes on")


@part
def rebasing(z):
    r = Repo(z, "rebase", commits=5)
    r.status().on("commit 3").keys("r i")
    r.until(lambda: r.z.state()["buffer"] == "git-rebase-todo", "the list")
    shot(z, "rebase.png")
    r.on("commit 4").keys("d").on("commit 5").keys("M-k C-c C-c")
    r.git_says(lambda l: "commit 4" not in l and l.count("\n") == 3, "log", "--format=%s")
    check(True, "r i: d drops a commit, M-k moves one, C-c C-c runs it: %s" % r.log())
    r.status().on("commit 2").keys("r w").message("reworded 2").git_says(lambda l: "reworded 2" in l and l.count("\n") == 3, "log", "--format=%s")
    check(True, "r w rewords a commit that is not the last")
    r.status().on("reworded 2").keys("r k").yes("Remove").git_says(lambda l: "reworded 2" not in l, "log", "--format=%s")
    check(True, "r k takes a commit out")
    r.status().on("commit 1").keys("r m").shows("Rebasing")
    r.edit("f1.txt", "line 1\n", "line one\n")
    r.git("add", "-A")
    r.keys("c e").git_says(lambda d: "line one" in d, "show", "HEAD:f1.txt")
    r.keys("r r").git_says(lambda l: "rebase" not in l and l.startswith("## main"), "status", "-sb")
    check("line one" in r.git("show", ":/^commit 1"), "r m stops at a commit to change it, r r goes on")


@part
def picking(z):
    r = Repo(z, "pick")
    r.git("checkout", "-q", "-b", "side")
    for n in (1, 2):
        r.write("side%d.txt" % n, "side\n")
        r.git("add", "-A")
        r.git("commit", "-q", "-m", "side %d" % n)
    r.git("checkout", "-q", "main")
    r.status().keys("l o").answer("Log", "side").on("side 2").keys("v j A A")
    r.git_says("side 2\nside 1\ncommit 3", "log", "-3", "--format=%s")
    check(True, "A A picks the commits selected, in order")
    shot(z, "log.png")
    r.status().on("side 2").keys("V V").message("Revert side 2").git_says("Revert side 2", "log", "-1", "--format=%s")
    r.status().on("side 1").keys("_ v").git_says("D  side1.txt", "status", "--porcelain")
    check(True, "V V reverts with a commit and _ v without one")
    r.status().on("commit 3").keys("X h").answer("Hard reset to", "").yes("eset")
    r.git_says("commit 3", "log", "-1", "--format=%s")
    check(r.git("status", "--porcelain") == "", "X h resets to the commit at the cursor, after asking")


@part
def stashes(z):
    r = Repo(z, "stash")
    r.edit("f1.txt", "line 1\n", "line one\n")
    r.write("new.txt", "n\n")
    r.status().keys("z - u z").answer("Stash message", "an idea").git_says("", "status", "--porcelain")
    r.on("an idea").keys("<tab>").shows("new.txt")
    r.on("an idea").keys("a").git_says("M f1.txt\n?? new.txt", "status", "--porcelain")
    check("an idea" in r.git("stash", "list"), "a applies the stash at the cursor and keeps it")
    r.git("checkout", "-q", "."), os.remove(os.path.join(r.dir, "new.txt"))
    r.status().on("an idea").keys("z b").answer("Name for the branch", "idea").git_says("idea", "branch", "--show-current")
    r.git_says("", "for-each-ref", "refs/stash")
    check(True, "z b makes a branch of a stash")
    r.git("add", "f1.txt")
    r.edit("f2.txt", "line 1\n", "line one\n")
    r.status().keys("z i").answer("Stash the index", "").git_says(lambda s: "f1.txt" not in s and "f2.txt" in s, "status", "--porcelain")
    check(True, "z i stashes only what is staged")
    r.git("stash", "pop", "-q", "--index")
    r.status().keys("z w").answer("Stash the working tree", "").git_says("M  f1.txt\n?? new.txt", "status", "--porcelain")
    r.git_says(lambda l: l.count("\n") == 0, "stash", "list")
    r.status().keys("z w").until(lambda: "nothing unstaged" in z.state()["status"], "to be told that there is nothing")
    check(r.git("stash", "list").count("\n") == 0, "z w stashes only what is not, and nothing when there is nothing")
    r.status().on("stash@{0}").keys("x").yes("tash").git_says("", "for-each-ref", "refs/stash")
    check(True, "x drops the stash at the cursor, after asking")


@part
def remotes(z):
    r = Repo(z, "remotes")
    bare = r.remote()
    far = lambda ref="main": subprocess.run(["git", "log", "-1", "--format=%s", ref], cwd=bare, capture_output=True, text=True).stdout.strip()
    r.git("commit", "-q", "--allow-empty", "-m", "to push")
    r.status().shows("Unpushed")
    r.keys("P u").until(lambda: far() == "to push", "the push")
    check(True, "P u pushes to the upstream")
    r.git("checkout", "-q", "-b", "topic")
    r.git("commit", "-q", "--allow-empty", "-m", "on topic")
    r.status().keys("P p").until(lambda: far("topic") == "on topic", "the push")
    check(r.git("config", "branch.topic.pushRemote") == "origin", "P p remembers where a branch is pushed")
    r.git("commit", "-q", "--amend", "--allow-empty", "-m", "rewritten")
    r.status().keys("P - f p").yes("orce").until(lambda: far("topic") == "rewritten", "the forced push")
    check(True, "P -f p asks, and then forces with lease")
    other = os.path.join(TMP, "other")
    subprocess.run(["git", "clone", "-q", bare, other], check=True)
    subprocess.run("git checkout -q main && git commit -q --allow-empty -m theirs && git push -q", shell=True, cwd=other, check=True)
    r.git("checkout", "-q", "main")
    r.status().keys("f a").shows("Unpulled")
    r.keys("F u").git_says("theirs", "log", "-1", "--format=%s")
    check(True, "f a fetches and F u pulls")
    r.keys("t t").answer("Tag name", "v1").answer("Put v1 on", "").git_says("v1", "tag")
    r.keys("P T").answer("Push tag", "v1").until(lambda: far("v1") == "theirs", "the tag there")
    check(True, "t t tags and P T pushes the tag")
    r.keys("$").shows("git push")
    check("git fetch" in r.text(), "$ lists what was run")
    shot(z, "process.png")
    r.keys("q")
    # A remote that is not there says so and leaves the editor alone.
    r.git("remote", "set-url", "origin", bare + "-gone")
    r.git("commit", "-q", "--allow-empty", "-m", "nowhere")
    r.status().keys("P u").until(lambda: "does not appear" in z.state()["status"], "git's complaint")
    check(True, "a push that fails says what git said")


@part
def bisecting(z):
    r = Repo(z, "bisect", commits=8)
    r.git("tag", "good", "HEAD~7")
    r.status().keys("B B").answer("Bad revision", "").answer("Good revision", "good").shows("Bisecting")
    shot(z, "bisect.png")
    for _ in range(4):
        if "first bad" in r.git("bisect", "log"):
            break
        before = r.git("bisect", "log")
        bad = os.path.exists(os.path.join(r.dir, "f5.txt"))
        r.keys("B b" if bad else "B g").git_says(lambda l, b=before: l != b, "bisect", "log")
        time.sleep(0.3)
    check("first bad commit: " in r.git("bisect", "log") and "commit 5" in r.git("bisect", "log").split("first bad commit")[1], "B finds the commit")
    r.keys("B r").git_says("main", "branch", "--show-current")
    check(True, "B r goes back")


@part
def worktrees(z):
    r = Repo(z, "trees")
    r.status().keys("Z c").answer("starting at", "").answer("Name for the new branch", "wt").answer("Directory for it", "")
    r.until(lambda: "magit: trees-wt" == z.state()["buffer"], "the new worktree's status")
    check(os.path.exists(r.dir + "-wt/f1.txt"), "Z c makes a branch in a directory of its own, and shows it")
    r.status().keys("Z k").answer("Delete worktree", "").yes("Delete").until(lambda: not os.path.exists(r.dir + "-wt"), "the directory to go")
    check(True, "Z k deletes it, after asking")


@part
def files(z):
    r = Repo(z, "files")
    r.edit("f1.txt", "line 3\n", "line three\n")
    r.git("commit", "-qam", "three")
    r.edit("f1.txt", "line 9\n", "line nine\n")
    z.eval('(find-file "%s/f1.txt")' % r.dir)
    r.until(lambda: z.state()["buffer"] == "f1.txt", "the file")
    z.eval_value("(progn (goto-line 3) t)")
    r.keys("SPC g B").shows("three")
    r.until(lambda: "line three" in _line(z), "the cursor on the file's line")
    shot(z, "blame.png")
    r.keys("b").shows("commit 1")
    r.until(lambda: "line 3" in _line(z), "the line before that commit")
    check("line three" not in r.text(), "b in a blame goes back before the commit")
    r.keys("q").shows("line three")
    r.keys("q").until(lambda: z.state()["buffer"] == "f1.txt", "the file again")
    check(_line(z) == "line three", "q comes back to the line")
    r.keys("SPC g l").until(lambda: z.state()["buffer"] == "magit-log: files", "the file's log")
    r.on("three").keys("<ret>").shows("+line three")
    r.on("+line three").keys("<ret>").until(lambda: z.state()["buffer"].startswith("f1.txt~"), "the file as it was")
    check(_line(z) == "line three" and "line nine" not in r.text(), "RET on a line of a commit shows the file of that commit there")
    r.keys("p").until(lambda: "line three" not in r.text(), "the version before")
    r.keys("n").shows("line three")
    r.keys("q").until(lambda: z.state()["buffer"] == "magit-revision: files", "the commit again")
    check("~" not in z.eval_value("(buffer-list)"), "p and n step through versions, and q goes back to the commit and leaves none behind")
    r.on("+line three").keys("C-<ret>").until(lambda: z.state()["buffer"] == "f1.txt", "the file itself")
    check(_line(z) == "line three", "C-RET shows the file as it is now")
    r.status().on("f1.txt").keys("<tab>").on("+line nine").keys("<ret>")
    r.until(lambda: z.state()["buffer"] == "f1.txt" and _line(z) == "line nine", "the line in the file")
    check(True, "RET on a line of an unstaged diff goes to that line of the file")


@part
def sections(z):
    r = Repo(z, "sections")
    for f in ("f1.txt", "f2.txt"):
        r.edit(f, "line 2\n", "line two\n")
        r.edit(f, "line 18\n", "line eighteen\n")
    r.status().keys("M-1").until(lambda: "f1.txt" not in r.text(), "headings only")
    r.keys("M-2").until(lambda: "f1.txt" in r.text() and "@@" not in r.text(), "files")
    r.keys("M-3").until(lambda: r.text().count("@@") == 8 and "line two" not in r.text(), "hunks")
    r.keys("M-4").until(lambda: r.text().count("+line") == 4, "everything")
    check(True, "M-1 to M-4 show headings, files, hunks and lines")
    r.on("f2.txt").keys("2").until(lambda: r.text().count("@@") == 4, "one file closed")
    check(True, "2 does it to the section at the cursor")
    r.on("+line eighteen").keys("^")
    r.until(lambda: "f1.txt" in _line(z), "the file")
    r.keys("M-n").until(lambda: "f2.txt" in _line(z), "the file after it")
    r.keys("p").until(lambda: "@@ -15" in _line(z), "the last hunk before")
    r.keys("g c").until(lambda: "Recent commits" in _line(z), "the commits")
    check(True, "^, M-n, p and g c go where they say")
    r.on("f1.txt").keys("<tab>").until(lambda: "@@" not in r.text(), "it closed")
    r.on("f2.txt").keys("<tab>").until(lambda: r.text().count("@@") == 4, "it open")
    r.write("f3.txt", "changed\n")
    r.keys("g r").until(lambda: "f3.txt" in r.text(), "the new change")
    check(r.text().count("@@") == 4, "what was open is open after a refresh, and what was closed is closed")
    r.keys("+").until(lambda: "@@ -1,6 +1,6 @@" in r.text(), "a line more of context")
    r.keys("=").until(lambda: "@@ -1,5 +1,5 @@" in r.text(), "a line less")
    check(True, "+ and = change how much is shown around a change")
    r.on("commit 2").keys("y s").until(lambda: z.state()["status"] == r.git("rev-parse", "HEAD~1"), "its hash")
    # Rows and not lines: a motion goes past the title, the buttons and the gaps.
    r.on("f2.txt").keys("y y g g").until(lambda: "Head:" in _line(z), "the first row")
    r.keys("5 j").until(lambda: "@@ -15" in _line(z), "five rows down")
    check(True, "y s copies a commit's hash, and 5 j is still a motion")


@part
def applying(z):
    r = Repo(z, "applying")
    r.edit("f1.txt", "line 2\n", "line two\n")
    r.edit("f1.txt", "line 18\n", "line eighteen\n")
    r.git("commit", "-qam", "two places")
    r.status().on("two places").keys("<ret>").shows("+line two")
    r.on("+line two").keys("-").yes("Reverse").until(lambda: "line 2\n" in r.read("f1.txt"), "it undone in the file")
    check("line eighteen" in r.read("f1.txt"), "- on a hunk of a commit takes that hunk back out of the files")
    r.keys("a").until(lambda: "line two\n" in r.read("f1.txt"), "it put back")
    check(True, "a puts it in again")
    r.edit("f1.txt", "line 5\nline 6\n", "line five\nline six\n")
    r.edit("f1.txt", "line 15\n", "line fifteen\n")
    r.status().keys("M-4").on("+line fifteen").keys("x").yes("Discard").until(lambda: "line 15\n" in r.read("f1.txt"), "that hunk gone")
    check("line five" in r.read("f1.txt"), "x on a hunk discards that hunk")
    r.on("+line six").keys("v x").yes("Discard").until(lambda: "line six" not in r.read("f1.txt"), "that line gone")
    check("line five" in r.read("f1.txt"), "x on a selected line discards that line")
    r.git("add", "-A")
    r.edit("f1.txt", "line 12\n", "line twelve\n")
    r.status().keys("M-4").on("+line five").keys("x").yes("iscard").git_says("", "diff", "--cached")
    check("line twelve" in r.read("f1.txt") and "line five" not in r.read("f1.txt"),
          "x on a staged hunk takes it out of the index and the file, and leaves the rest")


@part
def slowness(z):
    r = Repo(z, "slow")
    r.remote()
    hook = os.path.join(r.dir, ".git/hooks/pre-push")
    with open(hook, "w") as f:
        f.write("#!/bin/sh\nsleep 1.5\n")
    os.chmod(hook, 0o755)
    r.git("commit", "-q", "--allow-empty", "-m", "slow")
    r.status().keys("P u")
    r.shows("Unpushed")
    worst = 0
    begun = time.time()
    for n in range(20):
        at = time.time()
        r.keys("g g" if n % 2 else "G")
        r.until(lambda: ("Head:" in _line(z)) == bool(n % 2), "the cursor to move")
        worst = max(worst, time.time() - at)
    check(time.time() - begun < 1.2 and worst < 0.1, "the cursor moves while a push is waiting (%.0f ms at worst)" % (worst * 1000))
    r.until(lambda: "Unpushed" not in r.text(), "the page read again when it is done")
    check(True, "and the page is read again when it is done")
    r.git("commit", "-q", "--allow-empty", "-m", "never")
    r.status().keys("P u").keys("$").shows("x stops it")
    shot(z, "running.png")
    r.on("x stops it").keys("x")
    r.until(lambda: "x stops it" not in r.text(), "it stopped", timeout=1)
    check("never" not in r.git("log", "--format=%s", "origin/main"), "x in $ stops a command that is running")

@part
def seldom(z):
    """The panels a week goes by without."""
    r = Repo(z, "seldom")
    r.write(".hidden", "x\n")
    r.write("log.tmp", "x\n")
    r.status().on("log.tmp").keys("i t").answer("Ignore", "").until(lambda: os.path.exists(os.path.join(r.dir, ".gitignore")), "the file")
    r.git_says(lambda s: "log.tmp" not in s, "status", "--porcelain")
    check(True, "i t ignores the file at the cursor: %r" % r.read(".gitignore"))
    r.git("add", "-A"), r.git("commit", "-qm", "hidden")
    r.status().keys("K").answer("Untrack", ".hidden").git_says("D  .hidden\n?? .hidden", "status", "--porcelain")
    r.git("reset", "-q", "--hard")
    r.keys("R").answer("Rename", "f1.txt").answer("Rename f1.txt to", "g1.txt").git_says("R  f1.txt -> g1.txt", "status", "--porcelain")
    check(True, "K untracks and R renames")
    r.git("commit", "-qam", "renamed")
    r.status().on("commit 2").keys("T T").answer("Edit the note of", "").message("a note").git_says("a note", "notes", "show", "HEAD~3")
    check(True, "T T writes a note")
    r.status().on("commit 2").keys("X s").answer("keeping the index", "").git_says("commit 2", "log", "-1", "--format=%s")
    r.git_says(lambda s: "f3.txt" in s, "diff", "--cached", "--name-only")
    r.keys("l r").shows("moving to")
    r.on("renamed").keys("X h").answer("Hard reset to", "").yes("eset").git_says("renamed", "log", "-1", "--format=%s")
    check(True, "X s moves the branch, and X h in the reflog takes it back")
    r.status().keys("d r").answer("Diff range", "HEAD~2..HEAD").shows("g1.txt")
    check(z.state()["buffer"].startswith("magit-diff"), "d r shows a range")
    r.status().on("renamed").keys("W c").until(lambda: any(f.endswith(".patch") for f in os.listdir(r.dir)), "the patch")
    name = [f for f in os.listdir(r.dir) if f.endswith(".patch")][0]
    r.git("reset", "-q", "--hard", "HEAD~1")
    r.status().keys("w w").answer("Apply patch file", os.path.join(r.dir, name)).git_says("renamed", "log", "-1", "--format=%s")
    check(True, "W c writes a patch and w w applies one")
    os.remove(os.path.join(r.dir, name))
    r.git("checkout", "-q", "-b", "side"), r.git("commit", "-q", "--allow-empty", "-m", "s1"), r.write("s.txt", "s\n")
    r.git("add", "-A"), r.git("commit", "-qm", "s2"), r.git("checkout", "-q", "main")
    r.status().keys("m p").answer("Preview merging", "side").shows("s.txt")
    check(r.git("log", "-1", "--format=%s") == "renamed", "m p shows a merge and makes none")
    r.keys("q").keys("m s").answer("Squash merge", "side").git_says("A  s.txt", "status", "--porcelain")
    r.git("reset", "-q", "--hard")
    r.status().keys("m a").answer("Absorb", "side").git_says("", "for-each-ref", "refs/heads/side")
    check(os.path.exists(os.path.join(r.dir, "s.txt")), "m a merges a branch and deletes it")
    r.git("branch", "old", "HEAD~2")
    r.status().keys("b x").answer("Reset branch", "old").answer("Reset old to", "HEAD").yes("old")
    r.git_says(r.git("rev-parse", "HEAD"), "rev-parse", "old")
    r.keys("b k").answer("Delete branch", "old").git_says("", "for-each-ref", "refs/heads/old")
    check(True, "b x moves a branch, after asking, and b k deletes a merged one")
    other = Repo(z, "library")
    r.status().keys("M a").answer("Remote name", "lib").answer("URL of lib", other.dir).git_says("lib", "remote")
    r.git_says(lambda b: "lib/main" in b, "branch", "-r")
    r.status().keys("M r").answer("Rename remote", "lib").answer("Rename lib to", "bib").git_says("bib", "remote")
    r.keys("M k").answer("Remove remote", "bib").yes("bib").git_says("", "remote")
    check(True, "M adds, fetches, renames and removes a remote")
    r.keys("o a").answer("Add submodule", other.dir).answer("Path for it", "").git_says(lambda s: "library" in s, "submodule", "status")
    check(os.path.exists(os.path.join(r.dir, "library/f1.txt")), "o a adds a submodule")
    r.status().keys("! !").answer("git ", "tag from-prompt").git_says("from-prompt", "tag")
    r.keys("! !").answer("git ", "tag -d from-prompt").yes("Delete the tag").git_says("", "tag")
    check(True, "! ! runs what is typed, and asks when it would lose something")
    into = os.path.join(TMP, "cloned")
    r.keys("C C").answer("Clone", other.dir).answer("Into", into)
    r.until(lambda: z.state()["buffer"] == "magit: cloned", "the clone's page", timeout=10)
    check(os.path.exists(os.path.join(into, "f1.txt")), "C C clones and shows it")


def _line(z):
    return z.eval_value("(line-string (line-number))").strip().strip('"').strip()


@part
def panels(z):
    r = Repo(z, "panels")
    r.status().keys("l")
    r.until(lambda: "transient: Limit to" in str(z.screen()), "the panel")
    shot(z, "transient.png")
    # The first press takes away the value that is there, the second asks.
    r.keys("- n - n").answer("How many", "2").until(lambda: "-n2" in str(z.screen()), "the value in the panel")
    r.keys("l").until(lambda: z.state()["buffer"] == "magit-log: panels", "the log")
    # Under a line that says what the page is.
    check(r.text().strip().count("\n") == 2, "an option asked for in the panel limits the log")
    r.keys("+").until(lambda: r.text().strip().count("\n") == 3, "twice as many")
    check(True, "+ in a log shows more of it")
    r.keys("L").until(lambda: "*- n" in str(z.screen()) and "-n4" in str(z.screen()), "the page's own arguments")
    check(True, "L starts from what the page shows")
    r.keys("<esc> q")
    z.eval('(progn (transient-append-suffix \'magit-commit "Create" \'("x" "Commit as WIP" my-wip)) '
           '(defun my-wip () (magit-run (list "commit" "--allow-empty" "-m" "wip"))))')
    z.eval_value("(point)")
    r.keys("c").until(lambda: "Commit as WIP" in str(z.screen()), "the row added")
    r.keys("x").git_says("wip", "log", "-1", "--format=%s")
    z.eval('(progn (define-key "magit" "c y" "my-wip-2") (defun my-wip-2 () (magit-run (list "commit" "--allow-empty" "-m" "wip 2"))))')
    z.eval_value("(point)")
    r.keys("c y").git_says("wip 2", "log", "-1", "--format=%s")
    check(True, "a config's own row, and its own key under c, both run")
    r.keys("c - s C-x C-s").until(lambda: os.path.exists(os.path.join(os.environ["HOME"], ".zemacs.d/transients.lisp")), "the saved arguments")
    r.keys("<esc> c").until(lambda: "*- s" in str(z.screen()), "the saved switch")
    r.keys("- s C-x s <esc>")
    check(True, "C-x C-s keeps a panel's arguments")
    # The keys of a panel are never the page's, however fast they come.
    r.keys("5 j P - f - f <esc>")
    check(r.git("status", "--porcelain") == "", "a panel's keys stay in the panel")


def main():
    wanted = sys.argv[1:]
    begun = time.time()
    with Zemacs(binary=BINARY, args=[os.path.join(ROOT, "README.md")], timeout=30) as z:
        z.eval_value("(point)", timeout=60)
        bad = [m for m in z.messages()["messages"] if "not loaded" in m or "ERROR" in m]
        check(not bad, "every module loads: %s" % bad)
        for f in PARTS:
            if wanted and not any(w in f.__name__ for w in wanted):
                continue
            print(f.__name__)
            try:
                f(z)
            except (AssertionError, ZemacsError) as e:
                check(False, "%s: %s" % (f.__name__, e))
                z.keys("<esc> <esc>")
        said = [m for m in z.messages()["messages"] if "ERROR" in m or "undefined" in m.lower()]
        check(not said, "no command failed in Lisp: %s" % said[:5])
    shutil.rmtree(TMP, ignore_errors=True)
    print("%s in %.0fs" % ("%d failed" % len(failures) if failures else "all passed", time.time() - begun))
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
