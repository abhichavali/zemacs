;;;; magit-commands.lisp — magit's commands and the panels they are in.
;;;;
;;;; The names, the letters and the groups are Magit's, so that its manual is this
;;;; one's too. Each section is a transient (`transient.lisp') and the commands in
;;;; it, which are git's own arguments and little else: `magit-run' runs them,
;;;; asks before anything that loses work, and reads the pages again after.
;;;; `docs/guide.org', "Git with magit", has the keys that are not Magit's.
;;;;
;;;; Only one rule is not in the code. A command that asks something reads its
;;;; panel's arguments *before* it asks, because by the time there is an answer
;;;; the command has returned and the panel it came from is gone.

(in-package :zemacs)

(defun %magit-short (hash) (magit-abbrev (or hash "")))

(defun %magit-ref-exists-p (ref)
  (magit-git "rev-parse" "--quiet" "--verify" ref))

(defun %magit-base (hash)
  "Where a rebase that is to include HASH starts."
  (if (%magit-ref-exists-p (format nil "~a^" hash)) (format nil "~a^" hash) "--root"))

(defun %magit-need-branch ()
  "The branch that is checked out, or NIL having said that there is none."
  (or (magit-current-branch) (progn (message "no branch is checked out") nil)))

(defun %magit-split-remote (ref)
  "\"origin/feature/x\" as its remote and its branch, or NIL when no remote is
called that."
  (let ((remote (find-if (lambda (r) (and (> (length ref) (1+ (length r)))
                                          (string= ref (format nil "~a/" r) :end1 (1+ (length r)))))
                         (magit-remotes))))
    (when remote (values remote (subseq ref (1+ (length remote)))))))

;;; ---------------------------------------------------------------------------
;;; c: commit

(define-transient magit-commit "Commit"
  ("Arguments"
   ("- a" "Stage every change to a file git knows" "--all")
   ("- e" "Allow an empty commit" "--allow-empty")
   ("- v" "Put the diff in the message buffer" "--verbose")
   ("- n" "Skip the hooks" "--no-verify")
   ("- R" "Be the author, and now" "--reset-author")
   ("- s" "Add a Signed-off-by line" "--signoff")
   ("- A" "Another author" "--author=" :reader magit-read-author)
   ("- D" "Another date" "--date=")
   ("- S" "Sign with a key" "--gpg-sign=")
   ("- C" "The message of a commit" "--reuse-message=" :reader magit-read-rev))
  ("Create"
   ("c" "Commit" magit-commit-create))
  ("Edit HEAD"
   ("e" "Extend" magit-commit-extend)
   ("a" "Amend" magit-commit-amend)
   ("w" "Reword" magit-commit-reword))
  ("Edit another"
   ("f" "Fixup" magit-commit-fixup)
   ("s" "Squash" magit-commit-squash)
   ("A" "Augment" magit-commit-augment))
  ("Edit it now"
   ("F" "Instant fixup" magit-commit-instant-fixup)
   ("S" "Instant squash" magit-commit-instant-squash)))

(defun %magit-staged-p ()
  "True when there is something for a commit to take."
  (null (magit-git "diff" "--cached" "--quiet")))

(defun %magit-with-staged (args k)
  "Call K with ARGS and what has to be added to them for a commit to have
something in it. With nothing staged that is every change, after a question, as
in Emacs."
  (cond ((or (%magit-staged-p) (%magit-ref-exists-p "MERGE_HEAD")
             (intersection args '("--all" "--allow-empty") :test #'string=))
         (funcall k args nil))
        ((magit-git "diff" "--quiet")
         (message "nothing to commit: `s' stages, and `c - e' allows a commit with nothing in it"))
        (t (funcall k (cons "--all" args) "Nothing is staged. Commit every change?"))))

