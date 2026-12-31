;;;; magit.lisp — what magit's commands are written with, its keys, and the modes
;;;; of the two buffers git waits for.
;;;;
;;;; Rust (`crates/git', `crates/app/src/magit/') reads repositories, keeps the
;;;; tree of sections on a page, stages and discards what is under the cursor, and
;;;; runs git on a thread of its own with a question in front of anything that
;;;; loses work. *Which commands there are* is Lisp: `magit-commands.lisp' is all
;;;; of them, a few lines each, over what this file has:
;;;;
;;;;   (magit-run '("push" "origin"))      run git, log it, refresh the pages
;;;;   (magit-git "config" "user.name")    ask git something and wait for it
;;;;   (magit-at-point "commit")           the thing the cursor is on
;;;;   (magit-read-rev "Merge: " k)        ask for a revision, and call K with it
;;;;
;;;; so a command of your own is as short as one of these:
;;;;
;;;;   (defun my-wip ()
;;;;     "Commit everything as work in progress."
;;;;     (magit-run '("commit" "--all" "-m" "wip")))
;;;;   (define-key "magit" "c x" "my-wip")
;;;;
;;;; Nothing here can lose work by going round the question: `magit-run' is the
;;;; only way to change a repository, and what it is given is looked at on the far
;;;; side, whoever wrote it. `docs/boundary.org' says where the line is and why.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; Running git

(defun %magit-verb (&rest fields)
  "Send Rust a verb and its fields. Each is a string, or a list of them."
  (magit (%join (mapcar (lambda (f)
                          (if (listp f) (%join (mapcar #'string f) (code-char 28)) (princ-to-string f)))
                        fields)
                +field+)))

(defun typed (name)
  "NAME marked as something a person typed or that came out of a repository. git
is not run when such an argument looks like a switch, which is how a branch named
`--force' stays a name."
  (concatenate 'string (string +record+) (string-trim " " name)))

(defun %magit-argv (args)
  "ARGS with the lists in it spliced and the NILs dropped, as one string."
  (let ((out nil))
    (labels ((walk (x)
               (cond ((null x))
                     ((consp x) (mapc #'walk x))
                     (t (push (princ-to-string x) out)))))
      (walk args))
    (%join (nreverse out) +field+)))

(defun magit-run-all (commands &key then quiet in ask)
  "Run the git commands COMMANDS in order, stopping at the first that fails. Each
is a list of arguments; a list inside one is spliced and a NIL is dropped, so
`(list \"push\" (transient-args 'magit-push) remote)' reads as it runs.

It returns at once. What git says goes to the echo area and to the page `$' shows,
and every page of the repository is read again when it is done. A command that can
lose work asks first; ASK is a better question than the one git's arguments make.
THEN is a list, a verb to run after success, QUIET says nothing about it, and IN
runs it in a directory and not in this repository."
  (%magit-verb "run"
               (remove nil (list (when quiet "quiet")
                                 (when then (format nil "then=~a" (%join then +choice+)))
                                 (when in (format nil "in=~a" in))
                                 (when ask (format nil "ask=~a" ask))))
               (%join (mapcar #'%magit-argv commands) +choice+))
  nil)

(defun magit-run (command &rest options)
  "Run one git command, a list of arguments. OPTIONS are `magit-run-all''s."
  (apply #'magit-run-all (list command) options))

(defun magit-git (&rest args)
  "What `git ARGS' prints, without its last newline, or NIL when it fails. For
questions only: it waits, and a command that loses work is not run at all."
  (let ((out (%git (%magit-argv args))))
    (when out (string-right-trim '(#\Newline) out))))

(defun magit-git-lines (&rest args)
  "The lines `git ARGS' prints."
  (let ((out (apply #'magit-git args)))
    (when (and out (plusp (length out))) (split-string out #\Newline))))

(defun magit-config (key)
  "The value git's configuration has for KEY, or NIL."
  (magit-git "config" "--get" key))

;;; ---------------------------------------------------------------------------
;;; What the cursor is on

(defun magit-sections ()
  "The sections the cursor is inside, innermost first, as (KIND VALUE)."
  (%query "sections" 0 0))

(defun magit-at-point (&rest kinds)
  "The value of the innermost section of one of KINDS around the cursor, or NIL:
a commit's hash, a branch's name, a file's path."
  (second (find-if (lambda (s) (member (first s) kinds :test #'string=)) (magit-sections))))

(defun magit-selected (&rest kinds)
  "The values of the sections of one of KINDS that are selected, or the one the
cursor is in, top to bottom."
  (or (loop for (kind value) in (%query "selected-sections" 0 0)
            when (member kind kinds :test #'string=) collect value)
      (let ((one (apply #'magit-at-point kinds))) (when one (list one)))))

(defun magit-page ()
  "This magit page as (VIEW ROOT OF), or NIL in any other buffer."
  (%query "magit-page" 0 0))

(defun %magit-zero-hash-p (hash)
  (every (lambda (c) (char= c #\0)) hash))

(defun magit-commit-at-point ()
  "The commit the cursor is on, or that this page shows, or NIL."
  (let ((hash (or (magit-at-point "commit" "chunk")
                  (let ((page (magit-page)))
                    (when (member (first page) '("revision") :test #'string=) (third page))))))
    (unless (and hash (%magit-zero-hash-p hash)) hash)))

(defun magit-branch-at-point ()
  "The branch the cursor is on, or NIL."
  (magit-at-point "branch"))

(defun magit-rev-at-point ()
  "The commit, branch, tag or stash the cursor is on, or NIL."
  (or (magit-at-point "commit" "branch" "tag" "stash" "chunk") (magit-commit-at-point)))

(defun magit-file-at-point ()
  "The file the cursor is on, from the root of the repository; in a file, that
file."
  (or (magit-at-point "file")
      (let ((page (magit-page)))
        (when (string= (or (first page) "") "blob")
          (let ((of (third page))) (subseq of (1+ (position #\: of))))))
      (let ((file (buffer-file-name)))
        (when file (or (magit-git "ls-files" "--full-name" "--" file) file)))))

(defun magit-root ()
  "The root of the repository around here, with a slash at the end, or NIL."
  (let ((root (or (second (magit-page)) (magit-git "rev-parse" "--show-toplevel"))))
    (when root (concatenate 'string (string-right-trim "/" root) "/"))))

(defun magit-current-branch ()
  "The branch that is checked out, or NIL when none is."
  (magit-git "symbolic-ref" "--quiet" "--short" "HEAD"))

(defun magit-remotes ()
  "The names of the remotes."
  (magit-git-lines "remote"))

(defun magit-upstream (&optional (branch (magit-current-branch)))
  "BRANCH's upstream, \"origin/main\", or NIL."
  (when branch
    (magit-git "rev-parse" "--abbrev-ref" (format nil "~a@{upstream}" branch))))

(defun magit-push-remote (&optional (branch (magit-current-branch)))
  "The remote BRANCH is pushed to, or NIL when nobody has said."
  (or (when branch (magit-config (format nil "branch.~a.pushRemote" branch)))
      (magit-config "remote.pushDefault")))

(defun magit-abbrev (hash)
  "HASH as it is shown."
  (if (and (= (length hash) 40) (every (lambda (c) (digit-char-p c 16)) hash)) (subseq hash 0 8) hash))

;;; ---------------------------------------------------------------------------
;;; Asking
;;;
;;; Each takes a label and a function, and calls it with an answer or not at all.
;;; The likeliest answer is the first in the list, so that RET is enough: the
;;; thing the cursor is on, or what Magit offers.

(defun %magit-pick (label candidates k &optional default)
  "Complete LABEL over CANDIDATES, DEFAULT first, and call K with what is chosen."
  (let* ((default (and default (magit-abbrev default)))
         (all (if default (cons default (remove default candidates :test #'string=)) candidates)))
    (completing-read (if default (format nil "~a(~a) " label default) label) all
                     (lambda (answer)
                       (let ((answer (and answer (string-trim " " answer))))
                         (cond ((and answer (plusp (length answer))) (funcall k answer))
                               ((and answer default) (funcall k default)))))))
  nil)

(defun magit-read (label k &optional empty-too)
  "Ask for some words. K is called with \"\" only when EMPTY-TOO."
  (read-string label (lambda (answer)
                       (when (and answer (or empty-too (plusp (length (string-trim " " answer)))))
                         (funcall k answer))))
  nil)

(defun magit-read-rev (label k &optional (default (or (magit-rev-at-point) (magit-current-branch))))
  "Ask for a revision: any branch, tag or commit."
  (%magit-pick label (git-refs) k default))

(defun magit-read-branch (label k &optional (default (magit-branch-at-point)))
  "Ask for a local branch."
  (%magit-pick label (git-branches) k default))

(defun magit-read-other-branch (label k)
  "Ask for a branch that is not the one checked out."
  (let ((here (magit-current-branch)) (point (magit-rev-at-point)))
    (%magit-pick label (remove here (git-refs) :test #'equal) k (unless (equal point here) point))))

(defun magit-read-remote (label k &optional default)
  "Ask for a remote. When there is only one there is nothing to ask."
  (let ((all (magit-remotes)))
    (cond ((null all) (message "no remotes; `M a' adds one"))
          ((null (rest all)) (funcall k (first all)))
          (t (%magit-pick label all k (or default (find "origin" all :test #'string=))))))
  nil)

(defun magit-read-file (label k &optional (default (magit-file-at-point)))
  "Ask for a file git knows, from the root of the repository."
  (%magit-pick label (magit-git-lines "ls-files" "--full-name" ":/") k default))

(defun magit-read-commit (label k)
  "The commit at the cursor, or one picked from the last two hundred by subject."
  (let ((here (magit-commit-at-point)))
    (if here
        (funcall k here)
        (completing-read label (magit-git-lines "log" "-n200" "--format=%h %s")
                         (lambda (line)
                           (when (and line (plusp (length line)))
                             (funcall k (subseq line 0 (position #\Space line)))))))
    nil))

(defun magit-read-author (label k)
  "Ask for somebody who has committed here."
  (%magit-pick label (remove-duplicates (magit-git-lines "log" "-n2000" "--format=%an <%ae>")
                                        :test #'string=)
               k))

(dolist (name '("magit-sections" "magit-page" "magit-commit-at-point" "magit-branch-at-point"
                "magit-rev-at-point" "magit-file-at-point" "magit-root" "magit-current-branch"
                "magit-remotes" "magit-upstream" "magit-push-remote" "magit-at-point"
                "magit-selected" "magit-git" "magit-git-lines"))
  (pushnew name *hidden-commands* :test #'string=))

;;; ---------------------------------------------------------------------------
;;; The keys that act on the page
;;;
;;; Here and not in `init.lisp', so that a config copied a year ago has them. Two
;;; maps. `"magit"' is the *state*, which layers over Normal: what it does not
;;; bind is vim's, so j, k, gg, G, v, / and C-d are what they are anywhere.
;;; `"magit-mode"' is a minor mode every page has, and answers with a selection up
;;; as well: that is where the keys are that act on what is selected.
;;;
;;; The letters are Magit's own wherever that leaves vim's motions alone, and
;;; where it does not they are `evil-collection''s: discard is `x' for `k' is up,
;;; refresh is `g r' for `gg' is the top, reverse is `-' for `v' selects. The
;;; table of what differs is in `docs/guide.org'.

(defun %magit-key (keys command &optional label)
  "Bind KEYS in magit's buffers, and have which-key call COMMAND LABEL."
  (define-key "magit" keys command)
  (when (and label (fboundp 'which-key-describe)) (which-key-describe command label)))

(defun %magit-mode-key (keys command &optional label)
  "The same with a selection up too."
  (define-key "magit-mode" keys command)
  (when (and label (fboundp 'which-key-describe)) (which-key-describe command label)))

(when (boundp '*which-key-groups*)
  (dolist (group '(("g" . "go to") ("y" . "copy, refs")))
    (setf *which-key-groups*
          (cons group (remove (car group) *which-key-groups* :key #'car :test #'string=)))))

(%magit-mode-key "s" "magit-stage" "Stage")
(%magit-mode-key "u" "magit-unstage" "Unstage")
(%magit-mode-key "x" "magit-discard" "Discard")
(%magit-mode-key "-" "magit-reverse" "Reverse")
(%magit-mode-key "a" "magit-apply" "Apply")
(%magit-mode-key "K" "magit-untrack" "Untrack")
(%magit-mode-key "q" "magit-quit" "Quit")
(%magit-key "S" "magit-stage-all" "Stage all")
(%magit-key "U" "magit-unstage-all" "Unstage all")
(%magit-key "<ret>" "magit-visit" "Visit")
(%magit-key "C-<ret>" "magit-visit-worktree" "Visit the file itself")

(%magit-key "<tab>" "magit-toggle" "Toggle section")
(%magit-key "<backtab>" "magit-cycle-all" "Cycle every section")
(%magit-key "C-<tab>" "magit-cycle" "Cycle section")
(%magit-key "n" "magit-next" "Next section")
(%magit-key "p" "magit-previous" "Previous section")
(dolist (key '("M-n" "]" "g j")) (%magit-key key "magit-next-sibling" "Next beside this"))
(dolist (key '("M-p" "[" "g k")) (%magit-key key "magit-previous-sibling" "Previous beside this"))
(%magit-key "^" "magit-up" "Section around this")

(macrolet ((levels ()
             `(progn
                ,@(loop for n from 1 to 4
                        for one = (intern (format nil "MAGIT-LEVEL-~a" n) :zemacs)
                        for all = (intern (format nil "MAGIT-LEVEL-~a-ALL" n) :zemacs)
                        append `((defun ,one ()
                                   ,(format nil "Show this section to level ~a: 1 headings, 2 files, 3 hunks, 4 all." n)
                                   (%magit-verb "level" ,n))
                                 (defun ,all ()
                                   ,(format nil "Show every section to level ~a: 1 headings, 2 files, 3 hunks, 4 all." n)
                                   (%magit-verb "level-all" ,n))
                                 (%magit-key ,(format nil "~a" n) ,(string-downcase one))
                                 (%magit-key ,(format nil "M-~a" n) ,(string-downcase all)))))))
  (levels))

(macrolet ((jumps (&rest rows)
             `(progn ,@(loop for (keys name kind what) in rows
                             append `((defun ,name ()
                                        ,(format nil "Go to ~a." what)
                                        (%magit-verb "jump" ,kind))
                                      (%magit-key ,keys ,(string-downcase name) ,what))))))
  (jumps ("g n" magit-jump-to-untracked "untracked" "the untracked files")
         ("g u" magit-jump-to-unstaged "unstaged" "the unstaged changes")
         ("g s" magit-jump-to-staged "staged" "the staged changes")
         ("g z" magit-jump-to-stashes "stashes" "the stashes")
         ("g p" magit-jump-to-unpushed "unpushed" "the commits not pushed")
         ("g f" magit-jump-to-unpulled "unpulled" "the commits not pulled")
         ("g c" magit-jump-to-recent "recent" "the recent commits")))

(%magit-key "g r" "magit-refresh" "Refresh")
(%magit-key "g R" "magit-refresh-all" "Refresh every page")
(defun magit-refresh-all ()
  "Read every magit page again."
  (magit "refresh-all"))

(defun magit-more-context ()
  "One more line around each change; in a log, twice as many commits."
  (%magit-verb "context" "+"))
(defun magit-less-context ()
  "One line fewer around each change; in a log, half as many commits."
  (%magit-verb "context" "-"))
(defun magit-default-context ()
  "Three lines around each change again; in a log, the usual number of commits."
  (%magit-verb "context" "0"))
(%magit-key "+" "magit-more-context" "More context")
(%magit-key "=" "magit-less-context" "Less context")
(%magit-key "0" "magit-default-context" "Default context")

(defun magit-process ()
  "Every git command that has been run here, with what it said."
  (%magit-verb "show" "process"))
(%magit-key "$" "magit-process" "Commands run")

(defun magit-copy-section-value ()
  "Copy what the cursor is on: a commit's hash, a branch's name, a file's path."
  (let ((value (second (first (magit-sections)))))
    (cond ((plusp (length value)) (set-register value nil) (message value))
          (t (message "nothing here to copy")))))
(defun magit-copy-buffer-revision ()
  "Copy the hash of the commit this page shows, or that is checked out."
  (let ((rev (magit-git "rev-parse" (or (magit-commit-at-point) "HEAD"))))
    (when rev (set-register rev nil) (message rev))))
(%magit-key "y s" "magit-copy-section-value" "Copy this")
(%magit-key "y b" "magit-copy-buffer-revision" "Copy the commit's hash")
(%magit-key "y r" "magit-show-refs" "Branches and tags")

(defun magit-help ()
  "How to use magit: the guide's section."
  (help "Git with magit"))
(%magit-key "SPC m ?" "magit-help" "Help")

;;; A blame, and a file as it was.
(define-key "magit-blame-mode" "b" "magit-blame-parent")
(define-key "magit-blob-mode" "q" "magit-quit")
(define-key "magit-blob-mode" "p" "magit-blob-previous")
(define-key "magit-blob-mode" "n" "magit-blob-next")
(when (fboundp 'which-key-describe)
  (which-key-describe "magit-blame-parent" "Blame before this commit"))

;;; ---------------------------------------------------------------------------
;;; git-commit-mode: a message being written
;;;
;;; The file is the one git made and is waiting for, so what is in it and how it
;;; is stripped are git's. The diff beside it, the marks at 50 and 72 columns and
;;; the older messages are Rust's (`crates/app/src/magit/write.rs').

(define-derived-mode git-commit-mode text-mode)

(define-key "git-commit-mode" "C-c C-c" "magit-commit-finish")
(define-key "git-commit-mode" "C-c C-k" "magit-commit-cancel")
(define-key "git-commit-mode" "M-p" "magit-message-older")
(define-key "git-commit-mode" "M-n" "magit-message-newer")
(define-key "git-commit-mode" "SPC m ?" "magit-help")

(defun %git-commit-trailer (name)
  "Add a trailer line NAME for somebody who has committed here."
  (magit-read-author (format nil "~a: " name)
    (lambda (who)
      ;; Above git's own lines, and with a blank line before the first trailer.
      (let* ((text (buffer-string))
             (cut (or (if (and (plusp (length text)) (char= (char text 0) #\#))
                          0
                          (let ((at (search (format nil "~%#") text))) (and at (1+ at))))
                      (length text)))
             (body (string-right-trim '(#\Newline #\Space) (subseq text 0 cut)))
             (last (subseq body (let ((at (position #\Newline body :from-end t))) (if at (1+ at) 0))))
             (trailer (and (search "-by: " last) t)))
        (replace-region 0 cut (format nil "~a~:[~%~;~]~%~a: ~a~%~%" body trailer name who))))))

(defun git-commit-signoff ()
  "Add a line saying that you signed this off."
  (let ((who (magit-git "var" "GIT_COMMITTER_IDENT")))
    (when who
      (let ((line (format nil "Signed-off-by: ~a" (subseq who 0 (1+ (position #\> who)))))
            (at (search (format nil "~%#") (buffer-string))))
        (goto-char (or at (point-max)))
        (insert (format nil "~%~a~%" line))))))
(defun git-commit-co-authored ()
  "Say who else wrote this."
  (%git-commit-trailer "Co-authored-by"))
(defun git-commit-reviewed ()
  "Say who reviewed this."
  (%git-commit-trailer "Reviewed-by"))
(define-key "git-commit-mode" "C-c C-s" "git-commit-signoff")
(define-key "git-commit-mode" "C-c C-o" "git-commit-co-authored")
(define-key "git-commit-mode" "C-c C-r" "git-commit-reviewed")

;;; ---------------------------------------------------------------------------
;;; git-rebase-mode: the todo list of an interactive rebase
;;;
;;; `r i' runs `git rebase -i', and the file git hands its editor opens in this mode.
;;; The keys are `evil-collection''s for that file: a letter sets the step under
;;; point and moves down, `M-k'/`M-j' move a step, `C-c C-c' hands the list back
;;; to git and `C-c C-k' throws it away. Every edit is an ordinary buffer edit —
;;; `u' undoes it, Insert mode types into it — because the buffer *is* the todo
;;; list: git reads whatever it says.
;;;
;;; The same buffer could have been a form or a special mode with its own model,
;;; and git-rebase.el is the argument against: the file format is eight words,
;;; and the editor already knows how to edit a line.

(defparameter *rebase-actions*
  '("pick" "reword" "edit" "squash" "fixup" "drop" "exec" "break")
  "Every step git accepts. Their first letters are distinct, which is why the
one-letter spellings a hand-edited file is full of can be recognised by them.")

(defun %rebase-word (line)
  "LINE's first word."
  (subseq line 0 (or (position #\Space line) (length line))))

(defun %rebase-step-p (line)
  "True when LINE is a step: its first word is an action, whole or abbreviated."
  (let ((word (%rebase-word line)))
    (and (plusp (length word))
         (find-if (lambda (action)
                    (or (string= word action)
                        (and (= (length word) 1)
                             (char= (char word 0) (char action 0)))))
                  *rebase-actions*)
         t)))

;;; What the list looks like. The text is git's file and nothing is added to it: a
;;; line is cut into cells, and each says how it is set. So an action is a word on a
;;; block of its colour, the hash is out of the way at the edge, a commit that is
;;; melded into the one before it stands under it, and the legend is a list of keys.

(defparameter *rebase-faces*
  '(("reword" . "function") ("edit" . "warning") ("squash" . "keyword") ("fixup" . "keyword")
    ("drop" . "error") ("exec" . "string") ("break" . "warning"))
  "The colour each action is in. `pick' has none: it is what happens anyway.")

(defun %rebase-action (line)
  "The whole word for the action LINE begins with, which may be one letter."
  (let ((word (%rebase-word line)))
    (find-if (lambda (action) (or (string= word action) (char= (char word 0) (char action 0))))
             (if (= (length word) 1) *rebase-actions* (list word)))))

(defun %rebase-step-row (line n lastp)
  "The row for LINE, a step, the Nth line of the list, and LASTP the last."
  (let* ((action (%rebase-action line)) (word (length (%rebase-word line)))
         (face (cdr (assoc action *rebase-faces* :test #'string=)))
         (melds (member action '("squash" "fixup") :test #'string=))
         (gone (string= action "drop"))
         (at (min (length line) (1+ word)))
         (end (when (member action '("pick" "reword" "edit" "squash" "fixup" "drop") :test #'string=)
                (position #\Space line :start at)))
         (subject (if end (1+ end) at))
         ;; A newer git writes the subject as a comment.
         (mark (if (eql (search "# " (subseq line subject)) 0) 2 0)))
    (list* (list n :tall 140 :card 1 :inset (if melds 3 0) :above (when (= n 1) 60) :below (when lastp 30))
           (list (subseq line 0 word) :display action :ui 88 :weight "bold" :shape "chip"
                 :tint face :face face :dim (if face nil 62) :wide 8)
           (list (subseq line word at) :display "")
           (append
            (when end (list (list (subseq line at end) :ui 88 :dim 42 :right 3)
                            (list (subseq line end (+ subject mark)) :display "")))
            (list (list (subseq line (+ subject (if end mark 0)))
                        :ui (when end 100) :cut "back" :strike gone :dim (when gone 42)))))))

(defun %rebase-legend-row (line)
  "The row for LINE, which is one of git's comments."
  (let* ((text (or (position-if (lambda (c) (not (find c "# "))) line) (length line)))
         (equals (search " = " line)) (comma (search ", " line))
         (keyp (and (eql text 2) (eql comma 3)))
         (command (when keyp
                    (cdr (assoc (char line 2)
                                '((#\p . "git-rebase-pick") (#\r . "git-rebase-reword")
                                  (#\e . "git-rebase-edit") (#\s . "git-rebase-squash")
                                  (#\f . "git-rebase-fixup") (#\d . "git-rebase-drop")
                                  (#\x . "git-rebase-exec") (#\b . "git-rebase-break")))))))
    (cond ((= text (length line)) (list '(0 :tall 50) (list line :display "")))
          (keyp
           (list* '(0 :tall 115)
                  (list (subseq line 0 2) :display "")
                  (list (subseq line 2 3) :ui 88 :shape "key" :click command :wide 3)
                  (list (subseq line 3 5) :display "")
                  (list (subseq line 5 equals) :ui 88 :dim 80 :wide (when equals 20) :cut "back" :click command)
                  (when equals
                    (list (list (subseq line equals (+ equals 3)) :display "")
                          (list (subseq line (+ equals 3)) :ui 88 :dim 62 :cut "back")))))
          ;; What goes on from the line above goes on under what it said.
          ((> text 4)
           (list '(0 :tall 90)
                 (list (subseq line 0 text) :display " " :wide 23)
                 (list (subseq line text) :ui 88 :dim 62 :cut "back")))
          (t
           (let ((title (eql (search "# Rebase " line) 0)))
             (list (if title '(0 :tall 130 :above 60) '(0 :tall 120))
                   (list (subseq line 0 text) :display "")
                   (list (subseq line text) :ui (if title 100 88) :weight (when title "bold")
                         :dim (if title nil 62) :cut "back")))))))

(defun %rebase-refresh-faces ()
  "Draw the list as it now is: see `%rebase-step-row'."
  (%dress-page (first (%query "buffer-text-info" 0 0))
               (loop for n from 1 to (line-count)
                     for line = (line-string n)
                     collect (cond ((and (plusp (length line)) (char= (char line 0) #\#))
                                    (%rebase-legend-row line))
                                   ((%rebase-step-p line)
                                    (%rebase-step-row line n (not (and (< n (line-count))
                                                                       (%rebase-step-p (line-string (1+ n)))))))
                                   (t (list '(0 :wrap t) line))))))

(defun %rebase-changed ()
  "On `*after-change-functions*': what was typed, or undone, is drawn like the rest."
  (when (string= (major-mode) "git-rebase-mode") (%rebase-refresh-faces)))
(add-hook '*after-change-functions* '%rebase-changed)

(define-derived-mode git-rebase-mode nil
  (%rebase-refresh-faces))

(defun %rebase-set-action (action)
  "Make the step under point ACTION, then move down a line — git-rebase.el's
own behaviour, so `s s s' over three commits reads as one gesture."
  (let* ((n (line-number))
         (line (line-string n)))
    (if (%rebase-step-p line)
        (let ((start (line-start n)))
          (replace-region start (+ start (length (%rebase-word line))) action)
          (%rebase-refresh-faces)
          (goto-line (min (1+ n) (line-count))))
        (message "not a rebase step"))))

(defun git-rebase-pick () "Use the commit as it is." (%rebase-set-action "pick"))
(defun git-rebase-reword () "Use the commit, but stop to edit its message." (%rebase-set-action "reword"))
(defun git-rebase-edit () "Use the commit, but stop to amend it." (%rebase-set-action "edit"))
(defun git-rebase-squash () "Meld the commit into the one before it, keeping both messages." (%rebase-set-action "squash"))
(defun git-rebase-fixup () "Meld the commit into the one before it, discarding its message." (%rebase-set-action "fixup"))
(defun git-rebase-drop () "Leave the commit out." (%rebase-set-action "drop"))

(defun %rebase-move (delta)
  "Swap the step under point with the one DELTA lines away, and follow it. Only
between steps: a step moved into the legend would be a step git never reads."
  (let* ((n (line-number))
         (m (+ n delta)))
    (if (and (<= 1 m (line-count))
             (%rebase-step-p (line-string n))
             (%rebase-step-p (line-string m)))
        (let ((a (min n m)) (b (max n m)))
          (replace-region (line-start a) (line-end b)
                          (format nil "~a~%~a" (line-string b) (line-string a)))
          (%rebase-refresh-faces)
          (goto-line m))
        (message "nothing to swap with"))))

(defun git-rebase-move-up () "Move this step up one." (%rebase-move -1))
(defun git-rebase-move-down () "Move this step down one." (%rebase-move 1))

(defun %rebase-insert-after (text)
  "A new line reading TEXT under the one point is on, and point onto it."
  (let ((at (min (point-max) (1+ (line-end)))))
    (insert-at at (format nil "~a~%" text))
    (%rebase-refresh-faces)
    (goto-char at)))

(defun git-rebase-exec ()
  "Run a shell command after this step."
  (read-string "Execute: "
    (lambda (command)
      (let ((command (and command (string-trim " " command))))
        (when (and command (plusp (length command)))
          (%rebase-insert-after (format nil "exec ~a" command))))))
  nil)

(defun git-rebase-break ()
  "Stop after this step, to look around."
  (%rebase-insert-after "break"))

(define-key "git-rebase-mode" "p" "git-rebase-pick")
(define-key "git-rebase-mode" "r" "git-rebase-reword")
(define-key "git-rebase-mode" "e" "git-rebase-edit")
(define-key "git-rebase-mode" "s" "git-rebase-squash")
(define-key "git-rebase-mode" "f" "git-rebase-fixup")
(define-key "git-rebase-mode" "d" "git-rebase-drop")
(define-key "git-rebase-mode" "x" "git-rebase-exec")
(define-key "git-rebase-mode" "b" "git-rebase-break")
(define-key "git-rebase-mode" "M-k" "git-rebase-move-up")
(define-key "git-rebase-mode" "M-j" "git-rebase-move-down")
(define-key "git-rebase-mode" "C-c C-c" "magit-rebase-finish")
(define-key "git-rebase-mode" "C-c C-k" "magit-rebase-cancel")
(define-key "git-rebase-mode" "SPC m ?" "magit-help")
