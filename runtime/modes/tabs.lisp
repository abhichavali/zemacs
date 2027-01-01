;;;; tabs.lisp — the tabs along the top of a frame.
;;;;
;;;; Which buffers have one, in what order, and where each is drawn is the editor's
;;;; (`crates/core/src/tabs.rs'), because all of it is asked in every frame. What a
;;;; page is *called* is here: nobody wants a tab that says `*leetcode*' or
;;;; `magit-log: zemacs', and only the mode that made the buffer knows better.
;;;;
;;;; A file's icon comes from dired's table, through `add-dired-type'.

(in-package :zemacs)

(defun add-tab-type (names label &key icon passing)
  "Say what the tab of a page is. NAMES is a major mode, \"magit-log-mode\", or a
buffer's own name, \"*debug*\", or a list of either. LABEL is what the tab says, and
NIL the name of the buffer without its stars. ICON is a shape by name, as in
`add-dired-type'. A buffer in one of these modes keeps its tab until it is killed,
as a file does; with PASSING it has one only while a window shows it."
  (dolist (name (if (listp names) names (list names)))
    (%do "tab-type" (format nil "~a~c~@[~a~]~c~@[~a~]" name #\Tab label #\Tab icon)
         (if passing 1 0) 0))
  names)

(loop for (names label icon passing) in
      '(("magit-status-mode"           "Magit"       "git")
        ;; One buffer each to a repository, gone back and forth between with the
        ;; status page: a tab for every one that was looked at is a row of leavings.
        ("magit-log-mode"              "Log"         "git"      t)
        ("magit-reflog-mode"           "Reflog"      "git"      t)
        ("magit-revision-mode"         "Commit"      "git"      t)
        (("magit-stash-mode" "magit-stashes-mode") "Stashes" "git" t)
        ("magit-diff-mode"             "Diff"        "git"      t)
        ("magit-refs-mode"             "Branches"    "git"      t)
        ("magit-cherry-mode"           "Cherry"      "git"      t)
        ("magit-blame-mode"            "Blame"       "git"      t)
        ("magit-process-mode"          "Git output"  "git"      t)
        ("leetcode-page-mode"          "LeetCode"    "puzzle")
        ("leetcode-list-mode"          "Problems"    "list")
        ("help-mode"                   nil           "help")
        ("help-text-mode"              nil           "help")
        ("lsp-help-mode"               "Docs"        "help"     t)
        ("xref-mode"                   "Results"     "search"   t)
        ;; And so is a directory on the way to a file.
        ("dired-mode"                  nil           "folder-open" t)
        ("terminal-mode"               nil           "terminal")
        ("ai-mode"                     nil           "chat")
        ("*ask-claude*"                "Claude"      "chat")
        ("*claude-text*"               "Claude"      "text"     t)
        ("*claude-log*"                "Claude log"  "history"  t)
        ("*claude-setup*"              "Claude setup" "gear"    t)
        ("*debug*"                     "Debugger"    "bug"      t)
        ("*debug-console*"             "Console"     "terminal" t)
        ("*tutor*"                     "Tutor"       "book")
        (("*tutor-lisp*" "*tutor-scratch*") "Practice" "lambda" t)
        ("*Messages*"                  "Messages"    "info"     t)
        ("*scratch*"                   "Scratch"     "lambda"   t))
      do (add-tab-type names label :icon icon :passing passing))

(defun next-tab ()
  "Go to the tab on the right, and from the last to the first: `g t'."
  (%do "tab-go" nil 1 0) nil)

(defun previous-tab ()
  "Go to the tab on the left, and from the first to the last: `g T'."
  (%do "tab-go" nil -1 0) nil)

(defun move-tab-right ()
  "Move this tab one place to the right."
  (%do "tab-move" nil 1 0) nil)

(defun move-tab-left ()
  "Move this tab one place to the left."
  (%do "tab-move" nil -1 0) nil)

(defun close-tab ()
  "Close this tab: kill its buffer, having asked first when there is something in
it that is not saved."
  (%do "tab-close" nil 0 0) nil)

(defun tabs-help ()
  "Open the help on tabs."
  (help "Tabs, panes and the title bar"))

(let ((taken (key-bindings)))
  (flet ((bind (how keys command)
           ;; What a config binds before it loads the modules is the config's.
           (unless (find-if (lambda (b) (and (string= (first b) "normal") (string= (second b) keys))) taken)
             (funcall how keys command))))
    (bind (lambda (keys command) (define-key "normal" keys command)) "g t" "next-tab")
    (bind (lambda (keys command) (define-key "normal" keys command)) "g T" "previous-tab")
    (loop for (keys command label) in
          '(("SPC b n" "next-tab" "Next tab")          ("SPC b p" "previous-tab" "Previous tab")
            ("SPC b >" "move-tab-right" "Move tab right") ("SPC b <" "move-tab-left" "Move tab left")
            ("SPC b k" "close-tab" "Close tab"))
          do (bind #'define-leader keys command)
             (when (fboundp 'which-key-describe) (which-key-describe command label)))))
