;;;; LeetCode in the editor — the problem on a page beside your code.
;;;;
;;;; `SPC L L' lists every problem on the server at `*leetcode-url*'; RET opens
;;;; one as an ordinary source file with its statement typeset beside it. `C-c
;;;; C-c' runs the examples and `C-c C-s' submits: the page turns into the result
;;;; while you go on typing, and the line that raised is marked in the gutter.
;;;; Clicking "Open in editor" on the site opens the problem here. `SPC L t' takes
;;;; you through one of the server's tracks — C and C++, Linux, JAX — in its order.
;;;;
;;;; Three things, and the split between them is the design:
;;;;
;;;; - `leetcode-mode' is a *minor* mode on the solution file. The file stays an
;;;;   ordinary `.py', `.c' or `.cpp' in its own mode, so its highlighting, its
;;;;   language server and everything else keep working; this only adds keys.
;;;; - `leetcode-page-mode' is the page: one buffer, `*leetcode*', showing the
;;;;   problem, the last result, the earlier ones or a solution. It is a scene
;;;;   (`gui.lisp'), filled by buffer id, so an answer that takes ten seconds to
;;;;   arrive never moves your cursor.
;;;; - `runtime/leetcode_bridge.py' is the child that speaks HTTP, over
;;;;   `rpc.lisp'. The token lives in a file only it and you can read, and the
;;;;   rules about where it may be sent are there.
;;;;
;;;; A solution file says which problem it answers in its first lines
;;;; (`# leetcode: two-sum', or `//' in C), so renaming or moving it loses nothing
;;;; and there is no table here to keep in step with the disk.

(in-package :zemacs)

(defparameter *leetcode-url* "https://leetcode.abhichavali.com"
  "The LeetCode server: https, or http on this machine. It must speak version 1
of the editor protocol, which it describes at /protocol.")

(defparameter *leetcode-directory* "~/leetcode/"
  "Where solution files are kept, one per problem. Made when first needed.")

(defparameter *leetcode-token-file* "~/.zemacs.d/leetcode-token"
  "Where the server's token is kept once you have signed in, readable only by you.")

(defparameter *leetcode-python* "python3"
  "The Python that runs `leetcode_bridge.py'; any 3.8+, standard library only.")

(defparameter *leetcode-listen* t
  "When true, \"Open in editor\" on the site opens the problem here, from the
moment the editor starts. NIL waits for `leetcode-listen' to switch it on.")

;;; DEFVAR for what the session knows, so reloading a config does not forget the
;;; problem you are in the middle of.

(defvar *lc-bridge* nil "The connection to the child, or NIL.")
(defvar *lc-problems* (make-hash-table :test #'equal)
  "Slug -> the problem as the server sent it.")
(defvar *lc-results* (make-hash-table :test #'equal)
  "Slug -> the last result, or :TEST / :SUBMIT while one is on its way.")
(defvar *lc-history* nil "The earlier results the page lists.")
(defvar *lc-solution* nil "The server's solution the page shows.")
(defvar *lc-inputs* (make-hash-table :test #'equal)
  "Slug -> the input last typed at `leetcode-test-input'.")
(defvar *lc-code* nil "The solution being worked on, as (BUFFER-ID SLUG).")
(defvar *lc-arriving* nil
  "The slug of a file on its way to the screen, whose page goes up when it lands.")
(defvar *lc-page* nil "The page's buffer id.")
(defvar *lc-page-slug* nil "The problem the page is about.")
(defvar *lc-page-view* :problem
  "What it shows: :PROBLEM, :RESULT, :HISTORY, :SOLUTION, :INTERVIEW.")
(defvar *lc-answers* nil
  "Which interview questions of the page's problem show their answers, by number.")
(defvar *lc-marks* (make-hash-table)
  "Buffer id -> (OVERLAY WANTED): the error mark there is and the (LINE TEXT)
there should be. Two halves because a line is found in the live buffer, and the
result may land while you are looking at another.")

(defparameter *lc-page-buffer* "*leetcode*")

;;; ---------------------------------------------------------------------------
;;; The child

(defun %lc-notify (conn method params)
  (declare (ignore conn))
  (when (string= method "leetcode/open") (%lc-open (jget params "problem"))))

(defun %lc-gone (conn report)
  (declare (ignore conn))
  (setf *lc-bridge* nil)
  (maphash (lambda (slug r) (when (keywordp r) (remhash slug *lc-results*))) *lc-results*)
  (%lc-draw)
  (message (format nil "leetcode: the connection stopped — ~a" report)))

(defun %lc-call (method params on-ok &optional on-fail)
  "Ask the child METHOD; ON-OK gets the result. A failure is said in the status
line after ON-FAIL has been called with its text.

A missing or refused token is the one failure with something to do about it: you
are signed in and then the same call is made again, so the first `SPC L L'
of all ends in the list and not in an error."
  (let* ((old (rpc-live-p *lc-bridge*))
         (conn (if old
                   *lc-bridge*
                   (setf *lc-bridge*
                         (rpc-start *leetcode-python*
                                    :args (list (namestring (runtime-file "leetcode_bridge.py")))
                                    :name "leetcode"
                                    :on-notify #'%lc-notify
                                    :on-exit #'%lc-gone)))))
    (cond
      ((null conn)
       (when on-fail (funcall on-fail "no connection"))
       (message (format nil "leetcode: cannot run ~a" *leetcode-python*)))
      (t
       (rpc-request conn method
                    (append (jobj "url" *leetcode-url*
                                  "token_file" (%expand-home *leetcode-token-file*)
                                  "folder" (%expand-home *leetcode-directory*))
                            params)
                    (lambda (result error)
                      (let ((text (jget error "message")))
                        (cond ((null error) (funcall on-ok result))
                              (t (when on-fail (funcall on-fail text))
                                 (if (eql (jget error "code") -32001)
                                     (%lc-sign-in (lambda ()
                                                    (%lc-call method params on-ok on-fail)))
                                     (message (format nil "leetcode: ~a" text))))))))
       ;; Whatever started the child, a click on the site should reach it.
       (when (and (not old) *leetcode-listen* (string/= method "listen")) (%lc-listen))))))

(defun %lc-sign-in (then)
  "Sign in from the browser and then call THEN: a page of the server's opens, and
clicking Connect on it is all there is to do. The page and its code are shown here
too, for a machine with no browser and so that you can tell the page is yours."
  (%lc-call "sign_in" nil
            (lambda (r)
              (browse-url (jget r "url"))
              (notice-show (format nil "Click Connect in your browser. The code is ~a.~%~%~a~%~%~
                                        SPC L q stops waiting."
                                   (jget r "code") (jget r "url"))
                           "Sign in to LeetCode")
              (%lc-call "wait_for_sign_in" nil
                        (lambda (ok)
                          (when ok
                            (notice-hide)
                            (message "leetcode: connected")
                            (when *leetcode-listen* (%lc-listen))
                            (when then (funcall then))))
                        (lambda (why) (declare (ignore why)) (notice-hide))))))

(defun %lc-listen ()
  "Tell the child to listen, or not, as `*leetcode-listen*' says. Without a token
there is nothing to listen with and nothing to say about it."
  (when (or (probe-file (%expand-home *leetcode-token-file*)) (ext:getenv "LC_TOKEN"))
    (%lc-call "listen" (jobj "on" (if *leetcode-listen* t :false)) (lambda (r) r))))

(defun %lc-start ()
  "Listen from startup. On `*em-changed-functions*', which runs once the first
frame is up and the config has therefore been read, and again on every zoom —
when the child is there and there is nothing to do."
  (when (and *leetcode-listen* (not (rpc-live-p *lc-bridge*))) (%lc-listen)))

(add-hook '*em-changed-functions* '%lc-start)

(defun leetcode-connect ()
  "Sign in to your LeetCode server: click Connect on the page that opens. Any
LeetCode command does this by itself when it needs to, so this is for signing in
again. The token is kept in `*leetcode-token-file*', readable only by you."
  (%lc-sign-in nil)
  nil)

(defun leetcode-cancel ()
  "Stop waiting for the click that signs you in to your LeetCode server."
  (notice-hide)
  (when (rpc-live-p *lc-bridge*)
    (%lc-call "cancel_sign_in" nil (lambda (r) (declare (ignore r))
                                     (message "leetcode: not signing in"))))
  nil)

(defun leetcode-listen ()
  "Switch \"Open in editor\" on the site on or off, for this session."
  (setf *leetcode-listen* (not *leetcode-listen*))
  (%lc-listen)
  (message (if *leetcode-listen*
               "leetcode: Open in editor on the site opens here"
               "leetcode: not listening to the site"))
  nil)

;;; ---------------------------------------------------------------------------
;;; Which problem a buffer answers

(defun %lc-slug (text)
  "The problem TEXT is a solution to, or NIL: the first of its first five lines
matching ^\\W*leetcode:\\s*([a-z0-9-]+)."
  (loop for line in (split-string text #\Newline)
        repeat 5
        for at = (search "leetcode:" line)
        when (and at (notany (lambda (c) (or (alphanumericp c) (char= c #\_)))
                             (subseq line 0 at)))
          do (let* ((from (position-if-not (lambda (c) (member c '(#\Space #\Tab)))
                                           line :start (+ at 9)))
                    (end (and from
                              (or (position-if-not
                                   (lambda (c) (or (char<= #\a c #\z) (char<= #\0 c #\9)
                                                   (char= c #\-)))
                                   line :start from)
                                  (length line)))))
               (when (and from (< from end))
                 (return (subseq line from end))))))

(defun %lc-here ()
  "(BUFFER-ID SLUG) for the live buffer if it is a solution, remembered as the one
the page's own keys act on."
  (let ((slug (%lc-slug (buffer-substring 0 (min 1000 (point-max)))))
        (id (first (%query "buffer-text-info" 0 0))))
    (when (and slug id) (setf *lc-code* (list id slug)))))

(defun %lc-slug-here ()
  "The problem a command is about: the live solution's, or else the page's."
  (or (second (%lc-here)) *lc-page-slug*
      (progn (message "leetcode: no problem open — SPC L L picks one") nil)))

;;; ---------------------------------------------------------------------------
;;; The page
;;;
;;; Drawn from the variables above and swapped in whole, like every scene.
;;; Everything on it that came from the server goes through `run', which makes it
;;; a string: nothing on this page is ever read as Lisp.

(defun %lc-lines (text &rest style)
  "TEXT as one monospaced paragraph per line, which is what keeps its columns."
  (apply #'block
         (mapcar (lambda (line)
                   (text (apply #'run (if (string= line "") " " line) :family :mono style)))
                 (split-string (string-right-trim '(#\Newline #\Space) text) #\Newline))))

(defun %lc-prose (line)
  "LINE as runs, with what it has between backquotes set as code."
  (loop for part in (split-string line #\`)
        for code = nil then (not code)
        unless (string= part "")
          collect (if code (run part :family :mono :face "code") (run part))))

(defparameter *lc-labels* '("Input:" "Output:" "Explanation:" "Follow-up:" "Follow up:" "Note:")
  "What starts a line of a statement in bold.")

(defun %lc-statement-line (line)
  "One line of a statement. It arrives as plain text, so this goes by how
LeetCode writes them: `Example 1:' is a heading, `Input: ...' is a label and
then code, an indented line is a drawing, and the rest is prose."
  (let ((label (find-if (lambda (l) (eql (search l line) 0)) *lc-labels*)))
    (cond
      ((and (< (length line) 24) (char= (char line (1- (length line))) #\:)
            (upper-case-p (char line 0)))
       (text (run line :bold t :face "heading-3")))
      (label
       (let ((rest (subseq line (length label))))
         (if (member label '("Input:" "Output:") :test #'string=)
             (text (run label :bold t) (run rest :family :mono))
             (apply #'text (run label :bold t) (%lc-prose rest)))))
      ((char= (char line 0) #\Space) (%lc-lines line))
      (t (apply #'text (%lc-prose line))))))

(defun %lc-statement (problem)
  "The statement's paragraphs. A blank line ends one, and lines that touch — the
constraints, an example's input and output — stay together."
  (let ((out nil) (lines nil))
    (flet ((end ()
             (when lines
               (push (apply #'block :gap (%org-frozen-px 2) (nreverse lines)) out)
               (setf lines nil))))
      (dolist (line (split-string (or (jget problem "statement") "") #\Newline))
        (let ((line (string-right-trim '(#\Space #\Return #\Tab) line)))
          (if (string= line "") (end) (push (%lc-statement-line line) lines))))
      (end))
    (nreverse out)))

(defun %lc-inline (text)
  "TEXT, a paragraph of Markdown, as runs: `code', **bold**, *emphasis* and
[links](address). A link is its words and not a click: the address is the
server's, and nothing it sends is acted on. A mark with no partner is itself."
  (let ((out nil) (from 0) (i 0) (n (length text)))
    (flet ((plain (end) (when (< from end) (push (run (subseq text from end)) out)))
           (closed (mark at)
             ;; Where MARK closes what opened just before AT; not around a space,
             ;; which is what tells `a * b' from *emphasis*.
             (and (< at n) (char/= (char text at) #\Space)
                  (let ((end (search mark text :start2 (1+ at))))
                    (and end (char/= (char text (1- end)) #\Space) end)))))
      (loop while (< i n)
            do (let* ((c (char text i))
                      (bold (eql (search "**" text :start2 i) i))
                      (end (case c
                             (#\` (position #\` text :start (1+ i)))
                             (#\* (if bold (closed "**" (+ i 2)) (closed "*" (1+ i))))
                             (#\[ (let ((mid (search "](" text :start2 i)))
                                    (and mid (position #\) text :start mid) mid))))))
                 (cond
                   ((null end) (incf i (if bold 2 1)))
                   (t
                    (plain i)
                    (push (case c
                            (#\` (run (subseq text (1+ i) end) :family :mono :face "code"))
                            (#\* (if bold
                                     (run (subseq text (+ i 2) end) :bold t)
                                     (run (subseq text (1+ i) end) :italic t)))
                            (t (run (subseq text (1+ i) end))))
                          out)
                    (setf i (cond ((char= c #\[) (1+ (position #\) text :start end)))
                                  (bold (+ end 2))
                                  (t (1+ end)))
                          from i)))))
      (plain n))
    (nreverse out)))

(defun %lc-item (line)
  "(MARKER TEXT) when LINE is an item of a Markdown list, or NIL."
  (let* ((at (or (position #\Space line :test #'char/=) 0))
         (gap (position #\Space line :start at))
         (mark (and gap (subseq line at gap))))
    (when (and mark (string/= mark "")
               (or (member mark '("-" "*" "+") :test #'string=)
                   (and (find (char mark (1- (length mark))) ".)") (> (length mark) 1)
                        (every #'digit-char-p (subseq mark 0 (1- (length mark)))))))
      (list (if (digit-char-p (char mark 0)) mark "•") (subseq line (1+ gap))))))

(defun %lc-markdown (markdown)
  "MARKDOWN as nodes: headings, paragraphs, lists, fenced code and tables, which is
what a track's statements and answers are written in. A table keeps its columns by
being set as it was typed."
  (let ((out nil) (lines nil) (marker nil) (fence nil) (code nil) (table nil))
    (flet ((end ()
             (when lines
               (let ((para (apply #'text (%lc-inline (format nil "~{~a~^ ~}" (nreverse lines))))))
                 (push (if marker
                           ;; Two boxes in a row, so that a long item wraps under
                           ;; its own words and not under its marker.
                           (block :dir :row :gap (%org-frozen-px 6) :width (pct 100)
                                  (text (run marker :face "comment"))
                                  (block :width (pct 94) para))
                           para)
                       out)))
             (when table (push (%lc-panel (%lc-lines (format nil "~{~a~^~%~}" (nreverse table)))) out))
             (setf lines nil marker nil table nil))
           (listing ()
             (push (%lc-listing (format nil "~{~a~^~%~}" (nreverse code)) fence) out)
             (setf fence nil code nil)))
      (dolist (raw (split-string markdown #\Newline))
        (let* ((line (string-right-trim '(#\Space #\Return #\Tab) raw))
               (words (string-left-trim " " line))
               (item (and (not fence) (%lc-item line))))
          (cond
            ((eql (search "```" words) 0)
             (if fence (listing) (progn (end) (setf fence (string-trim " `" words)))))
            (fence (push line code))
            ((string= words "") (end))
            ((and (char= (char words 0) #\#) (find #\Space words))
             (end)
             (push (text (run (string-trim "# " words) :size 120 :bold t :face "heading-3")) out))
            ((char= (char words 0) #\|) (unless table (end)) (push words table))
            (item (end) (setf marker (first item) lines (list (second item))))
            (t (when table (end)) (push words lines)))))
      ;; A fence nobody closed is still code.
      (if fence (listing) (end)))
    (nreverse out)))

(defparameter *lc-statuses*
  '(("accepted" "Accepted" "git-added") ("wrong_answer" "Wrong answer" "error")
    ("different" "Different answer" "warning") ("error" "Error" "error")
    ("time_limit" "Time limit exceeded" "error"))
  "What the judge can say, in words, and the face of each.")

(defun %lc-status (result)
  "(WORDS FACE) for RESULT's status; the status itself for one from a newer server."
  (let ((status (or (jget result "status") "?")))
    (or (cdr (assoc status *lc-statuses* :test #'string=)) (list status "warning"))))

(defun %lc-numbers (result)
  (format nil "~a of ~a cases~@[ · ~a ms~]" (or (jget result "passed") 0)
          (or (jget result "total") 0) (jget result "runtime_ms")))

(defun %lc-panel (&rest nodes)
  (apply #'block :width (pct 100) :pad (%org-frozen-px 10) :gap (%org-frozen-px 4)
         :background *org-frozen-code-face* nodes))

(defun %lc-field (name value face)
  "NAME over VALUE, or nothing at all when the case has no such thing."
  (when (and value (string/= value ""))
    (list (text (run name :face "comment")) (%lc-lines value :face face))))

(defun %lc-case (c)
  (let ((ok (jget c "ok")))
    (apply #'%lc-panel
           (text (run (format nil "Case ~a" (1+ (or (jget c "index") 0))) :bold t)
                 (run (if ok "  ✓" "  ✗") :bold t :face (if ok "git-added" "error")))
           (append (%lc-field "Input" (jget c "input") nil)
                   (%lc-field "Your answer" (jget c "actual") (if ok nil "error"))
                   (%lc-field "Expected" (jget c "expected") (if ok nil "git-added"))
                   (%lc-field "Printed" (jget c "stdout") nil)
                   (%lc-field "Error" (jget c "error") "error")))))

(defun %lc-listing (code &optional (language (or (jget (gethash *lc-page-slug* *lc-problems*)
                                                      "language")
                                                "python3")))
  "CODE as a panel, coloured the way `org-frozen.lisp' colours a source block. In
the LANGUAGE of the page's problem, unless a fence in its statement named one."
  (let* ((code (string-right-trim '(#\Newline #\Space) code))
         (spans (%org-frozen-highlight
                 (or (cdr (assoc language *org-frozen-src-languages* :test #'string-equal))
                     language)
                 code))
         (at 0))
    (%lc-panel
     (apply #'block
            (loop for line in (split-string code #\Newline)
                  for end = (+ at (length line))
                  collect (apply #'text
                                 (%org-frozen-runs (%org-frozen-code-pieces line at end spans)
                                                   '(:family :mono)))
                  do (setf at (1+ end)))))))

(defun %lc-result (result)
  (cond
    ((null result) (list (text (run "Nothing has run yet. C-c C-c tests your code on the examples."
                                    :face "comment"))))
    ((keywordp result)
     (list (text (run (if (eq result :submit) "Submitting…" "Testing…")
                      :size 150 :face "comment"))))
    (t
     (destructuring-bind (words face) (%lc-status result)
       (let* ((cases (jget result "cases"))
              ;; A failure inside a case is told there, beside its input.
              (err (and (notany (lambda (c) (jget c "error")) cases) (jget result "error"))))
         (append
          (list (text (run words :size 150 :bold t :face face))
                (text (run (%lc-numbers result) :face "comment")))
          (when (equal (jget result "status") "different")
            (list (text (run "This problem accepts more than one answer, so yours may be right. Compare the two."))))
          (when err (list (%lc-panel (%lc-lines err :face "error"))))
          (mapcar #'%lc-case cases)
          ;; An earlier result carries the code it was about.
          (when (jget result "code") (list (%lc-listing (jget result "code"))))))))))

(defun %lc-history-row (r)
  (destructuring-bind (words face) (%lc-status r)
    (let ((id (jget r "id")) (at (or (jget r "created_at") "")))
      (block :width (pct 100) :tag (lambda () (%lc-show-submission id))
             (text (run words :bold t :face face)
                   (run (format nil "   ~a · ~a · ~a" (jget r "kind") (%lc-numbers r)
                                ;; 2026-12-22T18:04:05Z, to the minute.
                                (substitute #\Space #\T (subseq at 0 (min 16 (length at)))))
                        :face "comment"))))))

(defun %lc-button (words keys command)
  (block :pad (%org-frozen-px 5) :background *org-frozen-code-face* :tag command
         (text (run words :bold t :face "link") (run (format nil "  ~a" keys) :face "comment"))))

(defun %lc-tab (words view command)
  (block :tag command
         (text (if (eq view *lc-page-view*)
                   (run words :bold t :face "link")
                   (run words :face "comment")))))

(defun %lc-track-lines (problem)
  "Where PROBLEM is in its track, what it adds and what it builds on; none for a
problem that is in no track."
  (when (jget problem "track")
    (cons (text (run (format nil "~a ~a" (jget problem "track") (jget problem "step")) :bold t)
                (run (format nil "   ~a" (jget problem "concept"))))
          (when (jget problem "builds_on")
            (list (apply #'text (run "Builds on" :face "comment")
                         (loop for slug in (jget problem "builds_on")
                               collect (run "  ")
                               collect (let ((slug slug))
                                         (run slug :face "link"
                                                   :tag (lambda () (%lc-open slug)))))))))))

(defun %lc-interview (problem)
  "The questions an interviewer asks about PROBLEM, each answer hidden until asked for."
  (or (loop for item in (jget problem "interview")
            for n from 0
            collect (let ((n n))
                      (apply #'%lc-panel :tag (lambda () (%lc-answer n))
                             (apply #'text (run (format nil "~a. " (1+ n)) :bold t)
                                    (%lc-inline (or (jget item "q") "")))
                             (if (member n *lc-answers*)
                                 (%lc-markdown (or (jget item "a") ""))
                                 (list (text (run "Click for the answer, or v for the next one"
                                                  :face "comment")))))))
      (list (text (run "Only the problems of a track have interview questions." :face "comment")))))

(defun %lc-answer (n)
  "Show the answer to interview question N, or hide it again."
  (setf *lc-answers* (if (member n *lc-answers*) (remove n *lc-answers*) (cons n *lc-answers*)))
  (%lc-draw))

(defun %lc-page (problem)
  (let ((difficulty (or (jget problem "difficulty") "")))
    (apply #'block :width (pct 100) :pad (%org-frozen-px *org-frozen-page-pad*)
           :gap (%org-frozen-px *org-frozen-gap*)
           (text (run (format nil "~a. ~a" (jget problem "id") (jget problem "title"))
                      :size 150 :bold t :face "heading-1"))
           (text (run difficulty :bold t
                      :face (cond ((string= difficulty "Easy") "git-added")
                                  ((string= difficulty "Hard") "error")
                                  (t "warning")))
                 (run (format nil "~:[~;   ✓ solved~]~{~a~^ · ~}" (jget problem "solved")
                              (let ((tags (jget problem "tags")))
                                (when tags (cons (format nil "   ~a" (first tags)) (rest tags)))))
                      :face "comment"))
           (append
            (%lc-track-lines problem)
            (list
             (block :dir :row :gap (%org-frozen-px 6)
                    (%lc-button "Test" "C-c C-c" 'leetcode-test)
                    (%lc-button "Submit" "C-c C-s" 'leetcode-submit))
             ;; A row of its own: a row does not wrap, and half a window is narrow.
             (apply #'block :dir :row :gap (%org-frozen-px 12)
                    (%lc-tab "Problem" :problem 'leetcode-problem)
                    (%lc-tab "Result" :result 'leetcode-result)
                    (%lc-tab "History" :history 'leetcode-history)
                    (%lc-tab "Solution" :solution 'leetcode-solution)
                    (when (jget problem "interview")
                      (list (%lc-tab "Interview" :interview 'leetcode-interview))))
             (rect :width (pct 100) :height 1 :fill "divider"))
            (ecase *lc-page-view*
              ;; LeetCode's own statements are plain text, where a `*' is a `*'.
              (:problem (if (jget problem "track")
                            (%lc-markdown (or (jget problem "statement") ""))
                            (%lc-statement problem)))
              (:result (%lc-result (gethash *lc-page-slug* *lc-results*)))
              (:history (or (mapcar #'%lc-history-row *lc-history*)
                            (list (text (run "Nothing submitted or tested yet." :face "comment")))))
              (:solution (list (%lc-listing (or *lc-solution* ""))))
              (:interview (%lc-interview problem)))))))

(defun %lc-draw (&optional top)
  "Put the page up as things stand. TOP starts it at its beginning."
  (let ((problem (gethash *lc-page-slug* *lc-problems*)))
    (when (and problem *lc-page*)
      (scene-set-in *lc-page* (%lc-page problem) top))))

(define-derived-mode leetcode-page-mode nil)

(defun %lc-page-window ()
  "The id of a window showing the page, or NIL."
  (first (find *lc-page-buffer* (window-list) :key #'second :test #'string=)))

(defun %lc-show (slug view)
  "Turn the page to VIEW of SLUG, opening it to the right of the code if it is not
on screen. The window you are in keeps the focus.

The problem is fetched first when this session has not seen it, which is a file
opened by hand or restored by `load-new-build'."
  (cond
    ((null (gethash slug *lc-problems*))
     (%lc-call "read_problem" (jobj "problem" slug)
               (lambda (problem)
                 (setf (gethash slug *lc-problems*) problem)
                 (%lc-show slug view))))
    (t
     ;; A window but no id is a page `load-new-build' brought back as an empty
     ;; buffer: the same window will do.
     (let ((here (window-id)) (there (%lc-page-window)))
       (unless (and there *lc-page*)
         (if there (select-window there) (split-window-right))
         (create-buffer *lc-page-buffer*)
         ;; Down before its id is asked for: a buffer showing a page is read-only
         ;; and does not answer.
         (scene-set)
         (setf *lc-page* (first (%query "buffer-text-info" 0 0)))
         (leetcode-page-mode)
         (select-window here)))
     (unless (equal slug *lc-page-slug*) (setf *lc-answers* nil))
     (let ((new (not (and (equal slug *lc-page-slug*) (eq view *lc-page-view*)))))
       (setf *lc-page-slug* slug *lc-page-view* view)
       (%lc-draw new))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Opening a problem

(defun %lc-opened (answer)
  "Show the file ANSWER names and, once it is on screen, its page."
  (let* ((problem (jget answer "problem"))
         (slug (jget problem "slug")))
    (setf (gethash slug *lc-problems*) problem
          *lc-arriving* slug)
    ;; From the page, the file goes in the window beside it and not over it.
    (when (string= (buffer-name) *lc-page-buffer*)
      (let ((other (find *lc-page-buffer* (window-list) :key #'second :test #'string/=)))
        (when other (select-window (first other)))))
    (find-file (jget answer "path"))
    ;; `find-file' lands a frame later and the hooks below see it, except when
    ;; the file is the one already here and nothing changes at all.
    (%lc-arrived)))

(defun %lc-open (problem)
  (%lc-call "open_problem" (jobj "problem" problem) #'%lc-opened))

(defun %lc-arrived ()
  "A buffer came on screen. If it is a solution, the page follows it: opened when
this is the file a command asked for, turned to it when it is up already."
  (let ((slug (second (%lc-here))))
    (when slug
      (%lc-sync-mark)
      (cond ((equal slug *lc-arriving*)
             (setf *lc-arriving* nil)
             (%lc-show slug :problem))
            ((and (%lc-page-window) (not (equal slug *lc-page-slug*)))
             (%lc-show slug :problem))))
    slug))

(define-minor-mode leetcode-mode
  "Solving a LeetCode problem: `C-c C-c' tests, `C-c C-s' submits, `SPC m' has the
rest and `SPC m ?' the help. On by itself in a Python, C or C++ file whose first
lines say `leetcode: NAME'.")

(defun %lc-code-hook ()
  (when (%lc-arrived) (enable-minor-mode 'leetcode-mode)))

(add-hook '*python-mode-functions* '%lc-code-hook)
(add-hook '*c-mode-functions* '%lc-code-hook) ; `cpp-mode' runs it too
(add-hook '*buffer-switch-functions* '%lc-switched)

(defun %lc-switched ()
  "`%lc-arrived' for a switch, in the languages there are problems in: it reads the
buffer's head, which no other buffer should pay for."
  (when (member (major-mode) '("python-mode" "c-mode" "cpp-mode") :test #'string=)
    (%lc-arrived)))

(defun leetcode ()
  "Pick a LeetCode problem and open it. Type words from the title, a number, a
difficulty, a topic, or a track: `cpp', `linux' or `jax'."
  (%lc-call "problems" nil
            (lambda (r)
              (completing-read "LeetCode: " nil
                               (lambda (pick)
                                 (when (and pick (string/= pick ""))
                                   ;; A row starts with its number and has columns.
                                   ;; What was typed comes back when nothing matched,
                                   ;; and the server says if it names nothing either.
                                   (let ((n (parse-integer pick :junk-allowed t)))
                                     (%lc-open (if (and n (or (search "  " pick)
                                                              (every #'digit-char-p pick)))
                                                   n
                                                   pick))))))
              ;; The rows go over as the one string they arrived as, and not as
              ;; `completing-read''s list, which would take 2,800 of them apart
              ;; here to join them again.
              (%do "prompt-items" (jget r "rows") 0 0)))
  nil)

(defun leetcode-random ()
  "Open a LeetCode problem you have not solved, chosen by the server."
  (%lc-call "random_problem" nil #'%lc-opened)
  nil)

(defun %lc-next (track)
  "Open the first problem of TRACK that is not solved."
  (%lc-call "next_problem" (jobj "track" track)
            (lambda (answer)
              (cond ((null answer) (message (format nil "leetcode: ~a is all solved" track)))
                    ;; Opening what is already here would look like a dead key.
                    ((equal (jget answer "problem" "slug") (second (%lc-here)))
                     (message "leetcode: this one is next — submit it to go on"))
                    (t (%lc-opened answer))))))

(defun leetcode-track ()
  "Pick a track — C and C++, Linux internals, JAX — and open its first problem you
have not solved. Each problem of a track adds one idea to those before it."
  (%lc-call "tracks" nil
            (lambda (tracks)
              (if (null tracks)
                  (message "leetcode: this server has no tracks")
                  (completing-read "Track: " (mapcar (lambda (track) (jget track "title")) tracks)
                                   (lambda (pick)
                                     (let ((track (find pick tracks :test #'equal
                                                        :key (lambda (track) (jget track "title")))))
                                       (when track (%lc-next (jget track "track")))))))))
  nil)

(defun leetcode-next ()
  "Open the next problem of this track: the first one you have not solved. From a
problem that is in no track, pick one."
  (let ((track (jget (gethash (or (second (%lc-here)) *lc-page-slug*) *lc-problems*) "track")))
    (if track (%lc-next track) (leetcode-track)))
  nil)

;;; ---------------------------------------------------------------------------
;;; Running

(defun %lc-sync-mark ()
  "Make the live buffer's error mark the one its last result asked for."
  (let ((mark (gethash (first *lc-code*) *lc-marks*)))
    (when mark
      (when (first mark) (ignore-errors (delete-overlay (first mark))))
      (setf (first mark) nil)
      (when (second mark)
        (destructuring-bind (line why) (second mark)
          (when (<= 1 line (line-count))
            (let* ((beg (line-start line))
                   (end (max (line-end line) (min (1+ beg) (point-max))))
                   (ov (and (> end beg) (make-overlay beg end))))
              (when ov
                (overlay-put ov 'gutter "●")
                (overlay-put ov 'face "error")
                (overlay-put ov 'help-echo why)
                (setf (first mark) ov)))))))))

(defun %lc-mark (id result)
  "Ask for RESULT's line to be marked in buffer ID, or for no mark."
  (let ((line (jget result "line"))
        (mark (or (gethash id *lc-marks*) (setf (gethash id *lc-marks*) (list nil nil)))))
    (setf (second mark)
          (and (integerp line)
               (list line (string-trim '(#\Newline #\Space)
                                       (or (jget result "error") "raised here")))))
    (when (eql id (first (%lc-here))) (%lc-sync-mark))))

(defun %lc-run (kind &optional input)
  "Send the solution, unsaved changes and all, and show what comes back."
  (%lc-here)
  (let* ((id (first *lc-code*))
         (code (and id (%query-string "buffer-text" id 0)))
         (slug (and code (%lc-slug code))))
    (cond
      ((null code) (message "leetcode: no solution open — SPC L L picks a problem"))
      ((null slug)
       (message "leetcode: the first lines do not say which problem this is — # leetcode: two-sum"))
      ((keywordp (gethash slug *lc-results*)) (message "leetcode: still running"))
      (t
       (let ((before (gethash slug *lc-results*)))
         (setf (gethash slug *lc-results*) kind)
         (%lc-show slug :result)
         (%lc-call "run"
                   (append (jobj "problem" slug "kind" (string-downcase kind) "code" code)
                           (when input (jobj "inputs" (list input))))
                   (lambda (result) (%lc-finished id slug result))
                   (lambda (why)
                     (declare (ignore why))
                     (setf (gethash slug *lc-results*) before)
                     (%lc-draw)))))))
  nil)

(defun %lc-finished (id slug result)
  (setf (gethash slug *lc-results*) result)
  (when (and (equal (jget result "kind") "submit") (equal (jget result "status") "accepted"))
    (let ((solved (assoc "solved" (gethash slug *lc-problems*) :test #'string=)))
      (when solved (setf (cdr solved) t))))
  (when (equal slug *lc-page-slug*) (%lc-draw))
  (%lc-mark id result)
  (message (format nil "~a — ~a~@[, line ~a~]" (first (%lc-status result))
                   (%lc-numbers result) (jget result "line"))))

(defun leetcode-test ()
  "Run your solution on the problem's examples, unsaved changes included."
  (%lc-run :test))

(defun leetcode-submit ()
  "Run your solution on every case the problem has, unsaved changes included."
  (%lc-run :submit))

(defun leetcode-test-input ()
  "Run your solution on an input you type, starting from the last one or the first
example. The expected answer comes from the server's own solution."
  (let ((slug (%lc-slug-here)))
    (when slug
      (read-string "Input: "
                   (lambda (input)
                     (when (and input (string/= input ""))
                       (setf (gethash slug *lc-inputs*) input)
                       (%lc-run :test input))))
      (%do "prompt-text"
           (or (gethash slug *lc-inputs*)
               (substitute #\Space #\Newline
                           (or (jget (first (jget (gethash slug *lc-problems*) "examples"))
                                     "input")
                               "")))
           0 0)))
  nil)

;;; ---------------------------------------------------------------------------
;;; Turning the page

(defun leetcode-problem ()
  "Show this solution's problem beside it."
  (let ((slug (%lc-slug-here))) (when slug (%lc-show slug :problem))))

(defun leetcode-result ()
  "Show this solution's last result beside it."
  (let ((slug (%lc-slug-here))) (when slug (%lc-show slug :result))))

(defun leetcode-history ()
  "List this problem's earlier results. A click opens one, with its code."
  (let ((slug (%lc-slug-here)))
    (when slug
      (%lc-call "history" (jobj "problem" slug)
                (lambda (r)
                  (setf *lc-history* (jget r "items"))
                  (%lc-show slug :history)
                  (%lc-draw t)))))
  nil)

(defun %lc-show-submission (id)
  "Turn the page to an earlier result. It takes the last one's place there, and
the next run takes its."
  (let ((slug *lc-page-slug*))
    (%lc-call "submission" (jobj "id" id)
              (lambda (r)
                (setf (gethash slug *lc-results*) r)
                (%lc-show slug :result)))))

(defun leetcode-solution ()
  "Show a working solution to this problem, after asking whether you mean it."
  (let ((slug (%lc-slug-here)))
    (when slug
      (completing-read "Show the solution? " '("no" "yes")
                       (lambda (answer)
                         (when (equal answer "yes")
                           (%lc-call "solution" (jobj "problem" slug)
                                     (lambda (r)
                                       (setf *lc-solution* (jget r "code"))
                                       (%lc-show slug :solution)
                                       (%lc-draw t))))))))
  nil)

(defun leetcode-interview ()
  "Show what interviewers ask about this problem, with the answers hidden. Again
shows the next answer; a click shows or hides any one."
  (let ((slug (%lc-slug-here)))
    (when slug
      (if (and (equal slug *lc-page-slug*) (eq *lc-page-view* :interview) (%lc-page-window))
          (let ((n (loop for n below (length (jget (gethash slug *lc-problems*) "interview"))
                         unless (member n *lc-answers*) return n)))
            (when n (%lc-answer n)))
          (%lc-show slug :interview))))
  nil)

(defun leetcode-browse ()
  "Open this problem on the site."
  (let ((slug (%lc-slug-here)))
    ;; Built from the address you configured, and not from the one the server
    ;; sent, which `open' would act on whatever it was.
    (when slug (browse-url (format nil "~a/p/~a" (string-right-trim "/" *leetcode-url*) slug))))
  nil)

(defun leetcode-copy ()
  "Copy the problem's statement."
  (let ((statement (jget (gethash (%lc-slug-here) *lc-problems*) "statement")))
    (when statement
      (%do "set-register" statement 0 0)
      (message "leetcode: statement copied")))
  nil)

(defun leetcode-quit-page ()
  "Close the page. `SPC m p' in the solution brings it back."
  (if (rest (window-list)) (delete-window) (kill-buffer *lc-page-buffer*))
  nil)

(defun leetcode-help ()
  "How to use LeetCode in the editor. It takes the page's place, since three
columns are too narrow to read; `SPC m p' brings the page back."
  (let ((page (%lc-page-window)))
    (help "LeetCode problems")
    (when page
      (let ((here (window-id)))
        (select-window page)
        (delete-window)
        (select-window here))))
  nil)

;;; ---------------------------------------------------------------------------
;;; Keys

(loop for (keys command) on
      '("SPC L L" "leetcode"        "SPC L r" "leetcode-random"
        "SPC L t" "leetcode-track"
        "SPC L c" "leetcode-connect" "SPC L q" "leetcode-cancel"
        "SPC L o" "leetcode-listen"
        "SPC L ?" "leetcode-help")
      by #'cddr
      do (define-leader keys command))

;;; The same letters in the code, behind `SPC m', and bare on the page.
(loop for (key command) on
      '("t" "leetcode-test"    "s" "leetcode-submit"   "i" "leetcode-test-input"
        "p" "leetcode-problem" "r" "leetcode-result"   "h" "leetcode-history"
        "a" "leetcode-solution" "o" "leetcode-browse"  "y" "leetcode-copy"
        "n" "leetcode-next"    "v" "leetcode-interview"
        "?" "leetcode-help")
      by #'cddr
      do (define-key "leetcode-mode" (format nil "SPC m ~a" key) command)
         (define-mode-key 'leetcode-page-mode key command)
         (define-mode-key 'leetcode-page-mode (format nil "SPC m ~a" key) command))

(dolist (mode '("leetcode-mode" "leetcode-page-mode"))
  (define-key mode "C-c C-c" "leetcode-test")
  (define-key mode "C-c C-s" "leetcode-submit"))

(loop for (keys command) on
      '("j" "org-frozen-scroll-down"           "k" "org-frozen-scroll-up"
        "<down>" "org-frozen-scroll-down"      "<up>" "org-frozen-scroll-up"
        "C-d" "org-frozen-scroll-down-half"    "C-u" "org-frozen-scroll-up-half"
        "C-f" "org-frozen-scroll-down-window"  "C-b" "org-frozen-scroll-up-window"
        "g g" "org-frozen-top"                 "G" "org-frozen-bottom"
        "q" "leetcode-quit-page")
      by #'cddr
      do (define-mode-key 'leetcode-page-mode keys command))

(when (fboundp 'which-key-describe)
  (loop for (command label) on
        '("leetcode" "Pick a problem"        "leetcode-random" "Random unsolved"
          "leetcode-track" "Track: C++, Linux, JAX" "leetcode-next" "Next in this track"
          "leetcode-interview" "Interview questions"
          "leetcode-connect" "Sign in"       "leetcode-cancel" "Stop signing in"
          "leetcode-listen" "Open in editor on/off"
          "leetcode-help" "Help"             "leetcode-test" "Test"
          "leetcode-submit" "Submit"         "leetcode-test-input" "Test my own input"
          "leetcode-problem" "Problem"       "leetcode-result" "Result"
          "leetcode-history" "History"       "leetcode-solution" "Show a solution"
          "leetcode-browse" "Open on the site" "leetcode-copy" "Copy the statement")
        by #'cddr
        do (which-key-describe command label)))