(defun magit-commit-create ()
  "Commit what is staged. The message is written in a buffer: C-c C-c commits."
  (%magit-with-staged (transient-args 'magit-commit)
    (lambda (args ask) (magit-run (list "commit" args) :ask ask))))

(defun magit-commit-extend ()
  "Put what is staged into the last commit, and leave its message."
  (%magit-with-staged (transient-args 'magit-commit)
    (lambda (args ask) (magit-run (list "commit" "--amend" "--no-edit" args) :ask ask))))

(defun magit-commit-amend ()
  "Put what is staged into the last commit, and edit its message."
  (magit-run (list "commit" "--amend" (transient-args 'magit-commit))))

(defun magit-commit-reword ()
  "Edit the message of the commit at the cursor, or else of the last one."
  (let ((hash (magit-commit-at-point)))
    (if (or (null hash) (equal hash (magit-git "rev-parse" "HEAD")))
        (magit-run (list "commit" "--amend" "--only" (remove "--all" (transient-args 'magit-commit)
                                                             :test #'string=)))
        (magit-rebase-reword-commit))))

(defun %magit-commit-for (label how &key now edit)
  "Commit what is staged as a correction, HOW, of a commit; fold it in when NOW."
  (%magit-with-staged (transient-args 'magit-commit)
    (lambda (args ask)
      (magit-read-commit label
        (lambda (target)
          (magit-run-all
           (cons (list "commit" (unless edit "--no-edit") (format nil "~a=~a" how target) args)
                 (when now
                   (list (list "-c" "sequence.editor=true" "rebase" "-i" "--autosquash"
                               "--autostash" (%magit-base target)))))
           :ask ask))))))

(defun magit-commit-fixup ()
  "Commit what is staged as a fixup of the commit at the cursor, or of one you
pick. `r f' folds them in."
  (%magit-commit-for "Fixup: " "--fixup"))
(defun magit-commit-squash ()
  "The same as a squash, which keeps its own message for the joined one."
  (%magit-commit-for "Squash into: " "--squash"))
(defun magit-commit-augment ()
  "A squash whose message you write now."
  (%magit-commit-for "Augment: " "--squash" :edit t))
(defun magit-commit-instant-fixup ()
  "Put what is staged into the commit at the cursor, however far back it is."
  (%magit-commit-for "Fixup now: " "--fixup" :now t))
(defun magit-commit-instant-squash ()
  "The same, joining the messages."
  (%magit-commit-for "Squash now: " "--squash" :now t))

;;; ---------------------------------------------------------------------------
;;; b: branches

(define-transient magit-branch "Branch"
  (:on-open %magit-branch-labels)
  ("Arguments"
   ("- r" "Submodules too" "--recurse-submodules"))
  ("Configure"
   ("d" "description" magit-branch-description)
   ("u" "upstream" magit-branch-set-upstream :stay t)
   ("r" "rebase when pulling" magit-branch-cycle-rebase :stay t)
   ("p" "push remote" magit-branch-set-push-remote :stay t))
  ("Checkout"
   ("b" "branch or revision" magit-checkout)
   ("l" "local branch" magit-branch-checkout)
   ("c" "new branch" magit-branch-and-checkout)
   ("s" "new spin-off" magit-branch-spinoff)
   ("w" "new worktree" magit-worktree-branch)
   ("o" "new branch with no history" magit-branch-orphan))
  ("Create"
   ("n" "new branch" magit-branch-create)
   ("S" "new spin-out" magit-branch-spinout)
   ("W" "new worktree" magit-worktree-checkout))
  ("Do"
   ("m" "rename" magit-branch-rename)
   ("x" "reset" magit-branch-reset)
   ("k" "delete" magit-branch-delete)
   ("K" "delete, merged or not" magit-branch-delete-force)))

(defun %magit-branch-labels ()
  (let ((b (magit-current-branch)))
    (flet ((label (key name value) (transient-label key (format nil "~a: ~a" name (or value "not set")))))
      (cond (b (label "u" "upstream" (magit-upstream b))
               (label "p" "push remote" (magit-push-remote b))
               (label "r" "rebase when pulling"
                      (or (magit-config (format nil "branch.~a.rebase" b))
                          (let ((all (magit-config "pull.rebase"))) (and all (format nil "~a (pull.rebase)" all))))))
            (t (dolist (key '("d" "u" "r" "p")) (transient-label key "")))))))

(defun %magit-set (key value)
  "Set KEY in the repository's configuration, or take it out when VALUE is NIL."
  (if value (magit-git "config" key value) (magit-git "config" "--unset" key)))

(defun magit-branch-set-upstream ()
  "Say which branch this one follows. An empty answer: none."
  (let ((b (%magit-need-branch)))
    (when b
      (completing-read (format nil "Upstream of ~a: " b) (remove b (git-refs) :test #'string=)
        (lambda (up)
          (when up
            (if (string= up "")
                (magit-git "branch" "--unset-upstream" b)
                (unless (magit-git "branch" (format nil "--set-upstream-to=~a" up) b)
                  (message (format nil "~a is not a branch to follow" up))))
            (%magit-branch-labels)
            (magit "refresh-all")))))))

(defun magit-branch-set-push-remote ()
  "Say which remote this branch is pushed to."
  (let ((b (%magit-need-branch)))
    (when b
      (magit-read-remote (format nil "Push ~a to: " b)
        (lambda (remote)
          (%magit-set (format nil "branch.~a.pushRemote" b) remote)
          (%magit-branch-labels)
          (magit "refresh-all"))))))

(defun magit-branch-cycle-rebase ()
  "Whether a pull rebases this branch: yes, no, or as everywhere."
  (let ((b (%magit-need-branch)))
    (when b
      (let ((key (format nil "branch.~a.rebase" b)))
        (%magit-set key (cdr (assoc (magit-config key) '((nil . "true") ("true" . "false")) :test #'equal)))))))

(defun magit-branch-description ()
  "Describe this branch, in a buffer."
  (magit-run (list "branch" "--edit-description")))

(defun magit-checkout ()
  "Check out a branch, a tag or a commit. For a remote's branch that is the local
one that follows it, made if there is none."
  (let ((args (transient-args 'magit-branch)))
    (magit-read-other-branch "Checkout: "
      (lambda (rev)
        (multiple-value-bind (remote name) (%magit-split-remote rev)
          (cond ((null remote) (magit-run (list "checkout" args (typed rev))))
                ((member name (git-branches) :test #'string=)
                 (magit-run (list "checkout" args name)))
                (t (magit-run (list "checkout" args "--track" (typed rev))))))))))

(defun magit-branch-checkout ()
  "Check out a local branch. A name there is none of makes one that starts here."
  (let ((args (transient-args 'magit-branch)))
    (%magit-pick "Checkout branch: " (remove (magit-current-branch) (git-branches) :test #'equal)
      (lambda (name)
        (magit-run (list "checkout" args
                         (unless (member name (git-branches) :test #'string=) "-b")
                         (typed name)))))))

(defun %magit-read-new-branch (label k)
  "Ask where a new branch starts and then for its name, and call K with both."
  (magit-read-rev (format nil "~a starting at: " label)
    (lambda (start)
      (magit-read "Name for the new branch: " (lambda (name) (funcall k name start))))))

(defun magit-branch-and-checkout ()
  "Make a branch and move onto it."
  (let ((args (transient-args 'magit-branch)))
    (%magit-read-new-branch "Create and checkout branch"
      (lambda (name start) (magit-run (list "checkout" args "-b" (typed name) (typed start)))))))
(defun magit-branch-create ()
  "Make a branch and stay on this one."
  (%magit-read-new-branch "Create branch"
    (lambda (name start) (magit-run (list "branch" (typed name) (typed start))))))
(defun magit-branch-orphan ()
  "Start a branch that has no commits yet."
  (magit-read "Name for the branch with no history: "
    (lambda (name) (magit-run (list "checkout" "--orphan" (typed name))))))

(defun %magit-spin (name offp)
  "Move the commits nobody else has from this branch to a new one called NAME."
  (let* ((old (magit-current-branch))
         (up (magit-upstream old))
         (base (and up (magit-git "merge-base" "HEAD" up)))
         (ahead (and base (string/= base (magit-git "rev-parse" "HEAD")))))
    (cond ((and (not offp) (null (magit-git "diff" "HEAD" "--quiet")))
           (message "commit or stash the changes here first"))
          (offp
           (magit-run-all
            (list* (list "checkout" "-b" (typed name))
                   (when up (list "branch" (format nil "--set-upstream-to=~a" up) (typed name)))
                   (when (and old ahead)
                     (list (list "update-ref" "-m" (format nil "reset: moving to ~a" up)
                                 (format nil "refs/heads/~a" old) base))))
            :then '("refresh")))
          (t (magit-run-all
              (list* (list "branch" (typed name))
                     (when ahead (list (list "reset" "--keep" base)))))))))

(defun magit-branch-spinoff ()
  "Move onto a new branch, taking the commits not pushed off this one."
  (magit-read "Spin off to a branch called: " (lambda (name) (%magit-spin name t))))
(defun magit-branch-spinout ()
  "Move the commits not pushed to a new branch, and stay on this one."
  (magit-read "Spin out to a branch called: " (lambda (name) (%magit-spin name nil))))

(defun magit-branch-rename ()
  "Give a branch another name."
  (magit-read-branch "Rename branch: "
    (lambda (old)
      (magit-read (format nil "Rename ~a to: " old)
        (lambda (new) (magit-run (list "branch" "-m" (typed old) (typed new))))))
    (or (magit-branch-at-point) (magit-current-branch))))

(defun magit-branch-reset ()
  "Make a branch point at another commit."
  (magit-read-branch "Reset branch: "
    (lambda (name)
      (magit-read-rev (format nil "Reset ~a to: " name)
        (lambda (to)
          (if (equal name (magit-current-branch))
              (magit-run (list "reset" "--hard" (typed to)))
              (magit-run (list "branch" "--force" (typed name) (typed to)))))
        (or (magit-commit-at-point) (magit-upstream name))))
    (magit-current-branch)))

(defun %magit-delete-branches (names force)
  "Delete the branches NAMES, a remote's there. One with commits that are on no
other branch is asked about."
  (let ((here (magit-current-branch))
        (open (mapcar (lambda (l) (string-trim " *+" l)) (magit-git-lines "branch" "--no-merged")))
        (commands nil))
    (dolist (name names)
      (multiple-value-bind (remote branch) (%magit-split-remote name)
        (cond ((equal name here) (message (format nil "~a is checked out" name)))
              ((and remote (not (member name (git-branches) :test #'string=)))
               (push (list "push" remote "--delete" (typed branch)) commands))
              (t (push (list "branch"
                             (if (or force (member name open :test #'string=)) "-D" "-d")
                             (typed name))
                       commands)))))
    (when commands (magit-run-all (nreverse commands)))))

(defun %magit-branch-delete (force)
  (let ((here (magit-selected "branch")))
    (if here
        (%magit-delete-branches here force)
        (magit-read-other-branch "Delete branch: "
          (lambda (name) (%magit-delete-branches (list name) force)))))
  nil)
(defun magit-branch-delete ()
  "Delete the branches selected or at the cursor, or one you name. It asks about
one whose commits are nowhere else."
  (%magit-branch-delete nil))
(defun magit-branch-delete-force ()
  "Delete a branch whether or not it is merged. It asks."
  (%magit-branch-delete t))

;;; ---------------------------------------------------------------------------
;;; f F P: remotes there and back
;;;
;;; Magit's distinction, which is worth having: the *upstream* is what a branch
;;; follows and rebases onto, the *push remote* is where your own copy goes. In a
;;; repository of your own they are one place, in a fork they are two.

(define-transient magit-fetch "Fetch"
  (:on-open %magit-remote-labels)
  ("Arguments"
   ("- p" "Prune branches that are gone" "--prune")
   ("- t" "Every tag" "--tags")
   ("- F" "Force" "--force"))
  ("Fetch from"
   ("p" "the push remote" magit-fetch-from-pushremote)
   ("u" "the upstream" magit-fetch-from-upstream)
   ("e" "elsewhere" magit-fetch-other)
   ("a" "all remotes" magit-fetch-all)
   ("f" "" magit-fetch-from-upstream))
  ("Fetch"
   ("o" "another branch" magit-fetch-branch)
   ("r" "a refspec" magit-fetch-refspec)
   ("m" "submodules" magit-fetch-modules)))

(define-transient magit-pull "Pull"
  (:on-open %magit-remote-labels)
  ("Arguments"
   ("- f" "Fast-forward only" "--ff-only")
   ("- r" "Rebase onto what comes" "--rebase")
   ("- A" "Stash changes meanwhile" "--autostash")
   ("- F" "Force" "--force"))
  ("Pull from"
   ("p" "the push remote" magit-pull-from-pushremote)
   ("u" "the upstream" magit-pull-from-upstream)
   ("e" "elsewhere" magit-pull-branch)
   ("F" "" magit-pull-from-upstream)))

(define-transient magit-push "Push"
  (:on-open %magit-remote-labels)
  ("Arguments"
   ("- f" "Force with lease" "--force-with-lease")
   ("- F" "Force" "--force")
   ("- h" "Skip the hooks" "--no-verify")
   ("- n" "Only say what would happen" "--dry-run")
   ("- u" "Follow where it goes" "--set-upstream")
   ("- t" "Tags on it too" "--follow-tags"))
  ("Push this branch to"
   ("p" "the push remote" magit-push-current-to-pushremote)
   ("u" "the upstream" magit-push-current-to-upstream)
   ("e" "elsewhere" magit-push-current)
   ("P" "" magit-push-current-to-pushremote)
   ("f" "" magit-push-force))
  ("Push"
   ("o" "another branch or commit" magit-push-other)
   ("r" "refspecs" magit-push-refspecs)
   ("m" "every branch there is there" magit-push-matching)
   ("T" "a tag" magit-push-tag)
   ("t" "all tags" magit-push-tags)))

(defun %magit-remote-labels ()
  "Say where `p' and `u' go, which is the question being answered."
  (let* ((b (magit-current-branch))
         (to (magit-push-remote b))
         (name (first (%query "transient-open" 0 0)))
         (push (equal name "magit-push")))
    (cond ((null b) (unless (equal name "magit-fetch")
                      (transient-label "p" "") (transient-label "u" "")))
          (t (transient-label "p" (cond ((null to) "the push remote, after choosing it")
                                        ((equal name "magit-fetch") to)
                                        (t (format nil "~a/~a" to b))))
             (transient-label "u" (or (magit-upstream b)
                                      (if push "the upstream, after choosing it" "")))))))

(defun %magit-with-push-remote (k)
  "Call K with this branch and its push remote, asking for one the first time."
  (let ((b (%magit-need-branch)))
    (when b
      (let ((to (magit-push-remote b)))
        (if to
            (funcall k b to)
            (magit-read-remote (format nil "Push ~a to: " b)
              (lambda (remote)
                (%magit-set (format nil "branch.~a.pushRemote" b) remote)
                (funcall k b remote)))))))
  nil)

(defun %magit-upstream-parts (b)
  "The remote and the branch there that B follows, or NIL."
  (let ((remote (magit-config (format nil "branch.~a.remote" b)))
        (merge (magit-config (format nil "branch.~a.merge" b))))
    (when (and remote merge) (values remote merge))))

(defun %magit-branch-ref (b) (format nil "refs/heads/~a" b))

(defun magit-push-current-to-pushremote ()
  "Push this branch to its push remote, choosing one the first time."
  (let ((args (transient-args 'magit-push)))
    (%magit-with-push-remote
     (lambda (b to) (magit-run (list "push" "-v" args to (format nil "~a:~:*~a" (%magit-branch-ref b))))))))

(defun magit-push-force ()
  "Push this branch, replacing what is there unless somebody else has pushed."
  (%magit-with-push-remote
   (lambda (b to) (magit-run (list "push" "-v" "--force-with-lease" to (%magit-branch-ref b))))))

(defun magit-push-current-to-upstream ()
  "Push this branch to the one it follows, choosing that the first time."
  (let ((args (transient-args 'magit-push)) (b (%magit-need-branch)))
    (when b
      (multiple-value-bind (remote merge) (%magit-upstream-parts b)
        (if remote
            (magit-run (list "push" "-v" args remote (format nil "~a:~a" (%magit-branch-ref b) merge)))
            (magit-read-remote (format nil "Set upstream of ~a and push there: " b)
              (lambda (remote)
                (magit-run (list "push" "-v" "--set-upstream" args remote (%magit-branch-ref b))))))))))

(defun magit-push-current ()
  "Push this branch to a branch you name."
  (let ((args (transient-args 'magit-push)) (b (%magit-need-branch)))
    (when b
      (magit-read-remote "Push to remote: "
        (lambda (remote)
          (magit-read (format nil "Push ~a to ~a as (~a): " b remote b)
            (lambda (as)
              (magit-run (list "push" "-v" args remote
                               (format nil "~a:refs/heads/~a" (%magit-branch-ref b)
                                       (if (string= as "") b (string-trim " " as))))))
            t))))))

(defun magit-push-other ()
  "Push any branch or commit to a branch you name."
  (let ((args (transient-args 'magit-push)))
    (magit-read-rev "Push: "
      (lambda (what)
        (magit-read-remote (format nil "Push ~a to remote: " what)
          (lambda (remote)
            (magit-read (format nil "Push ~a to ~a as: " what remote)
              (lambda (as)
                (magit-run (list "push" "-v" args remote (typed (format nil "~a:refs/heads/~a" what as))))))))))))

(defun magit-push-refspecs ()
  "Push refspecs, as git takes them, with a space between two."
  (let ((args (transient-args 'magit-push)))
    (magit-read-remote "Push refspecs to: "
      (lambda (remote)
        (magit-read "Refspecs: "
          (lambda (specs)
            (magit-run (list "push" "-v" args remote (mapcar #'typed (%magit-words specs))))))))))

(defun magit-push-matching ()
  "Push every branch the remote has a branch of the same name for."
  (let ((args (transient-args 'magit-push)))
    (magit-read-remote "Push matching branches to: "
      (lambda (remote) (magit-run (list "push" "-v" args remote ":"))))))
(defun magit-push-tag ()
  "Push one tag."
  (let ((args (transient-args 'magit-push)))
    (%magit-pick "Push tag: " (magit-git-lines "tag" "--sort=-creatordate")
      (lambda (tag)
        (magit-read-remote (format nil "Push ~a to: " tag)
          (lambda (remote) (magit-run (list "push" args remote (format nil "refs/tags/~a" tag))))))
      (magit-at-point "tag"))))
(defun magit-push-tags ()
  "Push every tag."
  (let ((args (transient-args 'magit-push)))
    (magit-read-remote "Push all tags to: "
      (lambda (remote) (magit-run (list "push" "-v" args "--tags" remote))))))

(defun magit-fetch-from-pushremote ()
  "Fetch from where this branch is pushed."
  (let ((args (transient-args 'magit-fetch)))
    (%magit-with-push-remote (lambda (b to) (declare (ignore b)) (magit-run (list "fetch" args to))))))
(defun magit-fetch-from-upstream ()
  "Fetch from the remote this branch follows, or from the only one there is."
  (let* ((args (transient-args 'magit-fetch)) (b (magit-current-branch))
         (remote (and b (%magit-upstream-parts b))))
    (if remote
        (magit-run (list "fetch" args remote))
        (magit-read-remote "Fetch from: " (lambda (r) (magit-run (list "fetch" args r)))))))
(defun magit-fetch-other ()
  "Fetch from a remote you name, or from a URL."
  (let ((args (transient-args 'magit-fetch)))
    (%magit-pick "Fetch from remote or URL: " (magit-remotes)
      (lambda (r) (magit-run (list "fetch" args (typed r)))))))
(defun magit-fetch-all ()
  "Fetch from every remote."
  (magit-run (list "fetch" "--all" (transient-args 'magit-fetch))))
(defun magit-fetch-branch ()
  "Fetch one branch of a remote."
  (let ((args (transient-args 'magit-fetch)))
    (magit-read-remote "Fetch from remote: "
      (lambda (r) (magit-read "Fetch branch: "
                    (lambda (b) (magit-run (list "fetch" args r (typed b)))))))))
(defun magit-fetch-refspec ()
  "Fetch a refspec, as git takes it."
  (let ((args (transient-args 'magit-fetch)))
    (magit-read-remote "Fetch from remote: "
      (lambda (r) (magit-read "Fetch refspec: "
                    (lambda (spec) (magit-run (list "fetch" args r (typed spec)))))))))
(defun magit-fetch-modules ()
  "Fetch every submodule."
  (magit-run (list "submodule" "foreach" "git fetch")))

(defun magit-pull-from-upstream ()
  "Pull the branch this one follows, choosing it the first time."
  (let ((args (transient-args 'magit-pull)) (b (%magit-need-branch)))
    (when b
      (multiple-value-bind (remote merge) (%magit-upstream-parts b)
        (if remote
            (magit-run (list "pull" args remote merge))
            (%magit-pick (format nil "Set upstream of ~a and pull from there: " b)
              (magit-git-lines "for-each-ref" "--format=%(refname:short)" "refs/remotes")
              (lambda (up)
                (multiple-value-bind (remote name) (%magit-split-remote up)
                  (if remote
                      (magit-run-all (list (list "branch" (format nil "--set-upstream-to=~a" up) b)
                                           (list "pull" args remote (typed name))))
                      (message (format nil "~a is not a remote's branch" up)))))))))))
(defun magit-pull-from-pushremote ()
  "Pull this branch from where it is pushed."
  (let ((args (transient-args 'magit-pull)))
    (%magit-with-push-remote (lambda (b to) (magit-run (list "pull" args to b))))))
(defun magit-pull-branch ()
  "Pull a remote's branch into this one."
  (let ((args (transient-args 'magit-pull)))
    (%magit-pick "Pull: " (magit-git-lines "for-each-ref" "--format=%(refname:short)" "refs/remotes")
      (lambda (ref)
        (multiple-value-bind (remote name) (%magit-split-remote ref)
          (if remote
              (magit-run (list "pull" args remote (typed name)))
              (message (format nil "~a is not a remote's branch" ref)))))
      (magit-branch-at-point))))

;;; ---------------------------------------------------------------------------
;;; r: rebase

(define-transient magit-rebase "Rebase"
  (:on-open %magit-rebase-labels)
  ("Arguments" :when "!rebase"
   ("- k" "Keep commits that become empty" "--keep-empty")
   ("- r" "Rebase merges too" "--rebase-merges")
   ("- u" "Move the branches in between" "--update-refs")
   ("- a" "Fold in fixups and squashes" "--autosquash")
   ("- A" "Stash changes meanwhile" "--autostash")
   ("- i" "Interactively" "--interactive")
   ("- h" "Skip the hooks" "--no-verify")
   ("- d" "Date of commit: the author's" "--committer-date-is-author-date")
   ("- S" "Sign with a key" "--gpg-sign=")
   ("- s" "Strategy" "--strategy=" :choices ("ort" "resolve" "recursive" "octopus" "ours" "subtree"))
   ("- X" "Strategy's option" "--strategy-option="))
  ("Rebase this branch onto" :when "!rebase"
   ("p" "the push remote" magit-rebase-onto-pushremote)
   ("u" "the upstream" magit-rebase-onto-upstream)
   ("e" "elsewhere" magit-rebase-branch))
  ("Rebase" :when "!rebase"
   ("i" "interactively" magit-rebase-interactive)
   ("s" "some of it" magit-rebase-subset)
   ("m" "to modify a commit" magit-rebase-edit-commit)
   ("w" "to reword a commit" magit-rebase-reword-commit)
   ("k" "to remove a commit" magit-rebase-remove-commit)
   ("f" "to fold in fixups" magit-rebase-autosquash))
  ("The rebase in progress" :when "rebase"
   ("r" "Continue" magit-rebase-continue)
   ("s" "Skip this commit" magit-rebase-skip)
   ("e" "Edit what is left" magit-rebase-edit)
   ("a" "Abort" magit-rebase-abort)
   ("c" "" magit-rebase-continue)))

(defun %magit-rebase-labels ()
  (let* ((b (magit-current-branch)) (to (magit-push-remote b)))
    (transient-label "p" (if (and b to) (format nil "~a/~a" to b) ""))
    (transient-label "u" (or (magit-upstream b) (if b "the upstream, after choosing it" "")))))

(defun %magit-rebase (args &rest more)
  "Rebase with ARGS. Folding in fixups is something git does only to an
interactive one, so without `--interactive' its list is taken as git wrote it."
  (let ((quiet (and (member "--autosquash" args :test #'string=)
                    (not (member "--interactive" args :test #'string=)))))
    (magit-run (list (when quiet '("-c" "sequence.editor=true"))
                     "rebase" args (when quiet "--interactive") more))))

(defun magit-rebase-onto-upstream ()
  "Replay what this branch has on top of the branch it follows."
  (let ((args (transient-args 'magit-rebase)) (b (%magit-need-branch)))
    (when b
      (let ((up (magit-upstream b)))
        (if up
            (%magit-rebase args up)
            (magit-read-other-branch (format nil "Set upstream of ~a and rebase onto it: " b)
              (lambda (up)
                (magit-git "branch" (format nil "--set-upstream-to=~a" up) b)
                (%magit-rebase args (typed up)))))))))
(defun magit-rebase-onto-pushremote ()
  "Replay what this branch has on top of its copy on the push remote."
  (let ((args (transient-args 'magit-rebase)))
    (%magit-with-push-remote (lambda (b to) (%magit-rebase args (format nil "~a/~a" to b))))))
(defun magit-rebase-branch ()
  "Replay what this branch has on top of another."
  (let ((args (transient-args 'magit-rebase)))
    (magit-read-other-branch "Rebase onto: " (lambda (onto) (%magit-rebase args (typed onto))))))
(defun magit-rebase-interactive ()
  "Edit the list of commits from the one at the cursor on."
  (let ((args (transient-args 'magit-rebase)))
    (magit-read-commit "Rebase from: "
      (lambda (hash)
        (magit-run (list "rebase" (remove "--interactive" args :test #'string=) "--interactive"
                         (%magit-base hash)))))))
(defun magit-rebase-subset ()
  "Move the commits from the one at the cursor on, and only those, to another base."
  (let ((args (transient-args 'magit-rebase)))
    (magit-read-other-branch "Rebase some of this onto: "
      (lambda (onto)
        (magit-read-commit "From commit: "
          (lambda (hash) (%magit-rebase args "--onto" (typed onto) (%magit-base hash))))))))
(defun magit-rebase-autosquash ()
  "Fold every fixup and squash into the commit it is for."
  (let* ((args (transient-args 'magit-rebase)) (up (magit-upstream))
         (base (and up (magit-git "merge-base" "HEAD" up))))
    (flet ((from (base) (%magit-rebase (cons "--autosquash" (remove "--autosquash" args :test #'string=)) base)))
      (if base (from base) (magit-read-commit "Fold in fixups from: " (lambda (hash) (from (%magit-base hash))))))))

(defun %magit-one-commit (word label)
  "Rebase with the commit at the cursor marked WORD in git's list, and nothing
else changed."
  (let ((args (transient-args 'magit-rebase)))
    (magit-read-commit label
      (lambda (hash)
        (if (null (magit-git "merge-base" "--is-ancestor" hash "HEAD"))
            (message (format nil "~a is not in this branch" (%magit-short hash)))
            ;; The first line of the list is that commit, for the list begins
            ;; there. sed and not the image: git waits for its editor to end.
            (magit-run (list "-c" (format nil "sequence.editor=sed -i.bak -e '1s/^p[a-z]*/~a/'" word)
                             "rebase" args "--interactive" "--autostash" (%magit-base hash))
                       :ask (when (string= word "drop")
                              (format nil "Remove ~a from this branch?" (%magit-short hash)))))))))
(defun magit-rebase-edit-commit ()
  "Stop at the commit at the cursor so that it can be changed; `r r' goes on."
  (%magit-one-commit "edit" "Modify commit: "))
(defun magit-rebase-reword-commit ()
  "Edit the message of the commit at the cursor, however far back it is."
  (%magit-one-commit "reword" "Reword commit: "))
(defun magit-rebase-remove-commit ()
  "Take the commit at the cursor out of this branch. It asks."
  (%magit-one-commit "drop" "Remove commit: "))

(defun magit-rebase-continue ()
  "Go on with the rebase, once what stopped it is staged."
  (magit-run '("rebase" "--continue")))
(defun magit-rebase-skip ()
  "Leave out the commit the rebase stopped at, and go on."
  (magit-run '("rebase" "--skip")))
(defun magit-rebase-edit ()
  "Edit the list of what the rebase has still to do."
  (magit-run '("rebase" "--edit-todo")))
(defun magit-rebase-abort ()
  "Put the branch back as it was before the rebase. It asks."
  (magit-run '("rebase" "--abort")))

;;; ---------------------------------------------------------------------------
;;; m A V: merge, cherry-pick, revert

(define-transient magit-merge "Merge"
  ("Arguments" :when "!merge"
   ("- f" "Fast-forward only" "--ff-only")
   ("- n" "Always a merge commit" "--no-ff")
   ("- s" "Strategy" "--strategy=" :choices ("ort" "resolve" "recursive" "octopus" "ours" "subtree"))
   ("- X" "Strategy's option" "--strategy-option=" :choices ("ours" "theirs" "patience"))
   ("- b" "Ignore changes in spaces" "-Xignore-space-change")
   ("- w" "Ignore spaces altogether" "-Xignore-all-space")
   ("- S" "Sign with a key" "--gpg-sign="))
  ("Merge" :when "!merge"
   ("m" "Merge" magit-merge-plain)
   ("e" "Merge and edit the message" magit-merge-editmsg)
   ("n" "Merge and do not commit" magit-merge-nocommit)
   ("a" "Absorb: merge and delete it" magit-merge-absorb)
   ("i" "Into: merge this there and delete it" magit-merge-into)
   ("s" "Squash merge" magit-merge-squash)
   ("p" "Preview" magit-merge-preview))
  ("The merge in progress" :when "merge"
   ("m" "Commit it" magit-merge-commit)
   ("a" "Abort" magit-merge-abort)
   ("c" "" magit-merge-commit)))

(defun %magit-merge (label &rest how)
  (let ((args (transient-args 'magit-merge)))
    (magit-read-other-branch label (lambda (rev) (magit-run (list "merge" how args (typed rev)))))))
(defun magit-merge-plain ()
  "Merge a branch into this one."
  (%magit-merge "Merge: " "--no-edit"))
(defun magit-merge-editmsg ()
  "Merge a branch and edit what the merge commit says."
  (%magit-merge "Merge, editing the message: " "--edit"))
(defun magit-merge-nocommit ()
  "Merge a branch and stop before committing."
  (%magit-merge "Merge, without committing: " "--no-commit" "--no-ff"))
(defun magit-merge-squash ()
  "Stage everything a branch has that this one has not, as one change."
  (%magit-merge "Squash merge: " "--squash"))
(defun magit-merge-absorb ()
  "Merge a branch and then delete it."
  (let ((args (transient-args 'magit-merge)))
    (magit-read-other-branch "Absorb branch: "
      (lambda (rev) (magit-run-all (list (list "merge" "--no-edit" args (typed rev))
                                         (list "branch" "-d" (typed rev))))))))
(defun magit-merge-into ()
  "Merge this branch into another, move there and delete this one."
  (let ((args (transient-args 'magit-merge)) (b (%magit-need-branch)))
    (when b
      (magit-read-other-branch (format nil "Merge ~a into: " b)
        (lambda (to) (magit-run-all (list (list "checkout" (typed to))
                                          (list "merge" "--no-edit" args b)
                                          (list "branch" "-d" b))))))))
(defun magit-merge-preview ()
  "Show what merging a branch would bring."
  (magit-read-other-branch "Preview merging: "
    (lambda (rev) (%magit-verb "show" "diff" (list (format nil "HEAD...~a" rev)) nil))))
(defun magit-merge-commit ()
  "Commit the merge, once every conflict in it is staged."
  (magit-run '("commit")))
(defun magit-merge-abort ()
  "Give the merge up. It asks."
  (magit-run '("merge" "--abort")))

(define-transient magit-cherry-pick "Cherry-pick"
  ("Arguments" :when "!cherry-pick"
   ("- m" "Parent of a merge to follow" "--mainline=")
   ("- s" "Strategy" "--strategy=" :choices ("ort" "resolve" "recursive" "octopus" "ours" "subtree"))
   ("- F" "Fast-forward when it can" "--ff")
   ("- x" "Say in the message where it is from" "-x")
   ("- e" "Edit the message" "--edit")
   ("- S" "Sign with a key" "--gpg-sign="))
  ("Apply here" :when "!cherry-pick"
   ("A" "Pick" magit-cherry-copy)
   ("a" "Apply without committing" magit-cherry-apply))
  ("The cherry-pick in progress" :when "cherry-pick"
   ("A" "Continue" magit-sequence-continue)
   ("s" "Skip this commit" magit-sequence-skip)
   ("a" "Abort" magit-sequence-abort)))

(defun %magit-commits (label k)
  "Call K with the commits selected, oldest first, or one you name."
  (let ((all (reverse (magit-selected "commit"))))
    (if all (funcall k all) (magit-read-rev label (lambda (rev) (funcall k (list (typed rev))))))
    nil))

(defun magit-cherry-copy ()
  "Copy the commits selected, or the one at the cursor, onto this branch."
  (let ((args (transient-args 'magit-cherry-pick)))
    (%magit-commits "Cherry-pick: " (lambda (all) (magit-run (list "cherry-pick" args all))))))
(defun magit-cherry-apply ()
  "Make the changes of those commits here without committing them."
  (let ((args (remove "--ff" (transient-args 'magit-cherry-pick) :test #'string=)))
    (%magit-commits "Apply the changes of: "
      (lambda (all) (magit-run (list "cherry-pick" "--no-commit" args all))))))

(define-transient magit-revert "Revert"
  ("Arguments" :when "!revert"
   ("- m" "Parent of a merge to follow" "--mainline=")
   ("- E" "Do not edit the message" "--no-edit")
   ("- s" "Strategy" "--strategy=" :choices ("ort" "resolve" "recursive" "octopus" "ours" "subtree"))
   ("- S" "Sign with a key" "--gpg-sign="))
  ("Revert" :when "!revert"
   ("V" "Commits" magit-revert-and-commit)
   ("v" "Their changes, without committing" magit-revert-no-commit)
   ("_" "" magit-revert-and-commit))
  ("The revert in progress" :when "revert"
   ("V" "Continue" magit-sequence-continue)
   ("s" "Skip this commit" magit-sequence-skip)
   ("a" "Abort" magit-sequence-abort)
   ("_" "" magit-sequence-continue)))

(defun magit-revert-and-commit ()
  "Undo the commits selected, or the one at the cursor, with new ones."
  ;; git offers the message by itself only at a terminal.
  (let* ((args (transient-args 'magit-revert))
         (edit (unless (member "--no-edit" args :test #'string=) "--edit")))
    (%magit-commits "Revert: " (lambda (all) (magit-run (list "revert" edit args (reverse all)))))))
(defun magit-revert-no-commit ()
  "Undo the changes of those commits here without committing."
  (let ((args (remove "--no-edit" (transient-args 'magit-revert) :test #'string=)))
    (%magit-commits "Revert the changes of: "
      (lambda (all) (magit-run (list "revert" "--no-commit" args (reverse all)))))))

(defun %magit-sequence ()
  "The command that stopped halfway: git has one way to go on with each."
  (cond ((%magit-ref-exists-p "CHERRY_PICK_HEAD") "cherry-pick")
        ((%magit-ref-exists-p "REVERT_HEAD") "revert")
        ((%magit-ref-exists-p "MERGE_HEAD") "merge")
        (t "rebase")))
(defun magit-sequence-continue ()
  "Go on with what stopped halfway, once the conflicts are staged."
  (magit-run (list (%magit-sequence) "--continue")))
(defun magit-sequence-skip ()
  "Leave out the commit it stopped at."
  (magit-run (list (%magit-sequence) "--skip")))
(defun magit-sequence-abort ()
  "Give it up, and put everything back. It asks."
  (magit-run (list (%magit-sequence) "--abort")))

;;; ---------------------------------------------------------------------------
;;; X: reset

(define-transient magit-reset "Reset"
  ("Reset"
   ("b" "a branch" magit-branch-reset)
   ("f" "a file" magit-file-checkout))
  ("Reset this branch to a commit, and"
   ("s" "soft: keep the index and the files" magit-reset-soft)
   ("m" "mixed: keep the files" magit-reset-mixed)
   ("h" "hard: keep nothing" magit-reset-hard)
   ("k" "keep: keep what is not committed" magit-reset-keep)
   ("i" "only the index" magit-reset-index)
   ("w" "only the files" magit-reset-worktree)
   ("H" "" magit-reset-hard)))

(defun %magit-reset (label k)
  (magit-read-rev (format nil "~a to: " label) k (or (magit-rev-at-point) "HEAD")))
(defun magit-reset-soft ()
  "Move this branch and change neither the index nor the files."
  (%magit-reset "Reset, keeping the index and files," (lambda (r) (magit-run (list "reset" "--soft" (typed r))))))
(defun magit-reset-mixed ()
  "Move this branch and the index, and leave the files."
  (%magit-reset "Reset, keeping the files," (lambda (r) (magit-run (list "reset" "--mixed" (typed r))))))
(defun magit-reset-hard ()
  "Move this branch, the index and the files. It asks: what is not committed goes."
  (%magit-reset "Hard reset" (lambda (r) (magit-run (list "reset" "--hard" (typed r))))))
(defun magit-reset-keep ()
  "Move this branch and the files, and keep what is not committed."
  (%magit-reset "Reset, keeping changes," (lambda (r) (magit-run (list "reset" "--keep" (typed r))))))
(defun magit-reset-index ()
  "Make the index what a commit has."
  (%magit-reset "Reset the index" (lambda (r) (magit-run (list "reset" (typed r) "--" ".")))))
(defun magit-reset-worktree ()
  "Make the files what a commit has. It asks."
  (%magit-reset "Reset the files"
    (lambda (r) (magit-run (list "restore" (format nil "--source=~a" r) "--worktree" "--" ":/")))))
(defun magit-file-checkout ()
  "Make one file what it was in a commit. It asks."
  (%magit-reset "Take a file back"
    (lambda (rev)
      (magit-read-file (format nil "File to take from ~a: " rev)
        (lambda (file) (magit-run (list "checkout" (typed rev) "--" file)))))))

;;; ---------------------------------------------------------------------------
;;; t T: tags and notes

(define-transient magit-tag "Tag"
  ("Arguments"
   ("- a" "With a message" "--annotate")
   ("- s" "Signed" "--sign")
   ("- f" "Replace one there is" "--force"))
  ("Tag"
   ("t" "Create" magit-tag-create)
   ("r" "Release" magit-tag-release)
   ("k" "Delete" magit-tag-delete)
   ("p" "Prune against a remote" magit-tag-prune)))

(defun magit-tag-create ()
  "Tag the commit at the cursor, or one you name."
  (let ((args (transient-args 'magit-tag)))
    (magit-read "Tag name: "
      (lambda (name)
        (magit-read-rev (format nil "Put ~a on: " name)
          (lambda (rev) (magit-run (list "tag" args (typed name) (typed rev))))
          (or (magit-commit-at-point) "HEAD"))))))
(defun magit-tag-release ()
  "Tag this commit as a release, with a message; the last one is shown."
  (let ((args (transient-args 'magit-tag)) (last (first (magit-git-lines "tag" "--sort=-version:refname"))))
    (magit-read (format nil "Release~:[~; (the last is ~:*~a)~]: " last)
      (lambda (name)
        (magit-run (list "tag" "--annotate" (remove "--annotate" args :test #'string=) (typed name)))))))
(defun magit-tag-delete ()
  "Delete the tags selected or at the cursor, or one you name. The commits stay."
  (let ((here (magit-selected "tag")))
    (if here
        (magit-run (list "tag" "-d" here))
        (%magit-pick "Delete tag: " (magit-git-lines "tag" "--sort=-creatordate")
                     (lambda (tag) (magit-run (list "tag" "-d" (typed tag))))))))
(defun magit-tag-prune ()
  "Delete the tags here that a remote has not got. It asks."
  (magit-read-remote "Prune tags against: "
    (lambda (remote)
      (magit-run (list "fetch" remote "--prune" "+refs/tags/*:refs/tags/*")
                 :ask (format nil "Delete every tag that ~a has not got?" remote)))))

(define-transient magit-notes "Notes"
  ("Arguments"
   ("= r" "Which notes" "--ref="))
  ("Notes"
   ("T" "Edit" magit-notes-edit)
   ("r" "Remove" magit-notes-remove)
   ("m" "Merge" magit-notes-merge)
   ("p" "Prune those of commits that are gone" magit-notes-prune)))
(defun magit-notes-edit ()
  "Write a note about the commit at the cursor. Its hash stays the same."
  (let ((args (transient-args 'magit-notes)))
    (magit-read-rev "Edit the note of: " (lambda (r) (magit-run (list "notes" args "edit" (typed r)))))))
(defun magit-notes-remove ()
  "Remove the note about a commit. It asks."
  (let ((args (transient-args 'magit-notes)))
    (magit-read-rev "Remove the note of: "
      (lambda (r) (magit-run (list "notes" args "remove" (typed r))
                             :ask (format nil "Remove the note of ~a?" r))))))
(defun magit-notes-merge ()
  "Merge other notes into these."
  (let ((args (transient-args 'magit-notes)))
    (magit-read "Merge notes from: " (lambda (r) (magit-run (list "notes" args "merge" (typed r)))))))
(defun magit-notes-prune ()
  "Remove the notes of commits there no longer are."
  (magit-run (list "notes" (transient-args 'magit-notes) "prune")))

;;; ---------------------------------------------------------------------------
;;; z: stashes

(define-transient magit-stash "Stash"
  ("Arguments"
   ("- u" "Files git does not know too" "--include-untracked")
   ("- a" "Ignored files as well" "--all"))
  ("Stash"
   ("z" "both" magit-stash-both)
   ("i" "index" magit-stash-index)
   ("w" "working tree" magit-stash-worktree)
   ("x" "both, keeping the index" magit-stash-keep-index)
   ("s" "" magit-stash-both))
  ("Snapshot"
   ("Z" "both, changing nothing" magit-snapshot-both))
  ("Use"
   ("a" "Apply" magit-stash-apply)
   ("p" "Pop" magit-stash-pop)
   ("k" "Drop" magit-stash-drop)
   ("K" "Drop every one" magit-stash-clear))
  ("Inspect"
   ("l" "List" magit-stash-list)
   ("v" "Show" magit-stash-show))
  ("Transform"
   ("b" "Branch" magit-stash-branch)
   ("B" "Branch here" magit-stash-branch-here)
   ("f" "Format as a patch" magit-stash-format-patch)))

(defun %magit-stash (label k)
  "Ask for a stash's message, which may be empty, and call K with it as arguments."
  (magit-read label
              (lambda (m) (funcall k (let ((m (string-trim " " m))) (unless (string= m "") (list "-m" m)))))
              t))
(defun magit-stash-both ()
  "Put every change away, staged and not. RET for no message."
  (let ((args (transient-args 'magit-stash)))
    (%magit-stash "Stash message: " (lambda (m) (magit-run (list "stash" "push" args m))))))
(defun magit-stash-index ()
  "Put away what is staged and leave the rest."
  (%magit-stash "Stash the index, message: " (lambda (m) (magit-run (list "stash" "push" "--staged" m)))))
(defun magit-stash-worktree ()
  "Put away what is not staged and leave what is."
  (let ((args (transient-args 'magit-stash)))
    ;; With nothing to put away git makes no stash and calls that a success, and
    ;; the pop below would then take one that was there before.
    (if (not (or (magit-git-lines "diff" "--name-only")
                 (and (intersection args '("--include-untracked" "--all") :test #'string=)
                      (magit-git-lines "ls-files" "--others" "--exclude-standard" "--directory"))))
        (message "nothing unstaged to stash")
        (%magit-stash "Stash the working tree, message: "
          (lambda (m)
            (if (%magit-staged-p)
                ;; What is staged steps aside for a moment.
                (magit-run-all (list (list "stash" "push" "--staged" "-m" "the index, for a moment")
                                     (list "stash" "push" args m)
                                     (list "stash" "pop" "--index" "stash@{1}")))
                (magit-run (list "stash" "push" args m))))))))
(defun magit-stash-keep-index ()
  "Stash everything, and leave what is staged as it is."
  (let ((args (transient-args 'magit-stash)))
    (%magit-stash "Stash, keeping the index, message: "
      (lambda (m) (magit-run (list "stash" "push" "--keep-index" args m))))))
(defun magit-snapshot-both ()
  "Save a copy of every change as a stash, and leave them all where they are."
  (let ((hash (magit-git "stash" "create")))
    (if (plusp (length hash))
        (magit-run (list "stash" "store" "-m" (format nil "snapshot of ~a" (or (magit-current-branch) "HEAD")) hash))
        (message "nothing to save"))))

(defun %magit-with-stash (label k)
  "Call K with the stash at the cursor, or one picked from the list."
  (let ((here (magit-at-point "stash")) (all (magit-git-lines "stash" "list")))
    (cond (here (funcall k here))
          ((null all) (message "no stashes"))
          (t (completing-read label all
               (lambda (line)
                 (when line
                   (let ((line (if (string= line "") (first all) line)))
                     (funcall k (subseq line 0 (position #\: line)))))))))
    nil))
(defun magit-stash-apply ()
  "Bring a stash's changes back, and keep the stash."
  (%magit-with-stash "Apply stash: " (lambda (s) (magit-run (list "stash" "apply" (typed s))))))
(defun magit-stash-pop ()
  "Bring a stash's changes back, and drop it if that goes well."
  (%magit-with-stash "Pop stash: " (lambda (s) (magit-run (list "stash" "pop" (typed s))))))
(defun magit-stash-drop ()
  "Drop the stashes selected or at the cursor, or one you pick. It asks."
  (let ((here (magit-selected "stash")))
    (if (rest here)
        ;; From the end: dropping one renames those after it.
        (magit-run-all (mapcar (lambda (s) (list "stash" "drop" s)) (reverse here))
                       :ask (format nil "Drop ~a stashes?" (length here)))
        (%magit-with-stash "Drop stash: " (lambda (s) (magit-run (list "stash" "drop" (typed s))))))))
(defun magit-stash-clear ()
  "Drop every stash. It asks."
  (magit-run '("stash" "clear")))
(defun magit-stash-list ()
  "Every stash, on a page."
  (%magit-verb "show" "stashes"))
(defun magit-stash-show ()
  "What is in a stash."
  (%magit-with-stash "Show stash: " (lambda (s) (%magit-verb "show" "stash" s nil))))
(defun magit-stash-branch ()
  "Make a branch where a stash was made, with its changes on it."
  (%magit-with-stash "Branch from stash: "
    (lambda (s) (magit-read "Name for the branch: "
                  (lambda (name) (magit-run (list "stash" "branch" (typed name) (typed s))))))))
(defun magit-stash-branch-here ()
  "Make a branch here and bring a stash's changes onto it."
  (%magit-with-stash "Branch here from stash: "
    (lambda (s) (magit-read "Name for the branch: "
                  (lambda (name) (magit-run-all (list (list "checkout" "-b" (typed name))
                                                      (list "stash" "apply" (typed s)))))))))
(defun magit-stash-format-patch ()
  "Write a stash to a patch file at the root of the repository."
  (%magit-with-stash "Patch from stash: "
    (lambda (s)
      (let ((file (format nil "~a.patch" (substitute #\- #\{ (remove #\} (remove #\@ s))))))
        (magit-run (list "diff" (format nil "--output=~a" file) (format nil "~a^" s) s))
        (message (format nil "wrote ~a" file))))))

;;; ---------------------------------------------------------------------------
;;; d D: diffs

(define-transient magit-diff "Diff"
  ("Arguments"
   ("- -" "Only this file" "file:" :reader magit-read-file)
   ("- b" "Ignore changes in spaces" "--ignore-space-change")
   ("- w" "Ignore spaces altogether" "--ignore-all-space")
   ("- U" "Lines of context" "-U" :reader magit-read)
   ("- W" "The whole function" "--function-context")
   ("- A" "Algorithm" "--diff-algorithm=" :choices ("default" "minimal" "patience" "histogram"))
   ("- i" "Submodules" "--ignore-submodules=" :choices ("untracked" "dirty" "all"))
   ("- R" "The other way round" "-R"))
  ("Diff"
   ("d" "What the cursor is on" magit-diff-dwim)
   ("r" "Range" magit-diff-range)
   ("u" "Unstaged" magit-diff-unstaged)
   ("s" "Staged" magit-diff-staged)
   ("w" "Working tree, since HEAD" magit-diff-worktree))
  ("Show"
   ("c" "Commit" magit-show-commit)
   ("t" "Stash" magit-stash-show)))

(define-transient magit-diff-refresh "Refresh the diff"
  (:value-from-page t)
  ("Arguments"
   ("- -" "Only this file" "file:" :reader magit-read-file)
   ("- b" "Ignore changes in spaces" "--ignore-space-change")
   ("- w" "Ignore spaces altogether" "--ignore-all-space")
   ("- U" "Lines of context" "-U" :reader magit-read)
   ("- W" "The whole function" "--function-context")
   ("- A" "Algorithm" "--diff-algorithm=" :choices ("default" "minimal" "patience" "histogram"))
   ("- i" "Submodules" "--ignore-submodules=" :choices ("untracked" "dirty" "all"))
   ("- R" "The other way round" "-R"))
  ("Refresh"
   ("g" "With these arguments" magit-page-refresh)
   ("r" "Between .. and ..." magit-diff-switch-range-type)
   ("f" "The two ends the other way" magit-diff-flip-revs)))

(defun %magit-files-of (args)
  "The files among ARGS, and the rest."
  (let ((file (transient-value args "file:")))
    (values (when file (list file))
            (remove-if (lambda (a) (and (> (length a) 5) (string= "file:" a :end2 5))) args))))

(defun %magit-show-diff (range)
  (multiple-value-bind (files args) (%magit-files-of (transient-args 'magit-diff))
    (%magit-verb "show" "diff" range args files)))
(defun magit-diff-unstaged ()
  "What is changed and not staged."
  (%magit-show-diff nil))
(defun magit-diff-staged ()
  "What is staged."
  (%magit-show-diff '("--cached")))
(defun magit-diff-worktree ()
  "Everything that is not committed."
  (%magit-show-diff '("HEAD")))
(defun magit-diff-range ()
  "The difference between two commits: \"main..topic\", or \"main...topic\" from
where they parted. One commit is compared with the files here."
  (let ((fired *transient-fired*))
    (magit-read-rev "Diff range: "
      (lambda (range)
        (let ((*transient-fired* fired)) (%magit-show-diff (%magit-words range)))))))
(defun magit-diff-dwim ()
  "The diff of what the cursor is on."
  (let ((commit (magit-at-point "commit" "chunk")) (stash (magit-at-point "stash"))
        (branch (magit-branch-at-point)))
    (cond (stash (%magit-verb "show" "stash" stash nil))
          (commit (%magit-verb "show" "revision" commit nil))
          (branch (%magit-show-diff (list (format nil "HEAD...~a" branch))))
          ((magit-at-point "staged") (magit-diff-staged))
          ((magit-at-point "unstaged") (magit-diff-unstaged))
          ((magit-at-point "unpushed") (%magit-show-diff (list (format nil "~a...HEAD" (magit-at-point "unpushed")))))
          ((magit-at-point "unpulled") (%magit-show-diff (list (format nil "HEAD...~a" (magit-at-point "unpulled")))))
          (t (magit-diff-worktree)))))
(defun magit-show-commit ()
  "A commit: its message and what it changed."
  (magit-read-rev "Show commit: " (lambda (rev) (%magit-verb "show" "revision" rev nil))))

(defun magit-page-refresh ()
  "Show this page again with the arguments that are on."
  (multiple-value-bind (files args) (%magit-files-of (rest *transient-fired*))
    (%magit-verb "args" args files)))

(defun %magit-page-range (change)
  "Show this diff again with CHANGE applied to the two ends of its range."
  (let* ((page (magit-page)) (of (or (third page) "")) (dots (search ".." of)))
    (if (and (string= (first page) "diff") dots)
        (let ((three (string= "..." (subseq of dots (min (length of) (+ dots 3))))))
          (%magit-show-diff
           (list (funcall change (subseq of 0 dots) (subseq of (+ dots (if three 3 2))) three))))
        (message "this page is not of a range"))))
(defun magit-diff-switch-range-type ()
  "Compare the two ends, or the second with where they parted."
  (%magit-page-range (lambda (a b three) (format nil "~a~:[...~;..~]~a" a three b))))
(defun magit-diff-flip-revs ()
  "Swap the two ends."
  (%magit-page-range (lambda (a b three) (format nil "~a~:[..~;...~]~a" b three a))))

;;; ---------------------------------------------------------------------------
;;; l L: logs

(define-transient magit-log "Log"
  (:value "--graph" "-n256")
  ("Limit to"
   ("- n" "How many" "-n" :reader magit-read)
   ("- -" "This file" "file:" :reader magit-read-file)
   ("- A" "Author" "--author=" :reader magit-read-author)
   ("- F" "Message" "--grep=")
   ("- i" "Whatever the case" "--regexp-ignore-case")
   ("- I" "Messages without it" "--invert-grep")
   ("- G" "Changed lines matching" "-G" :reader magit-read)
   ("- S" "Added or removed text" "-S" :reader magit-read)
   ("- s" "Since" "--since=")
   ("- u" "Until" "--until=")
   ("- m" "No merges" "--no-merges")
   ("- p" "First parents only" "--first-parent"))
  ("Show"
   ("- g" "Graph" "--graph")
   ("- r" "Oldest first" "--reverse")
   ("- t" "Branches not mixed" "--topo-order")
   ("- d" "Strictly by date" "--date-order")
   ("- f" "Through renames" "--follow"))
  ("Log"
   ("l" "current" magit-log-current)
   ("h" "HEAD" magit-log-head)
   ("u" "related" magit-log-related)
   ("o" "other" magit-log-other))
  ("All"
   ("L" "local branches" magit-log-branches)
   ("b" "all branches" magit-log-all-branches)
   ("a" "all references" magit-log-all))
  ("Reflog"
   ("r" "current" magit-reflog-current)
   ("O" "other" magit-reflog-other)
   ("H" "HEAD" magit-reflog-head)))

(define-transient magit-log-refresh "Refresh the log"
  (:value-from-page t)
  ("Limit to"
   ("- n" "How many" "-n" :reader magit-read)
   ("- -" "This file" "file:" :reader magit-read-file)
   ("- A" "Author" "--author=" :reader magit-read-author)
   ("- F" "Message" "--grep=")
   ("- i" "Whatever the case" "--regexp-ignore-case")
   ("- I" "Messages without it" "--invert-grep")
   ("- G" "Changed lines matching" "-G" :reader magit-read)
   ("- S" "Added or removed text" "-S" :reader magit-read)
   ("- s" "Since" "--since=")
   ("- u" "Until" "--until=")
   ("- m" "No merges" "--no-merges")
   ("- p" "First parents only" "--first-parent"))
  ("Show"
   ("- g" "Graph" "--graph")
   ("- r" "Oldest first" "--reverse")
   ("- t" "Branches not mixed" "--topo-order")
   ("- d" "Strictly by date" "--date-order")
   ("- f" "Through renames" "--follow"))
  ("Refresh"
   ("g" "With these arguments" magit-page-refresh)))

(defun %magit-log-args ()
  "The arguments of `l', put as git takes them."
  (transient-args 'magit-log))

(defun %magit-show-log (revs &optional (all (%magit-log-args)))
  (multiple-value-bind (files args) (%magit-files-of all)
    (%magit-verb "show" "log" args revs files)))
(defun magit-log-current ()
  "The commits of this branch."
  (%magit-show-log (list (or (magit-current-branch) "HEAD"))))
(defun magit-log-head ()
  "The commits HEAD has."
  (%magit-show-log '("HEAD")))
(defun magit-log-related ()
  "This branch, the one it follows and its copy on the push remote, together."
  (let* ((b (magit-current-branch)) (to (magit-push-remote b))
         (there (and to (format nil "~a/~a" to b))))
    (%magit-show-log (remove-duplicates
                      (remove nil (list (or b "HEAD") (magit-upstream b)
                                        (and there (%magit-ref-exists-p there) there)))
                      :test #'string=))))
(defun magit-log-other ()
  "The commits of a branch or a range, \"main..topic\"; several with spaces."
  (let ((args (%magit-log-args)))
    (magit-read-rev "Log: " (lambda (revs) (%magit-show-log (%magit-words revs) args)))))
(defun magit-log-branches ()
  "The commits of every local branch."
  (%magit-show-log '("HEAD" "--branches")))
(defun magit-log-all-branches ()
  "The commits of every branch, here and on the remotes."
  (%magit-show-log '("HEAD" "--branches" "--remotes")))
(defun magit-log-all ()
  "The commits of everything that has a name."
  (%magit-show-log '("HEAD" "--all")))
(defun magit-reflog-current ()
  "Where this branch has been."
  (%magit-verb "show" "reflog" (or (magit-current-branch) "HEAD")))
(defun magit-reflog-head ()
  "Where HEAD has been: the way back from nearly anything."
  (%magit-verb "show" "reflog" "HEAD"))
(defun magit-reflog-other ()
  "Where another branch has been."
  (magit-read-branch "Reflog of: " (lambda (b) (%magit-verb "show" "reflog" b))))

(defun magit-show-refs ()
  "Every branch and tag, with how far each is from its upstream."
  (%magit-verb "show" "refs"))
(defun magit-cherry ()
  "The commits here that another branch has no equal of, and those it has."
  (magit-read-rev "Cherry head: "
    (lambda (head)
      (magit-read-rev (format nil "Commits of ~a that are not in: " head)
        (lambda (up) (%magit-verb "show" "cherry" up head))
        (magit-upstream)))
    (or (magit-branch-at-point) (magit-current-branch))))

;;; ---------------------------------------------------------------------------
;;; B: bisect

(define-transient magit-bisect "Bisect"
  ("Arguments" :when "!bisect"
   ("- n" "Check nothing out" "--no-checkout")
   ("- p" "First parents only" "--first-parent"))
  ("Look for the commit that broke it" :when "!bisect"
   ("B" "Start" magit-bisect-start)
   ("s" "Start with a command that tells" magit-bisect-run))
  ("This commit is" :when "bisect"
   ("B" "bad" magit-bisect-bad)
   ("g" "good" magit-bisect-good)
   ("k" "not to be told: skip it" magit-bisect-skip))
  ("Or" :when "bisect"
   ("s" "let a command tell" magit-bisect-run)
   ("r" "stop, and go back" magit-bisect-reset)
   ("b" "" magit-bisect-bad)))

(defun %magit-read-bisect (k)
  "Ask for a bad and a good commit, and call K with the arguments to start with."
  (let ((args (transient-args 'magit-bisect)))
    (magit-read-rev "Bad revision: "
      (lambda (bad)
        (magit-read-rev "Good revision: "
          (lambda (good) (funcall k (list "bisect" "start" args (typed bad) (typed good))))
          (first (magit-git-lines "describe" "--tags" "--abbrev=0"))))
      (or (magit-current-branch) "HEAD"))))
(defun magit-bisect-start ()
  "Look for the commit that broke something, between a good one and a bad one."
  (%magit-read-bisect #'magit-run))
(defun magit-bisect-bad () "What is wrong is here already." (magit-run '("bisect" "bad")))
(defun magit-bisect-good () "It still works here." (magit-run '("bisect" "good")))
(defun magit-bisect-skip () "Nobody can tell at this commit." (magit-run '("bisect" "skip")))
(defun magit-bisect-reset ()
  "Stop looking and go back to the branch this began on."
  (magit-run '("bisect" "reset")))
(defun magit-bisect-run ()
  "Let a command tell: it ends with 0 at a good commit."
  (flet ((ask (before)
           (magit-read "Command that succeeds at a good commit: "
             (lambda (command)
               (magit-run-all (append before (list (list "bisect" "run" "sh" "-c" command))))))))
    (if (magit-git "bisect" "log") (ask nil) (%magit-read-bisect (lambda (start) (ask (list start)))))))

;;; ---------------------------------------------------------------------------
;;; Z: worktrees

(define-transient magit-worktree "Worktree"
  ("Create"
   ("b" "worktree" magit-worktree-checkout)
   ("c" "branch and worktree" magit-worktree-branch))
  ("Worktree"
   ("g" "Visit" magit-worktree-status)
   ("m" "Move" magit-worktree-move)
   ("k" "Delete" magit-worktree-delete)))

(defun %magit-worktrees ()
  "The directories of the working trees, this one's first."
  (loop for line in (magit-git-lines "worktree" "list" "--porcelain")
        when (and (> (length line) 9) (string= "worktree " line :end2 9)) collect (subseq line 9)))

(defun %magit-read-worktree-place (name k)
  "Ask where a working tree for NAME goes: beside this one unless you say."
  (let* ((root (string-right-trim "/" (magit-root)))
         (beside (format nil "~a-~a" root (substitute #\- #\/ name))))
    (magit-read (format nil "Directory for it (~a): " beside)
      (lambda (dir)
        (let ((dir (string-trim " " dir)))
          (funcall k (if (string= dir "") beside (%expand-home dir)))))
      t)))
(defun magit-worktree-checkout ()
  "Check a branch or a commit out in a directory of its own."
  (magit-read-other-branch "In a new worktree, checkout: "
    (lambda (rev)
      (%magit-read-worktree-place rev
        (lambda (dir) (magit-run (list "worktree" "add" (typed dir) (typed rev)) :then (list "status" dir)))))))
(defun magit-worktree-branch ()
  "Make a branch, checked out in a directory of its own."
  (%magit-read-new-branch "In a new worktree, a branch"
    (lambda (name start)
      (%magit-read-worktree-place name
        (lambda (dir) (magit-run (list "worktree" "add" "-b" (typed name) (typed dir) (typed start))
                                 :then (list "status" dir)))))))
(defun magit-worktree-status ()
  "The status of another worktree."
  (%magit-pick "Worktree: " (reverse (%magit-worktrees)) (lambda (dir) (%magit-verb "status" dir))))
(defun magit-worktree-move ()
  "Move a worktree to another directory."
  (%magit-pick "Move worktree: " (rest (%magit-worktrees))
    (lambda (dir) (magit-read (format nil "Move ~a to: " dir)
                    (lambda (to) (magit-run (list "worktree" "move" (typed dir) (typed (%expand-home to)))))))))
(defun magit-worktree-delete ()
  "Delete a worktree. It asks, and git refuses one with changes in it."
  (%magit-pick "Delete worktree: " (rest (%magit-worktrees))
    (lambda (dir) (magit-run (list "worktree" "remove" (typed dir))
                             :ask (format nil "Delete the worktree ~a?" dir)))))

;;; ---------------------------------------------------------------------------
;;; M o O: remotes, submodules, subtrees

(define-transient magit-remote "Remote"
  (:value "-f")
  ("Arguments"
   ("- f" "Fetch after adding" "-f"))
  ("Remotes"
   ("a" "Add" magit-remote-add)
   ("r" "Rename" magit-remote-rename)
   ("k" "Remove" magit-remote-remove)
   ("u" "Set its URL" magit-remote-set-url))
  ("Do"
   ("p" "Prune branches that are gone" magit-remote-prune)
   ("b" "Learn its default branch" magit-remote-set-head)
   ("z" "Fetch the history a shallow clone left out" magit-remote-unshallow)))

(defun %magit-pick-remote (label k)
  (%magit-pick label (magit-remotes) k (magit-at-point "remote")))
(defun magit-remote-add ()
  "Add a remote."
  (let ((args (transient-args 'magit-remote)))
    (magit-read "Remote name: "
      (lambda (name) (magit-read (format nil "URL of ~a: " name)
                       (lambda (url) (magit-run (list "remote" "add" args (typed name) (typed url)))))))))
(defun magit-remote-rename ()
  "Call a remote something else."
  (%magit-pick-remote "Rename remote: "
    (lambda (old) (magit-read (format nil "Rename ~a to: " old)
                    (lambda (new) (magit-run (list "remote" "rename" (typed old) (typed new))))))))
(defun magit-remote-remove ()
  "Forget a remote and its branches here. It asks."
  (%magit-pick-remote "Remove remote: "
    (lambda (name) (magit-run (list "remote" "remove" (typed name))
                              :ask (format nil "Remove the remote ~a and its branches here?" name)))))
(defun magit-remote-set-url ()
  "Say where a remote is."
  (%magit-pick-remote "Set URL of: "
    (lambda (name) (magit-read (format nil "URL of ~a (now ~a): " name (magit-git "remote" "get-url" name))
                     (lambda (url) (magit-run (list "remote" "set-url" (typed name) (typed url))))))))
(defun magit-remote-prune ()
  "Drop the branches a remote no longer has."
  (%magit-pick-remote "Prune: " (lambda (name) (magit-run (list "remote" "prune" (typed name))))))
(defun magit-remote-set-head ()
  "Ask a remote which its default branch is."
  (%magit-pick-remote "Default branch of: "
    (lambda (name) (magit-run (list "remote" "set-head" (typed name) "--auto")))))
(defun magit-remote-unshallow ()
  "Fetch what a shallow clone left out."
  (magit-read-remote "Unshallow from: " (lambda (r) (magit-run (list "fetch" "--unshallow" r)))))

(define-transient magit-submodule "Submodule"
  ("Arguments"
   ("- f" "Force" "--force")
   ("- r" "Those inside them too" "--recursive")
   ("- N" "Do not fetch" "--no-fetch")
   ("- C" "Check it out" "--checkout")
   ("- R" "Rebase onto it" "--rebase")
   ("- M" "Merge it" "--merge")
   ("- U" "What the remote has now" "--remote"))
  ("Submodules"
   ("a" "Add" magit-submodule-add)
   ("r" "Register" magit-submodule-register)
   ("p" "Populate" magit-submodule-populate)
   ("u" "Update" magit-submodule-update)
   ("s" "Synchronize" magit-submodule-synchronize)
   ("d" "Unpopulate" magit-submodule-unpopulate)
   ("k" "Remove" magit-submodule-remove))
  ("All of them"
   ("l" "List" magit-submodule-list)
   ("f" "Fetch" magit-fetch-modules)))

(defun %magit-submodules ()
  (mapcar (lambda (line) (subseq line (1+ (position #\Space line :from-end t))))
          (remove-if-not (lambda (l) (find #\Space l))
                         (magit-git-lines "config" "--file" ".gitmodules" "--get-regexp" "path$"))))
(defun %magit-with-submodule (label k)
  (%magit-pick label (%magit-submodules) k (find (magit-file-at-point) (%magit-submodules) :test #'equal)))
(defun %magit-some (args &rest names)
  "Those of ARGS that the command at hand takes."
  (remove-if-not (lambda (a) (member a names :test #'string=)) args))
(defun magit-submodule-add ()
  "Add another repository inside this one."
  (let ((args (%magit-some (transient-args 'magit-submodule) "--force")))
    (magit-read "Add submodule, URL: "
      (lambda (url)
        (let ((name (%project-repo-name url)))
          (magit-read (format nil "Path for it (~a): " name)
            (lambda (path)
              (magit-run (list "submodule" "add" args (typed url)
                               (typed (if (string= path "") name path)))))
            t))))))
(defun magit-submodule-register ()
  "Tell this clone where a submodule comes from."
  (%magit-with-submodule "Register: " (lambda (m) (magit-run (list "submodule" "init" "--" m)))))
(defun magit-submodule-populate ()
  "Fetch and check out a submodule for the first time."
  (let ((args (%magit-some (transient-args 'magit-submodule) "--recursive")))
    (%magit-with-submodule "Populate: "
      (lambda (m) (magit-run (list "submodule" "update" "--init" args "--" m))))))
(defun magit-submodule-update ()
  "Check out the commit this repository wants of every submodule."
  (magit-run (list "submodule" "update" (transient-args 'magit-submodule))))
(defun magit-submodule-synchronize ()
  "Take the URLs from .gitmodules."
  (magit-run (list "submodule" "sync" (%magit-some (transient-args 'magit-submodule) "--recursive"))))
(defun magit-submodule-unpopulate ()
  "Empty a submodule's directory."
  (let ((args (%magit-some (transient-args 'magit-submodule) "--force")))
    (%magit-with-submodule "Unpopulate: "
      (lambda (m) (magit-run (list "submodule" "deinit" args "--" m)
                             :ask (format nil "Empty the submodule ~a?" m))))))
(defun magit-submodule-remove ()
  "Take a submodule out of this repository. It asks."
  (let ((args (%magit-some (transient-args 'magit-submodule) "--force")))
    (%magit-with-submodule "Remove submodule: "
      (lambda (m) (magit-run-all (list (list "submodule" "deinit" args "--" m) (list "rm" args "--" m))
                                 :ask (format nil "Remove the submodule ~a?" m))))))
(defun magit-submodule-list ()
  "Every submodule and the commit it is at, on the page of commands run."
  (magit-run '("submodule" "status") :quiet t :then '("show" "process")))

(define-transient magit-subtree "Subtree"
  ("Arguments"
   ("- P" "Directory" "--prefix=")
   ("- s" "Squash its history" "--squash")
   ("- m" "Message" "--message="))
  ("Import"
   ("a" "Add" magit-subtree-add)
   ("m" "Merge" magit-subtree-merge)
   ("f" "Pull" magit-subtree-pull))
  ("Export"
   ("p" "Push" magit-subtree-push)
   ("s" "Split" magit-subtree-split)))

(defun %magit-subtree (verb label &key remote)
  "Run `git subtree VERB', which will not go without a directory."
  (let ((args (transient-args 'magit-subtree)))
    (flet ((go-on (args)
             (if remote
                 (magit-read (format nil "~a, repository: " label)
                   (lambda (url) (magit-read (format nil "~a, branch there: " label)
                                   (lambda (ref) (magit-run (list "subtree" verb args (typed url) (typed ref)))))))
                 (magit-read-rev (format nil "~a: " label)
                   (lambda (rev) (magit-run (list "subtree" verb args (typed rev))))))))
      (if (transient-value args "--prefix=")
          (go-on args)
          (magit-read "Directory of the subtree: "
                      (lambda (dir) (go-on (cons (format nil "--prefix=~a" (string-right-trim "/" dir)) args)))))))
  nil)
(defun magit-subtree-add () "Bring another repository in as a directory." (%magit-subtree "add" "Add subtree" :remote t))
(defun magit-subtree-merge () "Merge a commit into a subtree." (%magit-subtree "merge" "Merge into subtree"))
(defun magit-subtree-pull () "Pull into a subtree." (%magit-subtree "pull" "Pull subtree" :remote t))
(defun magit-subtree-push () "Push a subtree's own history out." (%magit-subtree "push" "Push subtree" :remote t))
(defun magit-subtree-split () "Make a subtree's own history." (%magit-subtree "split" "Split subtree from"))

;;; ---------------------------------------------------------------------------
;;; w W: patches

(define-transient magit-am "Apply patches"
  ("Arguments" :when "!am"
   ("- 3" "Fall back on a three-way merge" "--3way")
   ("- c" "Remove what is above a scissors line" "--scissors")
   ("- k" "Leave the subject as it is" "--keep")
   ("- b" "Ignore changes in spaces" "--ignore-space-change")
   ("- d" "Date of commit: the author's" "--committer-date-is-author-date")
   ("- s" "Add a Signed-off-by line" "--signoff"))
  ("Apply" :when "!am"
   ("w" "Patches, as commits" magit-am-apply-patches)
   ("m" "A maildir, as commits" magit-am-apply-maildir)
   ("a" "A plain patch, to the files" magit-patch-apply))
  ("The patches in progress" :when "am"
   ("w" "Continue" magit-am-continue)
   ("s" "Skip this patch" magit-am-skip)
   ("a" "Abort" magit-am-abort)))

(defun %magit-read-path (label k)
  "Ask for a path on this disk, from the root of the repository."
  (magit-read label (lambda (path) (funcall k (typed (%expand-home (string-trim " " path)))))))
(defun magit-am-apply-patches ()
  "Commit the patches in a file, as `git format-patch' writes them."
  (let ((args (transient-args 'magit-am)))
    (%magit-read-path "Apply patch file: " (lambda (path) (magit-run (list "am" args "--" path))))))
(defun magit-am-apply-maildir ()
  "Commit the patches in a maildir."
  (magit-am-apply-patches))
(defun magit-am-continue () "Go on, once the conflict is staged." (magit-run '("am" "--continue")))
(defun magit-am-skip () "Leave this patch out." (magit-run '("am" "--skip")))
(defun magit-am-abort () "Give the patches up. It asks." (magit-run '("am" "--abort")))
(defun magit-patch-apply ()
  "Make the changes in a patch file here."
  (%magit-read-path "Apply plain patch: " (lambda (path) (magit-run (list "apply" "--" path)))))

(define-transient magit-patch "Create patches"
  ("Arguments"
   ("- o" "Directory for them" "--output-directory=")
   ("- v" "Which version of them" "--reroll-count=")
   ("- l" "With a cover letter" "--cover-letter")
   ("- s" "Add a Signed-off-by line" "--signoff")
   ("- T" "In one thread" "--thread"))
  ("Patches"
   ("c" "Create from commits" magit-patch-create)
   ("s" "Save this diff as one" magit-patch-save)
   ("w" "Apply a plain one" magit-patch-apply)
   ("r" "Request a pull" magit-request-pull)))

(defun magit-patch-create ()
  "Write commits as files to mail: the ones selected, or a range."
  (let* ((args (transient-args 'magit-patch)) (all (reverse (magit-selected "commit"))))
    (cond ((rest all)
           (magit-run (list "format-patch" args (format nil "~a^..~a" (first all) (first (last all))))))
          (all (magit-run (list "format-patch" args "-1" (first all))))
          (t (magit-read-rev "Create patches for: "
               (lambda (range) (magit-run (list "format-patch" args (typed range))))
               (let ((up (magit-upstream))) (when up (format nil "~a.." up))))))))
(defun magit-patch-save ()
  "Write the diff this page shows to a file."
  (let* ((page (magit-page)) (view (first page)) (of (third page)))
    (%magit-read-path "Save the diff as: "
      (lambda (path)
        (let ((out (format nil "--output=~a" (string-left-trim (string +record+) path))))
          (magit-run (cond ((equal view "revision") (list "show" "--format=" out of))
                           ((equal view "stash") (list "stash" "show" "-p" out of))
                           ((equal view "diff") (list "diff" out (%magit-words of)))
                           (t (list "diff" out "HEAD")))))))))
(defun magit-request-pull ()
  "Write what to send somebody who is to pull this, on the page of commands run."
  (magit-read "URL they can pull from: "
    (lambda (url)
      (magit-read-rev "Starting after: "
        (lambda (start)
          (magit-run (list "request-pull" (typed start) (typed url) (or (magit-current-branch) "HEAD"))
                     :quiet t :then '("show" "process")))
        (magit-upstream)))))

;;; ---------------------------------------------------------------------------
;;; i: ignoring

(define-transient magit-gitignore "Ignore"
  ("Ignore, for everybody"
   ("t" "in .gitignore at the top" magit-gitignore-in-topdir)
   ("s" "in .gitignore beside the file" magit-gitignore-in-subdir))
  ("Ignore, only here"
   ("p" "in .git/info/exclude" magit-gitignore-in-gitdir)
   ("g" "in every repository of yours" magit-gitignore-on-system))
  ("Do not look for changes in"
   ("w" "a file: skip it" magit-skip-worktree)
   ("W" "stop skipping it" magit-no-skip-worktree)
   ("u" "a file: assume unchanged" magit-assume-unchanged)
   ("U" "stop assuming" magit-no-assume-unchanged)))

(defun %magit-ignore-rules ()
  "What one might ignore, going by the file at the cursor."
  (let* ((file (string-right-trim "/" (or (magit-at-point "file") "")))
         (slash (position #\/ file :from-end t))
         (name (subseq file (if slash (1+ slash) 0)))
         (dot (position #\. name :from-end t)))
    (when (plusp (length file))
      (remove-duplicates
       (remove nil (list (format nil "/~a" file)
                         name
                         (when (and dot (plusp dot)) (format nil "*~a" (subseq name dot)))
                         (when slash (format nil "/~a" (subseq file 0 (1+ slash))))))
       :test #'string= :from-end t))))

(defun %magit-ignore (label path &key stage strip)
  "Ask for a rule and add it to the file PATH. STRIP is a directory its rules are
seen from."
  (if (and (> (length path) 5) (string= "/ssh:" path :end2 5))
      (message "ignoring is not done over ssh: edit the file there")
      (completing-read label (%magit-ignore-rules)
        (lambda (rule)
          (when (and rule (plusp (length rule)))
            (let ((rule (if (and strip (> (length rule) (length strip)) (string= strip rule :end2 (length strip)))
                            (subseq rule (1- (length strip)))
                            rule))
                  (old (when (probe-file path)
                         (with-open-file (in path :external-format :utf-8)
                           (loop for line = (read-line in nil) while line collect line)))))
              (ensure-directories-exist path)
              (with-open-file (out path :direction :output :if-exists :supersede :external-format :utf-8)
                (format out "~{~a~%~}~a~%" old rule))
              (message (format nil "ignored: ~a" rule))
              (if stage (magit-run (list "add" "--" stage) :quiet t) (magit "refresh-all")))))))
  nil)
(defun magit-gitignore-in-topdir ()
  "Ignore something in the .gitignore at the top of the repository."
  (%magit-ignore "Ignore: " (format nil "~a.gitignore" (magit-root)) :stage ".gitignore"))
(defun magit-gitignore-in-subdir ()
  "Ignore something in a .gitignore beside the file at the cursor."
  (let* ((file (or (magit-at-point "file") ""))
         (dir (subseq file 0 (let ((s (position #\/ (string-right-trim "/" file) :from-end t))) (if s (1+ s) 0)))))
    (%magit-ignore "Ignore: " (format nil "~a~a.gitignore" (magit-root) dir)
                   :stage (format nil "~a.gitignore" dir) :strip (format nil "/~a" dir))))
(defun magit-gitignore-in-gitdir ()
  "Ignore something here without telling anybody."
  (let ((path (magit-git "rev-parse" "--git-path" "info/exclude")))
    (%magit-ignore "Ignore, only here: "
                   (if (char= (char path 0) #\/) path (format nil "~a~a" (magit-root) path)))))
(defun magit-gitignore-on-system ()
  "Ignore something in every repository of yours."
  (%magit-ignore "Ignore everywhere: "
                 (%expand-home (or (magit-config "core.excludesFile") "~/.config/git/ignore"))))

(defun %magit-update-index (label flag &optional files)
  (flet ((run (file) (magit-run (list "update-index" flag "--" file))))
    (if files (%magit-pick label files #'run) (magit-read-file label #'run))))
(defun %magit-index-files (letters)
  "The files whose letter in `git ls-files -v' is one of LETTERS."
  (loop for line in (magit-git-lines "ls-files" "-v")
        when (find (char line 0) letters) collect (subseq line 2)))
(defun magit-skip-worktree ()
  "Do not show changes to a file, or commit them."
  (%magit-update-index "Skip: " "--skip-worktree"))
(defun magit-no-skip-worktree ()
  "Show changes to a skipped file again."
  (%magit-update-index "Stop skipping: " "--no-skip-worktree" (%magit-index-files "S")))
(defun magit-assume-unchanged ()
  "Do not look whether a file has changed."
  (%magit-update-index "Assume unchanged: " "--assume-unchanged"))
(defun magit-no-assume-unchanged ()
  "Look at such a file again."
  (%magit-update-index "Stop assuming unchanged: " "--no-assume-unchanged" (%magit-index-files "abcdefghijklmnopqrstuvwxyz")))

;;; ---------------------------------------------------------------------------
;;; e: conflicts

(define-transient magit-conflicts "Conflict"
  ("Take, whole"
   ("o" "our side" magit-checkout-ours)
   ("t" "their side" magit-checkout-theirs)
   ("m" "both, with the marks again" magit-checkout-merge))
  ("Or"
   ("v" "edit the file" magit-visit-worktree)
   ("s" "it is resolved: stage it" magit-stage)))

(defun %magit-side (side)
  "Take SIDE of the files selected, or of the one at the cursor, and stage them."
  (let ((files (or (magit-selected "file") (let ((f (magit-file-at-point))) (when f (list f))))))
    (if files
        (magit-run-all (remove nil (list (list "checkout" side "--" files)
                                         (unless (string= side "--merge") (list "add" "--" files)))))
        (message "no file here"))))
(defun magit-checkout-ours ()
  "Resolve the conflicts in this file with our side of all of them. It asks."
  (%magit-side "--ours"))
(defun magit-checkout-theirs ()
  "Resolve the conflicts in this file with their side of all of them. It asks."
  (%magit-side "--theirs"))
(defun magit-checkout-merge ()
  "Put the conflict marks back into this file. It asks."
  (%magit-side "--merge"))

;;; ---------------------------------------------------------------------------
;;; ! C I >: anything, clones, new repositories, sparse checkouts

(defun %magit-words (text)
  "TEXT cut into words at its spaces, with quotes and backslashes as in a shell
and nothing else a shell does."
  (let ((words nil) (word nil) (quote nil) (escaped nil))
    (flet ((add (c) (push c word)) (end () (when word (push (coerce (nreverse (remove nil word)) 'string) words)) (setf word nil)))
      (loop for c across text
            do (cond (escaped (add c) (setf escaped nil))
                     ((and (char= c #\\) (not (eql quote #\'))) (setf escaped t))
                     (quote (if (char= c quote) (setf quote nil) (add c)))
                     ((find c "'\"") (setf quote c) (unless word (setf word (list nil))))
                     ((char= c #\Space) (end))
                     (t (add c))))
      (end))
    (nreverse words)))

(define-transient magit-run-command "Run"
  ("Run git"
   ("!" "at the top of the repository" magit-git-command)
   ("p" "where this file is" magit-git-command-here))
  ("Or"
   ("k" "stop what is running" magit-kill)
   ("$" "see what has run" magit-process)))

(defun %magit-git-command (label &rest options)
  (magit-read label
    (lambda (line)
      (let ((words (%magit-words line)))
        (when (equal (first words) "git") (pop words))
        (when words (apply #'magit-run words options)))))
  nil)
(defun magit-git-command ()
  "Run a git command you type, at the top of the repository. No shell reads it."
  (%magit-git-command "git "))
(defun magit-git-command-here ()
  "Run a git command you type, in the directory of this file."
  (let ((file (buffer-file-name)))
    (if file
        (%magit-git-command "git " :in (%directory-of file))
        (magit-git-command))))

(define-transient magit-clone "Clone"
  ("Arguments"
   ("- B" "One branch only" "--single-branch")
   ("- n" "Check nothing out" "--no-checkout")
   ("- S" "Submodules too" "--recurse-submodules")
   ("- b" "Which branch" "--branch="))
  ("Clone"
   ("C" "everything" magit-clone-regular)
   ("s" "shallow: the last commit" magit-clone-shallow)
   ("b" "bare" magit-clone-bare)
   ("m" "mirror" magit-clone-mirror)))
(defun %magit-clone (&rest how)
  (let ((args (transient-args 'magit-clone)))
    (magit-read "Clone: "
      (lambda (url)
        (let ((place (format nil "~~/~a" (%project-repo-name url))))
          (magit-read (format nil "Into (~a): " place)
            (lambda (dir)
              (let ((dir (%expand-home (if (string= dir "") place (string-trim " " dir)))))
                (magit-run (list "clone" how args "--" (typed url) (typed dir))
                           :in (%expand-home "~/") :then (list "status" dir))))
            t))))))
(defun magit-clone-regular () "Clone a repository and show its status." (%magit-clone))
(defun magit-clone-shallow () "Clone only the last commit." (%magit-clone "--depth=1"))
(defun magit-clone-bare () "Clone without a working tree." (%magit-clone "--bare"))
(defun magit-clone-mirror () "Clone every ref, to keep a copy of." (%magit-clone "--mirror"))

(defun magit-init ()
  "Make a repository."
  (magit-read "Make a repository in: "
    (lambda (dir)
      (let ((dir (%expand-home (string-trim " " dir))))
        (ensure-directories-exist (format nil "~a/" (string-right-trim "/" dir)))
        (magit-run (list "init") :in dir :then (list "status" dir))))))

(define-transient magit-sparse-checkout "Sparse checkout"
  ("Sparse checkout"
   ("e" "Turn it on" magit-sparse-checkout-enable)
   ("s" "Set the directories" magit-sparse-checkout-set)
   ("a" "Add directories" magit-sparse-checkout-add)
   ("r" "Apply it again" magit-sparse-checkout-reapply)
   ("d" "Turn it off" magit-sparse-checkout-disable)))
(defun magit-sparse-checkout-enable () "Have only some directories here." (magit-run '("sparse-checkout" "init" "--cone")))
(defun magit-sparse-checkout-disable () "Have every directory here." (magit-run '("sparse-checkout" "disable")))
(defun magit-sparse-checkout-reapply () "Remove again what a merge brought." (magit-run '("sparse-checkout" "reapply")))
(defun %magit-sparse (verb)
  (magit-read "Directories: "
              (lambda (dirs) (magit-run (list "sparse-checkout" verb (mapcar #'typed (%magit-words dirs)))))))
(defun magit-sparse-checkout-set () "Say which directories to have here." (%magit-sparse "set"))
(defun magit-sparse-checkout-add () "Have some more directories here." (%magit-sparse "add"))

;;; ---------------------------------------------------------------------------
;;; The thing at the cursor, for the keys of the page

(defun magit-delete-thing ()
  "Delete the branch, tag, stash, remote or running command at the cursor. What
`x' does where there is no change to discard."
  (let ((kind (first (first (magit-sections)))))
    (cond ((magit-selected "branch") (magit-branch-delete))
          ((magit-selected "tag") (magit-tag-delete))
          ((magit-selected "stash") (magit-stash-drop))
          ((magit-at-point "remote") (magit-remote-remove))
          ((magit-at-point "process") (magit "kill"))
          ((magit-at-point "commit") (magit-rebase-remove-commit))
          (t (message (format nil "nothing to discard~@[ about a ~a~]" kind))))))
(defun magit-apply-thing ()
  "Apply the stash or the commits at the cursor. What `a' does on them."
  (cond ((magit-at-point "stash") (magit-stash-apply))
        ((magit-selected "commit") (magit-cherry-apply))
        (t (message "nothing to apply"))))

(defun magit-untrack ()
  "Stop git from tracking the files selected or at the cursor. They stay."
  (let ((files (magit-selected "file")))
    (if files
        (magit-run (list "rm" "--cached" "-r" "--" files))
        (magit-read-file "Untrack: " (lambda (f) (magit-run (list "rm" "--cached" "-r" "--" f)))))))
(defun magit-file-rename ()
  "Rename a file, here and for git."
  (magit-read-file "Rename: "
    (lambda (old) (magit-read (format nil "Rename ~a to: " old)
                    (lambda (new) (magit-run (list "mv" "--" old (string-trim " " new))))))))

;;; ---------------------------------------------------------------------------
;;; Files, from any buffer
;;;
;;; `SPC g' everywhere: the file this is, or the one at the cursor in a page.

(define-transient magit-file-dispatch "This file"
  ("Changes"
   ("s" "Stage" magit-file-stage)
   ("u" "Unstage" magit-file-unstage)
   ("c" "Commit" magit-commit)
   ("d" "Diff" magit-diff-buffer-file))
  ("History"
   ("l" "Log" magit-log-buffer-file)
   ("b" "Blame" magit-blame)
   ("v" "Visit an old version" magit-find-file)
   ("p" "Version before" magit-blob-previous)
   ("n" "Version after" magit-blob-next))
  ("The file itself"
   ("R" "Rename" magit-file-rename)
   ("K" "Untrack" magit-untrack-file)
   ("D" "Delete" magit-file-delete)
   ("C" "Take from a commit" magit-file-checkout)))

(defun %magit-this-file (k)
  "Call K with the file this is, or say that there is none."
  (let ((file (magit-file-at-point)))
    (if file (funcall k file) (message "no file here"))
    nil))
(defun magit-file-stage ()
  "Stage every change to this file."
  (%magit-this-file (lambda (f) (magit-run (list "add" "--" f)))))
(defun magit-file-unstage ()
  "Unstage every change to this file."
  (%magit-this-file (lambda (f) (magit-run (list "reset" "-q" "--" f)))))
(defun magit-file-delete ()
  "Delete this file, here and for git. It asks."
  (%magit-this-file (lambda (f) (magit-run (list "rm" "--" f) :ask (format nil "Delete ~a?" f)))))
(defun magit-untrack-file ()
  "Stop git from tracking this file. It stays."
  (%magit-this-file (lambda (f) (magit-run (list "rm" "--cached" "--" f)))))
(defun magit-diff-buffer-file ()
  "What has changed in this file since the last commit."
  (%magit-this-file (lambda (f) (%magit-verb "show" "diff" '("HEAD") nil (list f)))))
(defun magit-log-buffer-file ()
  "The commits that changed this file, through its renames."
  (%magit-this-file (lambda (f) (%magit-verb "show" "log" '("--follow" "-n256") '("HEAD") (list f)))))
(defun magit-blame ()
  "Who wrote each line of this file, and in which commit. `b' goes on to what was
there before a commit, RET shows it, `q' comes back to the line."
  (let* ((page (magit-page)) (blob (equal (first page) "blob")))
    (%magit-this-file
     (lambda (f)
       (%magit-verb "show" "blame" (if blob (subseq (third page) 0 (position #\: (third page))) "")
                    f (line-number))))))
(defun magit-find-file ()
  "This file, or another, as it was in a commit."
  (let ((line (line-number)))
    (magit-read-rev "Version from: "
      (lambda (rev)
        (magit-read-file (format nil "File in ~a: " rev)
          (lambda (f) (%magit-verb "blob" rev f line)))))))

(defun %magit-blob-step (olderp)
  "The version of this file before or after the one shown."
  (let* ((page (magit-page)) (blob (when (equal (first page) "blob") (third page)))
         (file (magit-file-at-point)) (line (line-number)))
    (when file
      (let* ((all (magit-git-lines "log" "--follow" "--format=%H" "--" file))
             (now (when blob (magit-git "rev-parse" (subseq blob 0 (position #\: blob)))))
             (at (when now (position (magit-git "log" "-1" "--format=%H" now "--" file) all :test #'equal)))
             (next (cond ((null now) (when olderp 0)) ((null at) nil) (olderp (1+ at)) (t (1- at)))))
        (cond ((and at (not olderp) (zerop at)) (find-file (format nil "~a~a" (magit-root) file)))
              ((and next (nth next all)) (%magit-verb "blob" (nth next all) file line))
              (t (message (if olderp "this is the first version" "this is the file itself"))))))))
(defun magit-blob-previous ()
  "The version of this file before the one shown."
  (%magit-blob-step t))
(defun magit-blob-next ()
  "The version of this file after the one shown; after the last, the file."
  (%magit-blob-step nil))

;;; ---------------------------------------------------------------------------
;;; ?: all of it, and the keys

(define-transient magit-dispatch "Magit"
  ("Commands"
   ("A" "Cherry-pick" magit-cherry-pick) ("b" "Branch" magit-branch)
   ("B" "Bisect" magit-bisect) ("c" "Commit" magit-commit)
   ("C" "Clone" magit-clone) ("d" "Diff" magit-diff)
   ("D" "Diff arguments" magit-diff-refresh) ("e" "Conflicts" magit-conflicts)
   ("f" "Fetch" magit-fetch) ("F" "Pull" magit-pull))
  (""
   ("i" "Ignore" magit-gitignore) ("I" "Init" magit-init)
   ("l" "Log" magit-log) ("L" "Log arguments" magit-log-refresh)
   ("m" "Merge" magit-merge) ("M" "Remote" magit-remote)
   ("o" "Submodule" magit-submodule) ("O" "Subtree" magit-subtree)
   ("P" "Push" magit-push) ("r" "Rebase" magit-rebase))
  (""
   ("t" "Tag" magit-tag) ("T" "Note" magit-notes)
   ("V" "Revert" magit-revert) ("w" "Apply patches" magit-am)
   ("W" "Create patches" magit-patch) ("X" "Reset" magit-reset)
   ("Y" "Cherry" magit-cherry) ("z" "Stash" magit-stash)
   ("Z" "Worktree" magit-worktree) ("!" "Run git" magit-run-command))
  ("Changes"
   ("s" "Stage" magit-stage) ("u" "Unstage" magit-unstage)
   ("S" "Stage all" magit-stage-all) ("U" "Unstage all" magit-unstage-all)
   ("x" "Discard" magit-discard) ("a" "Apply" magit-apply)
   ("-" "Reverse" magit-reverse) ("K" "Untrack" magit-untrack)
   ("R" "Rename" magit-file-rename) (">" "Sparse checkout" magit-sparse-checkout))
  ("Page"
   ("<tab>" "Toggle section" magit-toggle) ("<ret>" "Visit" magit-visit)
   ("g r" "Refresh" magit-refresh) ("y r" "Branches and tags" magit-show-refs)
   ("y s" "Copy this" magit-copy-section-value) ("y b" "Copy the hash" magit-copy-buffer-revision)
   ("$" "Commands run" magit-process) ("H" "Help" magit-help)))

(dolist (row '(("A" "magit-cherry-pick" "Cherry-pick") ("b" "magit-branch" "Branch")
               ("B" "magit-bisect" "Bisect") ("c" "magit-commit" "Commit")
               ("C" "magit-clone" "Clone") ("d" "magit-diff" "Diff")
               ("D" "magit-diff-refresh" "Diff arguments") ("e" "magit-conflicts" "Conflicts")
               ("E" "magit-conflicts" "Conflicts") ("f" "magit-fetch" "Fetch")
               ("F" "magit-pull" "Pull") ("i" "magit-gitignore" "Ignore")
               ("I" "magit-init" "Init") ("l" "magit-log" "Log")
               ("L" "magit-log-refresh" "Log arguments") ("m" "magit-merge" "Merge")
               ("M" "magit-remote" "Remote") ("o" "magit-submodule" "Submodule")
               ("O" "magit-subtree" "Subtree") ("P" "magit-push" "Push")
               ("r" "magit-rebase" "Rebase") ("R" "magit-file-rename" "Rename")
               ("t" "magit-tag" "Tag") ("T" "magit-notes" "Notes")
               ("V" "magit-revert" "Revert") ("_" "magit-revert" "Revert")
               ("w" "magit-am" "Apply patches") ("W" "magit-patch" "Create patches")
               ("X" "magit-reset" "Reset") ("Y" "magit-cherry" "Cherry")
               ("z" "magit-stash" "Stash") ("Z" "magit-worktree" "Worktree")
               ("%" "magit-worktree" "Worktree") ("!" "magit-run-command" "Run git")
               ("|" "magit-git-command" "Run git") (">" "magit-sparse-checkout" "Sparse checkout")
               ("?" "magit-dispatch" "Help") ("h" "magit-dispatch" "Help")))
  (%magit-key (first row) (second row) (third row)))
;;; ...and with a selection up, on what is selected.
(%magit-mode-key "A" "magit-cherry-pick")
(%magit-mode-key "_" "magit-revert")

(define-leader "SPC g g" "magit-status")
(define-leader "SPC g s" "magit-status")
(define-leader "SPC g c" "magit-commit")
(define-leader "SPC g f" "magit-file-dispatch")
(define-leader "SPC g l" "magit-log-buffer-file")
(define-leader "SPC g L" "magit-log")
(define-leader "SPC g d" "magit-diff-buffer-file")
(define-leader "SPC g B" "magit-blame")
(define-leader "SPC g v" "magit-find-file")
(define-leader "SPC g S" "magit-file-stage")
(define-leader "SPC g U" "magit-file-unstage")
(define-leader "SPC g P" "magit-push")
(define-leader "SPC g F" "magit-pull")
(define-leader "SPC g ?" "magit-dispatch")
(when (fboundp 'which-key-describe)
  (loop for (command label)
          in '(("magit-status" "Status") ("magit-file-dispatch" "This file")
               ("magit-log-buffer-file" "Log of this file") ("magit-diff-buffer-file" "Diff of this file")
               ("magit-blame" "Blame this file") ("magit-find-file" "Old version")
               ("magit-file-stage" "Stage this file") ("magit-file-unstage" "Unstage this file"))
        do (which-key-describe command label)))
