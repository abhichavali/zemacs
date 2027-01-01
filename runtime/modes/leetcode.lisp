;;;; LeetCode in the editor — the problem on a page beside your code.
;;;;
;;;; `SPC L L' lists every problem on the server at `*leetcode-url*'; RET opens
;;;; one as an ordinary source file with its statement on a page beside it. `C-c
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
;;;;   problem, the last result, the earlier ones or a solution. `leetcode-list-mode'
;;;;   is the list of them all. Both are scenes made of the widgets of `gui.lisp',
;;;;   filled by buffer id, so an answer that takes ten seconds to arrive never
;;;;   moves your cursor.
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
(defvar *lc-ran* (make-hash-table :test #'equal) "Slug -> the code the last result is about.")
(defvar *lc-case* nil "Which of a result's cases is shown; NIL for the first that failed.")
(defvar *lc-history* nil "The earlier results the page lists, or :LOADING.")
(defvar *lc-solution* nil
  "The server's solution to the page's problem once it has been asked for, or :LOADING.")
(defvar *lc-inputs* (make-hash-table :test #'equal)
  "Slug -> the input last typed at `leetcode-test-input'.")
(defvar *lc-code* nil "The solution being worked on, as (BUFFER-ID SLUG BUFFER-NAME).")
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

;;; The list, and what is up in its place.

(defparameter *lc-list-buffer* "*leetcode problems*")
(defvar *lc-list-page* nil "The list's buffer id.")
(defvar *lc-list-view* :problems "What that buffer shows: :PROBLEMS or :TRACKS.")
(defvar *lc-list* nil "What the child last said of the problems, without their rows.")
(defvar *lc-table* nil "The number of the table their rows are in, or NIL before there are any.")
(defvar *lc-tracks* nil "The tracks, or :LOADING.")
(defvar *lc-levels* nil "The difficulties to show; NIL for every one.")
(defvar *lc-state* nil "NIL for every problem, :TODO or :SOLVED.")
(defvar *lc-topic* nil "The topic to show, or NIL.")
(defvar *lc-only* nil "The track to show, or NIL.")
(defvar *lc-asking* nil "While a click in the browser is waited for, (CODE URL).")
(defvar *lc-trouble* nil "Why there is no list: what went wrong, or :SIGNED-OUT.")

;;; ---------------------------------------------------------------------------
;;; The child

(defun %lc-notify (conn method params)
  (declare (ignore conn))
  (when (string= method "leetcode/open") (%lc-open (jget params "problem"))))

(defun %lc-gone (conn report)
  (declare (ignore conn))
  (setf *lc-bridge* nil)
  (maphash (lambda (slug r) (when (keywordp r) (remhash slug *lc-results*))) *lc-results*)
  (setf *lc-asking* nil *lc-trouble* (format nil "The connection stopped: ~a" report))
  (when (eq *lc-tracks* :loading) (setf *lc-tracks* nil))
  ;; Nothing will come for these either, and a tab that says so is not asked for again.
  (when (eq *lc-solution* :loading) (setf *lc-solution* nil))
  (when (eq *lc-history* :loading) (setf *lc-history* nil))
  (%lc-draw)
  (%lc-list-draw)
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
too, for a machine with no browser and so that you can tell the page is yours: on
the list's page where that is up, and in a notice where it is not."
  (%lc-call "sign_in" nil
            (lambda (r)
              (browse-url (jget r "url"))
              (setf *lc-asking* (list (jget r "code") (jget r "url")))
              (if (%lc-window *lc-list-buffer*)
                  (%lc-list-draw t)
                  (notice-show (format nil "Click Connect in your browser. The code is ~a.~%~%~a~%~%~
                                            SPC L q stops waiting."
                                       (jget r "code") (jget r "url"))
                               "Sign in to LeetCode"))
              (%lc-call "wait_for_sign_in" nil
                        (lambda (ok)
                          (when ok
                            (%lc-answered nil)
                            (message "leetcode: connected")
                            (when *leetcode-listen* (%lc-listen))
                            (when then (funcall then))))
                        (lambda (why) (declare (ignore why)) (%lc-answered :signed-out))))
            ;; Nothing to sign in to, which is the trouble to show and not the first.
            #'%lc-answered))

(defun %lc-answered (trouble)
  "There is no click to wait for any more, with TROUBLE if it did not come."
  (notice-hide)
  (setf *lc-asking* nil *lc-trouble* trouble)
  (%lc-list-draw))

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
  (%lc-answered :signed-out)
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
    (when (and slug id) (setf *lc-code* (list id slug (buffer-name))))))

(defun %lc-slug-here ()
  "The problem a command is about: the live solution's, or else the page's."
  (or (second (%lc-here)) *lc-page-slug*
      (progn (message "leetcode: no problem open — SPC L L picks one") nil)))

;;; ---------------------------------------------------------------------------
;;; Pages
;;;
;;; Two of them, both made of the widgets of `gui.lisp', drawn from the variables
;;; above and swapped in whole: `*leetcode problems*', every problem there is, and
;;; `*leetcode*', one of them beside your code. Everything on them that came from the
;;; server goes through `run' or a table's rows, which are strings: nothing on these
;;; pages is ever read as Lisp.

(defun %lc-tone (difficulty)
  (cond ((equal difficulty "Easy") :good) ((equal difficulty "Hard") :bad) (t :warn)))

(defun %lc-code-run (text &rest style)
  (apply #'run text :family :mono :size 94 style))

(defun %lc-lines (text &rest style)
  "TEXT as one line of code per line of it, which is what keeps its columns."
  (apply #'block :width :fill
         (mapcar (lambda (line) (text (apply #'%lc-code-run (if (string= line "") " " line) style)))
                 (split-string (string-right-trim '(#\Newline #\Space) text) #\Newline))))

(defun %lc-raised (text)
  "TEXT with what is after a `^' raised, 10^4 and n^2, where it is a number or an n."
  (if (not (find #\^ text))
      text
      (with-output-to-string (out)
        (let ((i 0) (n (length text)))
          (flet ((up (c) (let ((at (position c "0123456789-n"))) (and at (char "⁰¹²³⁴⁵⁶⁷⁸⁹⁻ⁿ" at)))))
            (loop while (< i n)
                  do (if (and (char= (char text i) #\^) (< 0 i (1- n))
                              (or (alphanumericp (char text (1- i))) (char= (char text (1- i)) #\)))
                              (up (char text (1+ i))))
                         (loop do (incf i)
                               while (and (< i n) (up (char text i)))
                               do (write-char (up (char text i)) out))
                         (progn (write-char (char text i) out) (incf i)))))))))

(defun %lc-signs (text)
  "TEXT, the sort of line a constraint is, with its comparisons as they are printed."
  (loop for (from to) in '(("<=" "≤") (">=" "≥") ("!=" "≠"))
        do (setf text (with-output-to-string (out)
                        (loop with at = 0
                              for hit = (search from text :start2 at)
                              do (write-string text out :start at :end (or hit (length text)))
                              while hit do (write-string to out) (setf at (+ hit 2))))))
  text)

(defun %lc-prose (line)
  "LINE as runs, with what it has between backquotes set as code."
  (loop for part in (split-string (%lc-raised line) #\`)
        for code = nil then (not code)
        unless (string= part "")
          collect (if code (%lc-code-run part :ground :code) (run part))))

(defun %lc-point (&rest runs)
  "RUNS as an item of a list: under their own words and not under the dot."
  (block :dir :row :gap 10 :width :fill
         (text :leading 38 (run "•" :face "tertiary"))
         (block :width :fill (apply #'ui-text runs))))

;;; --- a statement in plain text ------------------------------------------------
;;;
;;; LeetCode's own arrive as the words of its page with nothing to mark them, so this
;;; goes by how LeetCode writes them: `Example 1:' begins an example, in which `Input:'
;;; and the rest are labels; what follows `Constraints:' is a list.

(defun %lc-after (label line)
  "What follows LABEL in LINE where it starts it, as `Input: ...' or alone on its line,
which is how a problem with a class to design has it."
  (let ((n (length label)))
    (when (eql (search label line) 0)
      (cond ((= n (length line)) "")
            ((char= (char line n) #\:) (string-left-trim " " (subseq line (1+ n))))))))

(defun %lc-part (line)
  "(KIND TITLE REST) when LINE begins another part of a statement, or NIL."
  (let ((n (length line)) (after nil))
    (cond ((zerop n) nil)
          ((and (eql (search "Example" line) 0) (< n 14) (char= (char line (1- n)) #\:))
           (list :example (subseq line 0 (1- n)) ""))
          ((%lc-after "Constraints" line) (list :constraints "Constraints" ""))
          ((setf after (or (%lc-after "Follow-up" line) (%lc-after "Follow up" line)))
           (list :follow "Follow-up" after))
          ((setf after (%lc-after "Note" line)) (list :note "Note" after))
          ((and (< n 24) (char= (char line (1- n)) #\:) (upper-case-p (char line 0))
                (notany (lambda (l) (%lc-after l line)) '("Input" "Output" "Explanation")))
           (list :prose (subseq line 0 (1- n)) "")))))

(defun %lc-parts (statement)
  "STATEMENT as a list of (KIND TITLE LINES)."
  (let ((out (list (list :prose nil nil))))
    (dolist (raw (split-string statement #\Newline))
      (let* ((line (string-right-trim '(#\Space #\Return #\Tab) raw)) (part (%lc-part line)))
        (cond (part (push (list (first part) (second part)
                                (unless (string= (third part) "") (list (third part))))
                          out))
              ;; A note is one paragraph, and what is after it is the statement again.
              ((and (string= line "") (eq (first (first out)) :note) (third (first out)))
               (push (list :prose nil nil) out))
              (t (push line (third (first out)))))))
    (loop for (kind title lines) in (nreverse out)
          for from = (member "" (reverse lines) :test #'string/=)
          when (or title from) collect (list kind title from))))

(defun %lc-unmarked (line)
  "LINE without the mark that makes it an item, or NIL when it has none. A dash is one
only with a space after it: -10^9 is a number."
  (let ((words (string-left-trim '(#\Tab #\Space) line)))
    (cond ((or (eql (search "- " words) 0) (eql (search "• " words) 0)) (string-left-trim " " (subseq words 1)))
          ((and (string/= line "") (char= (char line 0) #\Tab)) words))))

(defun %lc-paragraphs (lines)
  "LINES as paragraphs. A blank one ends a paragraph and those that touch stay together,
each on its own line; a tab or a dash makes an item, and spaces a drawing."
  (let ((out nil) (group nil))
    (dolist (line (append lines '("")))
      (if (string= line "")
          (when group
            (push (apply #'block :width :fill :gap 2 (nreverse group)) out)
            (setf group nil))
          (push (cond ((char= (char line 0) #\Space) (text (%lc-code-run line)))
                      ((%lc-unmarked line) (apply #'%lc-point (%lc-prose (%lc-unmarked line))))
                      (t (apply #'ui-text (%lc-prose line))))
                group)))
    (nreverse out)))

(defun %lc-example (title lines)
  "An example as a card: each of its labels beside what it says."
  (let ((fields nil) (prose nil))
    (dolist (line lines)
      (let* ((label (find-if (lambda (l) (%lc-after l line)) '("Input" "Output" "Explanation")))
             (rest (and label (%lc-after label line))))
        (cond (label (push (cons label (unless (string= rest "") (list rest))) fields))
              (fields (push line (rest (first fields))))
              (t (push line prose)))))
    (apply #'ui-card :pad '(14 16) :gap 8
           (ui-heading title 3)
           (append
            (when prose (%lc-paragraphs (nreverse prose)))
            (loop for (label . lines) in (reverse fields)
                  for value = (member "" (reverse (member "" lines :test #'string/=)) :test #'string/=)
                  collect (block :dir :row :gap 12 :width :fill
                                 (block :width 84 (text (run label :face "secondary")))
                                 (block :width :fill :gap 2
                                        (loop for line in value
                                              collect (if (string= label "Explanation")
                                                          (apply #'text (%lc-prose (string-trim '(#\Tab #\Space) line)))
                                                          (text (%lc-code-run (if (string= line "") " " line))))))))))))

(defun %lc-constraint (line)
  "One constraint: code where it is a comparison, and words where it is words."
  (let ((line (or (%lc-unmarked line) (string-left-trim " " line))))
    (apply #'%lc-point
           (if (and (not (find #\` line))
                    (some (lambda (sign) (search sign line)) '("<=" ">=" "==" " < " " > ")))
               (list (%lc-code-run (%lc-raised (%lc-signs line)) :ground :code))
               (%lc-prose (%lc-signs line))))))

(defun %lc-statement (statement)
  "The nodes of a STATEMENT in plain text."
  (loop for (kind title lines) in (%lc-parts statement)
        append (ecase kind
                 (:prose (append (when title (list (ui-heading title 2))) (%lc-paragraphs lines)))
                 (:example (list (%lc-example title lines)))
                 (:constraints
                  (list (ui-heading title 2)
                        (apply #'block :width :fill :gap 3
                               (loop for line in lines unless (string= line "") collect (%lc-constraint line)))))
                 ((:follow :note)
                  (list (apply #'ui-callout (if (eq kind :follow) :info :warn) title (%lc-paragraphs lines)))))))

;;; --- one in Markdown ----------------------------------------------------------------

(defun %lc-inline (text)
  "TEXT, a paragraph of Markdown, as runs: `code', **bold**, *emphasis* and
[links](address). A link is its words and not a click: the address is the
server's, and nothing it sends is acted on. A mark with no partner is itself."
  (let ((out nil) (from 0) (i 0) (n (length text)))
    (flet ((plain (end) (when (< from end) (push (run (%lc-raised (subseq text from end))) out)))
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
                            (#\` (%lc-code-run (subseq text (1+ i) end) :ground :code))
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

(defun %lc-grid (lines)
  "LINES, a Markdown table as it was typed, in columns of one width."
  (let* ((rows (loop for line in lines
                     for cells = (mapcar (lambda (c) (string-trim " " c))
                                         (split-string (string-trim "| " line) #\|))
                     ;; The line of dashes under the titles.
                     unless (every (lambda (c) (and (string/= c "") (every (lambda (x) (find x "-:")) c))) cells)
                       collect cells))
         (columns (loop for title in (first rows) collect (list :fill nil :title (remove #\` title)))))
    (ui-table columns
              (loop for cells in (rest rows)
                    collect (cons nil (loop for nil in columns
                                            for n from 0
                                            for runs = (%lc-inline (or (nth n cells) ""))
                                            collect (if runs (apply #'text runs) (rect :height 1))))))))

(defun %lc-markdown (markdown)
  "MARKDOWN as nodes: headings, paragraphs, lists, fenced code and tables, which is
what a track's statements and answers are written in."
  (let ((out nil) (items nil) (lines nil) (marker nil) (fence nil) (code nil) (table nil))
    (flet ((end ()
             (when lines
               (let ((para (apply #'ui-text (%lc-inline (format nil "~{~a~^ ~}" (nreverse lines))))))
                 (if marker
                     ;; Two boxes in a row, so that a long item wraps under
                     ;; its own words and not under its marker.
                     (push (block :dir :row :gap 10 :width :fill
                                  (text :leading 38 (run marker :face "tertiary"))
                                  (block :width :fill para))
                           items)
                     (push para out))))
             (when table (push (%lc-grid (nreverse table)) out))
             (setf lines nil marker nil table nil))
           (listed ()
             ;; The items there are, closer to each other than paragraphs are.
             (when items
               (push (apply #'block :width :fill :gap 4 (nreverse items)) out)
               (setf items nil)))
           (listing ()
             (push (ui-code (format nil "~{~a~^~%~}" (nreverse code)) :language (%lc-language fence)) out)
             (setf fence nil code nil)))
      (dolist (raw (split-string markdown #\Newline))
        (let* ((line (string-right-trim '(#\Space #\Return #\Tab) raw))
               (words (string-left-trim " " line))
               (item (and (not fence) (%lc-item line))))
          (cond
            ((eql (search "```" words) 0)
             (if fence (listing) (progn (end) (listed) (setf fence (string-trim " `" words)))))
            (fence (push line code))
            ((string= words "") (end))
            ((and (char= (char words 0) #\#) (find #\Space words))
             (end)
             (listed)
             (push (ui-heading (string-trim "# " words) 2) out))
            ((char= (char words 0) #\|) (unless table (end) (listed)) (push words table))
            (item (end) (setf marker (first item) lines (list (second item))))
            (t (when table (end))
               ;; Words that begin a paragraph, and not the rest of an item.
               (unless lines (listed))
               (push words lines)))))
      ;; A fence nobody closed is still code.
      (if fence (listing) (end))
      (listed))
    (nreverse out)))

;;; --- code ------------------------------------------------------------------------------

(defparameter *lc-languages*
  '(("python3" "python" "Python") ("python" "python" "Python") ("c" "c" "C")
    ("cpp" "cpp" "C++") ("c++" "cpp" "C++"))
  "What the server calls a language, what the highlighter does, and its name.")

(defun %lc-language (name)
  "What the highlighter calls the language NAME; the page's problem's for an empty one."
  (let ((name (if (member name '(nil "") :test #'equal)
                  (or (jget (gethash *lc-page-slug* *lc-problems*) "language") "python3")
                  name)))
    (or (second (assoc name *lc-languages* :test #'string-equal)) name)))

(defun %lc-listing (code &rest args)
  "CODE, a solution to the page's problem, as a panel with a button that copies it."
  (let ((code (string-right-trim '(#\Newline #\Space) code))
        (language (or (jget (gethash *lc-page-slug* *lc-problems*) "language") "python3")))
    (apply #'ui-code code
           :language (%lc-language language)
           :title (or (third (assoc language *lc-languages* :test #'string-equal)) language)
           :numbers t
           :actions (ui-button "Copy" :icon "copy" :kind :quiet
                               :tag (lambda ()
                                      (%do "set-register" code 0 0)
                                      (message "leetcode: solution copied")))
           args)))

(defun %lc-goto (line)
  "Go to LINE of the solution being worked on."
  (let* ((name (third *lc-code*))
         (window (first (find name (window-list) :key #'second :test #'equal))))
    (cond (window (select-window window) (goto-line line))
          (t (message "leetcode: the solution is not on screen")))
    nil))

;;; --- a result ----------------------------------------------------------------------------

(defparameter *lc-statuses*
  '(("accepted" "Accepted" :good "check") ("wrong_answer" "Wrong answer" :bad "cross")
    ("different" "Different answer" :warn "warning") ("error" "Error" :bad "bug")
    ("time_limit" "Time limit exceeded" :bad "clock"))
  "What the judge can say, in words, with the tone and the icon of each.")

(defun %lc-status (result)
  "(WORDS TONE ICON) for RESULT's status; the status itself for one from a newer server."
  (let ((status (or (jget result "status") "?")))
    (or (cdr (assoc status *lc-statuses* :test #'string=)) (list status :warn "info"))))

(defun %lc-numbers (result)
  (format nil "~a of ~a cases~@[ · ~a ms~]" (or (jget result "passed") 0)
          (or (jget result "total") 0) (jget result "runtime_ms")))

(defun %lc-marked (value other face)
  "VALUE as lines of code, with the stretch that is not as in OTHER marked in FACE."
  (let* ((n (length value))
         (from (or (mismatch value other) n))
         (to (max from (or (mismatch value other :from-end t :start1 0
                                                 :start2 (min from (length other)))
                           from)))
         (at 0))
    (apply #'block :width :fill
           (loop for line in (split-string value #\Newline)
                 for end = (+ at (length line))
                 for a = (max at (min from end)) for b = (max a (min to end))
                 collect (apply #'text
                                (or (append (when (< at a) (list (%lc-code-run (subseq value at a))))
                                            (when (< a b)
                                              (list (%lc-code-run (subseq value a b) :face face :bold t :ground :mark)))
                                            (when (< b end) (list (%lc-code-run (subseq value b end)))))
                                    (list (%lc-code-run " "))))
                 do (setf at (1+ end))))))

(defun %lc-field (name value &optional node)
  "NAME over VALUE, or nothing at all when the case has no such thing. NODE is how it is
shown where that is not as it came."
  (when (and value (string/= value ""))
    (block :width :fill :gap 5
           (ui-label name :size 88 :face "secondary")
           (block :width :fill :corners :control :background "sunken" :pad '(9 12)
                  (or node (%lc-lines value))))))

(defun %lc-trace (error line)
  "What went wrong, as it was said. What it says about LINE goes there."
  (let* ((error (string-trim '(#\Newline) (or error "")))
         (lines (split-string error #\Newline))
         (here (and (integerp line)
                    (position-if (lambda (text)
                                   (some (lambda (said) (search said text))
                                         (list (format nil "line ~d" line) (format nil ":~d:" line))))
                                 lines))))
    (ui-code error
             :title "What went wrong" :mark (and here (1+ here))
             :on-line (lambda (n) (when (eql n (and here (1+ here))) (lambda () (%lc-goto line))))
             :actions (when (integerp line)
                        (ui-button (format nil "Go to line ~d" line) :icon "arrow-right" :kind :quiet
                                   :tag (lambda () (%lc-goto line)))))))

(defun %lc-excerpt (code line)
  "The lines of CODE round LINE, which are clicks into the file."
  (let* ((lines (split-string code #\Newline))
         (from (max 1 (- line 3))) (to (min (length lines) (+ line 2))))
    (when (<= 1 line (length lines))
      (ui-code (format nil "~{~a~^~%~}" (subseq lines (1- from) to))
               :language (%lc-language nil) :numbers from :mark line
               :on-line (lambda (n) (lambda () (%lc-goto n)))))))

(defun %lc-case (c)
  "One case: what went in, what came out and what should have."
  (let ((mine (jget c "actual")) (right (jget c "expected")) (ok (jget c "ok")))
    (flet ((marked (value other face)
             (unless (or ok (null value) (null other)) (%lc-marked value other face))))
      (list (%lc-field "Input" (jget c "input"))
            (%lc-field "Your answer" mine (marked mine right "error"))
            (%lc-field "Expected" right (marked right mine "git-added"))
            (%lc-field "Printed" (jget c "stdout"))))))

(defun %lc-dots (result)
  "How many cases passed: one dot each while they can be counted, and then a bar."
  (let* ((passed (or (jget result "passed") 0)) (total (or (jget result "total") 0))
         (cases (jget result "cases")) (each (= (length cases) total))
         (tone (second (%lc-status result))))
    (if (<= 1 total 40)
        (apply #'block :dir :row :wrap t :gap 5
               (loop for n below total
                     for good = (if each (jget (nth n cases) "ok") (< n passed))
                     collect (block :width 18 :height 6 :corners :pill
                                    :background (if good "git-added" (%ui-tone (if (eq tone :good) :bad tone))))))
        (ui-progress passed total :tone (if (= passed total) :good tone)))))

(defun %lc-cases (cases)
  "CASES behind a control that says which of them passed, the first that did not being
the one that is shown."
  (let* ((n (or (and *lc-case* (< *lc-case* (length cases)) *lc-case*)
                (position-if-not (lambda (c) (jget c "ok")) cases) 0))
         (choices (loop for c in cases for i from 0
                        collect (let ((i i) (ok (jget c "ok")))
                                  (list (format nil "Case ~a" (1+ (or (jget c "index") i)))
                                        (lambda () (setf *lc-case* i) (%lc-draw))
                                        :icon (if ok "check" "cross") :tone (if ok :good :bad))))))
    (append (list (if (<= (length cases) 5)
                      (block :dir :row (ui-segments n choices))
                      (apply #'ui-chips
                             (loop for (words tag nil icon nil tone) in choices for i from 0
                                   collect (ui-chip words :icon icon :tone tone :tag tag :current (= i n))))))
            (%lc-case (nth n cases)))))

(defun %lc-waiting (slug kind)
  "The page while the judge is at work."
  (let ((examples (length (jget (gethash slug *lc-problems*) "examples"))))
    (list (block :width :fill :align :center :pad '(56 24) :gap 12
                 (text (icon "spinner" :spin t :size 180 :face "accent"))
                 (text (run (if (eq kind :submit) "Submitting" "Testing") :size 120 :bold t))
                 (text :align :center
                       (run (cond ((eq kind :submit) "Every case the problem has.")
                                  ((plusp examples) (format nil "On the ~d example~:p." examples))
                                  (t "On the examples."))
                            :face "secondary"))
                 (text :align :center (run "Go on typing: the answer comes here." :face "tertiary"))))))

(defun %lc-result (result)
  (cond
    ((null result)
     (list (ui-empty "test" "Nothing has run yet"
                     "Test runs your code on the examples, and Submit on every case. Unsaved changes are included."
                     (ui-button "Test" :icon "play" :key "C-c C-c" :tag 'leetcode-test)
                     (ui-button "Submit" :icon "send" :key "C-c C-s" :tag 'leetcode-submit))))
    ((keywordp result) (%lc-waiting *lc-page-slug* result))
    (t
     (destructuring-bind (words tone icon) (%lc-status result)
       (let* ((cases (jget result "cases")) (n (jget result "line")) (code (jget result "code"))
              (error (or (jget result "error") (some (lambda (c) (jget c "error")) cases)))
              (ran (or code (gethash *lc-page-slug* *lc-ran*)))
              (submit (equal (jget result "kind") "submit"))
              (face (%ui-tone tone)))
         (append
          (when (jget result "back")
            (list (block :dir :row
                         (ui-button "All submissions" :icon "chevron-left" :kind :quiet :key "h" :tag 'leetcode-history))))
          (list
           (block :width :fill :corners :card :background "card" :border face :pad '(18 20) :gap 14
                  (block :dir :row :gap 12 :align :center :width :fill
                         (text (icon icon :size 180 :face face))
                         (text (run words :size 180 :bold t :face face))
                         (ui-space)
                         (when (jget result "runtime_ms")
                           (block :align :end
                                  (text :align :end (run "Runtime" :size 88 :face "secondary"))
                                  (text :align :end (run (format nil "~a ms" (jget result "runtime_ms")) :bold t)))))
                  (%lc-dots result)
                  (text (run (format nil "~a of ~a ~:[examples~;cases~] passed~@[ · ~a~]"
                                     (or (jget result "passed") 0) (or (jget result "total") 0) submit
                                     (and code (%lc-when (jget result "created_at"))))
                             :face "secondary"))))
          (when (and submit (eq tone :good) (not code))
            (list (ui-row (if (jget (gethash *lc-page-slug* *lc-problems*) "track")
                              (ui-button "Next in this track" :icon "arrow-right" :key "n" :kind :primary :tag 'leetcode-next)
                              (ui-button "Next problem" :icon "arrow-right" :key "]" :kind :primary :tag 'leetcode-after))
                          (ui-button "All problems" :icon "list" :tag 'leetcode))))
          (when (equal (jget result "status") "different")
            (list (ui-callout :warn "Yours may be right"
                              (ui-text (run "This problem accepts more than one answer. Compare the two.")))))
          (when error (list (%lc-trace error n)))
          (when (and error (integerp n) ran) (list (%lc-excerpt ran n)))
          (when cases (%lc-cases cases))
          ;; An earlier result carries the code it was about.
          (when code (list (ui-heading "The code" 3) (%lc-listing code)))))))))

;;; --- what was sent before ---------------------------------------------------------------

(defun %lc-when (stamp)
  "STAMP, 2026-12-22T18:04:05Z, as how long ago it was, or its date."
  (flet ((part (from to) (parse-integer stamp :start from :end to :junk-allowed t)))
    (when (and (stringp stamp) (>= (length stamp) 19))
      (let ((parts (list (part 17 19) (part 14 16) (part 11 13) (part 8 10) (part 5 7) (part 0 4))))
        (if (notevery #'integerp parts)
            stamp
            (let ((ago (- (get-universal-time)
                          (or (ignore-errors (apply #'encode-universal-time (append parts '(0)))) 0))))
              (cond ((< ago 60) "just now")
                    ((< ago 3600) (format nil "~d min ago" (floor ago 60)))
                    ((< ago 86400) (format nil "~d h ago" (floor ago 3600)))
                    ((< ago 172800) "yesterday")
                    ((< ago 1209600) (format nil "~d days ago" (floor ago 86400)))
                    (t (subseq stamp 0 10)))))))))

(defun %lc-history (items)
  (cond
    ((eq items :loading) (list (block :width :fill :align :center :pad 56 (ui-spinner "Fetching your submissions"))))
    ((null items)
     (list (ui-empty "history" "Nothing sent yet" "Every test and submission of this problem is kept here, with its code."
                     (ui-button "Test" :icon "play" :key "C-c C-c" :tag 'leetcode-test))))
    (t
     (list
      (ui-table
       '((:fill nil :title "Result") (56 nil :title "Kind" :above 440) (64 nil :title "Cases") (72 nil :title "Runtime" :align :end)
         (96 nil :title "When" :align :end))
       (loop for r in items
             collect (destructuring-bind (words tone icon) (%lc-status r)
                       (let ((id (jget r "id")))
                         (list (lambda () (%lc-show-submission id))
                               (text :lines 1 (icon icon :face (%ui-tone tone))
                                     (run (format nil "~c~a" (code-char 160) words) :bold t :face (%ui-tone tone)))
                               (ui-label (if (equal (jget r "kind") "submit") "Submit" "Test") :face "secondary")
                               (ui-label (format nil "~a / ~a" (or (jget r "passed") 0) (or (jget r "total") 0)))
                               (ui-label (if (jget r "runtime_ms") (format nil "~a ms" (jget r "runtime_ms")) "–"))
                               (ui-label (or (%lc-when (jget r "created_at")) "") :face "secondary"))))))))))

;;; --- a solution, and questions -------------------------------------------------------------

(defun %lc-solution ()
  (cond
    ((eq *lc-solution* :loading) (list (block :width :fill :align :center :pad 56 (ui-spinner "Fetching the solution"))))
    ((null *lc-solution*)
     (list (ui-empty "bulb" "The solution is hidden" "It is one that passes every case. Try it yourself first."
                     (ui-button "Show it" :key "a" :kind :primary :tag 'leetcode-solution))))
    (t (let ((why (jget *lc-solution* "explanation")))
         (append (when (and (stringp why) (string/= why "")) (%lc-markdown why))
                 (list (%lc-listing (or (jget *lc-solution* "code") ""))))))))

(defun %lc-interview (problem)
  "The questions an interviewer asks about PROBLEM, each answer hidden until asked for."
  (let ((items (jget problem "interview")))
    (if (null items)
        (list (ui-empty "chat" "No questions here" "Only the problems of a track have interview questions."))
        (cons
         (block :dir :row :align :center :gap 12 :width :fill
                (text (run (format nil "~d of ~d answers shown" (length *lc-answers*) (length items)) :face "secondary"))
                (ui-space)
                (when (< (length *lc-answers*) (length items))
                  (ui-button "Show the next" :key "v" :tag 'leetcode-interview)))
         (loop for item in items
               for n from 0
               collect (let* ((n n) (open (member n *lc-answers*)))
                         (block :width :fill
                                (unless (zerop n) (ui-divider))
                                (rect :height 6)
                                (block :dir :row :gap 10 :width :fill :pad '(8 10) :corners :control
                                       :item t :tag (lambda () (%lc-answer n))
                                       (text (icon (if open "chevron-down" "chevron-right") :face "tertiary"))
                                       (block :width :fill
                                              (apply #'text (%lc-inline (or (jget item "q") "")))))
                                (when open
                                  (apply #'block :width :fill :gap 10 :pad '(2 10 10 34)
                                         (%lc-markdown (or (jget item "a") "")))))))))))

(defun %lc-answer (n)
  "Show the answer to interview question N, or hide it again."
  (setf *lc-answers* (if (member n *lc-answers*) (remove n *lc-answers*) (cons n *lc-answers*)))
  (%lc-draw))

;;; --- the problem's page -----------------------------------------------------------------------

(defun %lc-tabs (problem room)
  "The parts of PROBLEM's page. With `:plenty' of ROOM each has its icon and its name, with
`:some' its name, and with `:little' only the one shown has: the others are icons."
  (let ((tabs (append '((:problem "Description" leetcode-problem "book" "p")
                        (:result "Result" leetcode-result "test" "r")
                        (:history "Submissions" leetcode-history "history" "h")
                        (:solution "Solution" leetcode-solution "bulb" "a"))
                      (when (jget problem "interview")
                        '((:interview "Interview" leetcode-interview "chat" "v"))))))
    (ui-tabs (or (position *lc-page-view* tabs :key #'first) 0)
             (loop for (view words command icon key) in tabs
                   for bare = (and (eq room :little) (not (eq view *lc-page-view*)))
                   collect (append (list (unless bare words) (if (eq view :solution) '%lc-show-solution command)
                                         :help (if bare (format nil "~a  ~a" words key) key))
                                   (when (or bare (eq room :plenty)) (list :icon icon)))))))

(defun %lc-header (problem)
  "What stays at the top: which problem it is, what can be done with it, and its parts."
  (let ((difficulty (or (jget problem "difficulty") "")) (running (gethash *lc-page-slug* *lc-results*)))
    (flet ((run-buttons (keys)
             (list (ui-button "Test" :icon "play" :key (and keys "C-c C-c") :help "Run on the examples"
                                     :tag 'leetcode-test :busy (eq running :test))
                   (ui-button "Submit" :icon "send" :key (and keys "C-c C-s") :kind :primary :help "Run on every case"
                                       :tag 'leetcode-submit :busy (eq running :submit)))))
      (list
       (block :dir :row :align :center :gap 2 :width :fill :pad '(10 10 0 20)
              (block :width :fill (ui-label (format nil "~a. ~a" (jget problem "id") (jget problem "title")) :size 120 :bold t))
              (ui-button nil :icon "chevron-left" :kind :quiet :tag 'leetcode-before :help "The one before  [")
              (ui-button nil :icon "chevron-right" :kind :quiet :tag 'leetcode-after :help "The one after  ]")
              (ui-button nil :icon "shuffle" :kind :quiet :tag 'leetcode-random :help "One you have not solved")
              (ui-button nil :icon "list" :kind :quiet :tag 'leetcode :help "All problems  l"))
       (block :dir :row :align :center :gap 6 :width :fill :pad '(6 14 8 20)
              (ui-chip difficulty :tone (%lc-tone difficulty))
              (when (jget problem "solved") (ui-chip "Solved" :icon "check" :tone :good))
              (ui-space)
              (apply #'block :dir :row :gap 8 :above 420 (run-buttons t))
              (apply #'block :dir :row :gap 8 :below 420 (run-buttons nil)))
       (block :width :fill
              (block :above 600 :pad '(0 10) (%lc-tabs problem :plenty))
              (block :above 420 :below 600 :pad '(0 10) (%lc-tabs problem :some))
              (block :below 420 :pad '(0 10) (%lc-tabs problem :little)))))))

(defun %lc-about (problem)
  "The topics PROBLEM is of, and for one of a track where it is, what it adds and what it
builds on."
  (append
   (when (jget problem "track")
     (list (block :width :fill :gap 8 :corners :card :background "card" :border "accent" :pad '(12 14)
                  (text (icon "path" :face "accent")
                        (run (format nil "~c~a, step ~a" (code-char 160) (jget problem "track") (jget problem "step")) :bold t)
                        (run (format nil "   ~a" (or (jget problem "concept") "")) :face "secondary"))
                  (when (jget problem "builds_on")
                    (apply #'ui-chips (ui-label "Builds on" :size 88 :face "secondary")
                           (loop for slug in (jget problem "builds_on")
                                 collect (let ((slug slug))
                                           (ui-chip slug :tag (lambda () (%lc-open slug))))))))))
   (when (jget problem "tags")
     (list (apply #'ui-chips
                  (loop for tag in (jget problem "tags")
                        collect (let ((tag tag))
                                  (ui-chip tag :help "Problems of this topic"
                                               :tag (lambda ()
                                                      (setf *lc-topic* tag *lc-only* nil *lc-levels* nil *lc-state* nil)
                                                      (leetcode))))))))))

(defun %lc-page (problem)
  (ui-page
   :width 720 :header (%lc-header problem)
   :select (when (member *lc-page-view* '(:history :interview)) 0)
   (ecase *lc-page-view*
     (:problem (append (%lc-about problem)
                       ;; LeetCode's own statements are plain text, where a `*' is a `*'.
                       (funcall (if (jget problem "track") #'%lc-markdown #'%lc-statement)
                                (or (jget problem "statement") ""))))
     (:result (%lc-result (gethash *lc-page-slug* *lc-results*)))
     (:history (%lc-history *lc-history*))
     (:solution (%lc-solution))
     (:interview (%lc-interview problem)))))

(defun %lc-say (slug)
  "Keep how hard SLUG is, and how your code last did, on the page's modeline."
  (let* ((difficulty (jget (gethash slug *lc-problems*) "difficulty"))
         (result (gethash slug *lc-results*))
         (judged (and result (not (keywordp result)) (%lc-status result))))
    (modeline-fact :result (cond (judged (first judged))
                                 (result (if (eq result :submit) "submitting" "testing")))
                   :buffer *lc-page* :face (and judged (%ui-tone (second judged)))
                   :command "leetcode-result"
                   :help (format nil "~@[~a. ~]Click for the whole of it" (and judged (%lc-numbers result))))
    (modeline-fact :difficulty difficulty :buffer *lc-page* :face (%ui-tone (%lc-tone difficulty))
                   :command "leetcode-problem" :help "Click for the problem")))

(defun %lc-draw (&optional top)
  "Put the page up as things stand. TOP starts it at its beginning."
  (let ((problem (gethash *lc-page-slug* *lc-problems*)))
    (when (and problem *lc-page*)
      (scene-set-in *lc-page* (%lc-page problem) top)
      (%lc-say *lc-page-slug*))))

;;; --- every problem -------------------------------------------------------------------------------
;;;
;;; The rows are the child's, one table of a few thousand that is handed over once, and
;;; typing in the filter is answered in Rust. What is chosen here is only which of them
;;; may be shown.

(defun %lc-columns ()
  "The columns of the list, over the cells `cells' in leetcode_bridge.py makes."
  (list (list 18 (list (cell 0 (cell-when "solved" (icon "check" :face "git-added"))
                               (cell-when "started" (icon "half" :face "warning")))))
        (list 46 (cell 1 :face "tertiary" :size 94))
        (list :fill (cell 2) :title "Title")
        (list 76 (cell 3 :size 94 (cell-when "Easy" (run "Easy" :size 94 :face "git-added"))
                         (cell-when "Medium" (run "Medium" :size 94 :face "warning"))
                         (cell-when "Hard" (run "Hard" :size 94 :face "error")))
              :title "Difficulty")
        (list 230 (cell 4 :size 88 :face "secondary") :title "Topics" :above 620)))

(defun %lc-list-tag (row)
  (%lc-open (nth 5 (scene-row *lc-table* row))))

(defun %lc-toggle-level (level)
  (setf *lc-levels* (if (member level *lc-levels* :test #'string=)
                        (remove level *lc-levels* :test #'string=)
                        (cons level *lc-levels*)))
  (%lc-list-draw t))

(defun %lc-filters ()
  "The controls over the list, and at the far end how much of it there is."
  (let ((solved (jget *lc-list* "solved")))
    (block :dir :row :wrap t :align :center :gap 10 :justify :between :width :fill :pad '(2 16 10 16)
           (block :dir :row :wrap t :align :center :gap 10
                  (ui-segments (or (position *lc-state* '(nil :todo :solved)) 0)
                               (loop for (words state) in '(("All" nil) ("To do" :todo) ("Solved" :solved))
                                     collect (let ((state state))
                                               (list words (lambda () (setf *lc-state* state) (%lc-list-draw t)) :key "u"))))
                  (block :dir :row :gap 5
                         (loop for (level key) in '(("Easy" "e") ("Medium" "m") ("Hard" "h"))
                               collect (let* ((level level) (on (member level *lc-levels* :test #'string=)))
                                         (ui-chip level :tone (and on (%lc-tone level)) :help key
                                                        :tag (lambda () (%lc-toggle-level level))))))
                  (ui-chip (or *lc-topic* "Topic") :current *lc-topic* :help "f" :icon (if *lc-topic* "cross" "filter")
                                                   :tag (if *lc-topic*
                                                            (lambda () (setf *lc-topic* nil) (%lc-list-draw t))
                                                            'leetcode-topic))
                  (when *lc-only*
                    (ui-chip *lc-only* :current t :icon "cross" :help "Every problem again"
                                       :tag (lambda () (setf *lc-only* nil) (%lc-list-draw t)))))
           (block :dir :row :align :center :gap 10
                  (text (tally-run :size 94 :face "secondary") (run " problems" :size 94 :face "secondary"))
                  (when solved
                    (let ((done (reduce #'+ solved :key #'second)) (all (reduce #'+ solved :key #'third)))
                      (list (ui-progress done all :tone :good :width 64)
                            (text (run (format nil "~d solved" done) :size 94 :face "secondary")))))))))

(defun %lc-problems-page ()
  (let ((columns (%lc-columns)))
    (ui-page
     :width :fill :pad '(4 8 16 8) :gap 0 :select 0 :placeholder "Search by title, number, topic or track"
     :header (list (block :dir :row :align :center :gap 10 :width :fill :pad '(12 16 8 20)
                          (ui-heading "Problems" 2)
                          (rect :width 4)
                          (ui-field (ui-key "/"))
                          (ui-button nil :icon "shuffle" :tag 'leetcode-random :help "One you have not solved  r")
                          (ui-button "Tracks" :icon "path" :tag 'leetcode-track :help "t"))
                   (%lc-filters)
                   (block :width :fill :pad '(0 8) (ui-headings columns)))
     (ui-list *lc-table* columns
              :search '(2 1 4 3 6 8) :tag '%lc-list-tag
              :keep (append (when *lc-levels* (list (cons 3 *lc-levels*)))
                            (when *lc-state* (list (cons 0 (if (eq *lc-state* :solved) '("solved") '("" "started")))))
                            (when *lc-topic* (list (list 4 *lc-topic*)))
                            (when *lc-only* (list (list 6 *lc-only*)))))
     (block :when-empty t :width :fill
            (ui-empty "search" "No problem is like that" "Try fewer words, or take a filter away."
                      (ui-button "Clear everything" :key "x" :tag 'leetcode-clear))))))

(defun %lc-back ()
  (setf *lc-list-view* :problems)
  (%lc-list-draw t))

(defun %lc-tracks-page ()
  (ui-page
   :width 720 :select 0
   :header (block :dir :row :align :center :gap 6 :width :fill :pad '(10 16 10 12)
                  (ui-button nil :icon "chevron-left" :kind :quiet :tag '%lc-back :help "All problems  l")
                  (ui-heading "Tracks" 2))
   (cond
     ((eq *lc-tracks* :loading) (block :width :fill :align :center :pad 56 (ui-spinner "Fetching the tracks")))
     ((null *lc-tracks*)
      (ui-empty "path" "This server has no tracks" "A track is a course: problems in an order, each adding one idea."
                (ui-button "All problems" :icon "list" :tag '%lc-back)))
     (t
      (loop for track in *lc-tracks*
            collect (let* ((name (jget track "track")) (title (or (jget track "title") name)) (next (jget track "next"))
                           (done (or (jget track "solved") 0)) (all (or (jget track "problems") 0)))
                      (block :corners :card :background "card" :border "line" :pad '(16 18) :gap 12 :width :fill
                             :item t :tag (lambda () (%lc-next name))
                             (block :dir :row :align :center :gap 8 :width :fill
                                    (ui-label title :size 120 :bold t)
                                    (ui-space)
                                    (text (run (format nil "~d of ~d" done all) :face "secondary")))
                             (ui-progress done all :tone (if (and (plusp all) (= done all)) :good :accent))
                             (block :dir :row :align :center :gap 8 :width :fill
                                    (block :width :fill
                                           (if next
                                               (text :lines 1 (run "Next  " :face "tertiary") (run (or (jget next "title") ""))
                                                     (run (format nil "   ~a" (or (jget next "concept") "")) :face "secondary"))
                                               (text (icon "check" :face "git-added") (run " All solved" :face "secondary"))))
                                    (ui-button "Every step" :kind :quiet
                                                            :tag (lambda ()
                                                                   (setf *lc-only* name *lc-topic* nil *lc-levels* nil *lc-state* nil)
                                                                   (%lc-back)))
                                    (when next (ui-button "Go on" :icon "arrow-right" :tag (lambda () (%lc-next name))))))))))))

(defun %lc-door-page ()
  "What is up while there is no list: a wait, a sign-in, or why not."
  (ui-page
   :width 560 :pad '(48 24)
   (cond
     (*lc-asking*
      (destructuring-bind (code url) *lc-asking*
        (ui-notice "lock" "Sign in to LeetCode"
                   "A page of your server's has opened in the browser. Check that it shows this code, and click Connect on it."
                   (block :corners :card :background "sunken" :border "line" :pad '(14 26)
                          (text (run code :size 180 :bold t :family :mono)))
                   (text :align :center (run url :size 88 :face "tertiary"))
                   (rect :height 2)
                   (ui-row (ui-button "Open the page again" :icon "external" :tag (lambda () (browse-url url)))
                           (ui-button "Stop waiting" :kind :quiet :tag 'leetcode-cancel))
                   (rect :height 2)
                   (ui-spinner "Waiting for the click"))))
     ((eq *lc-trouble* :signed-out)
      (ui-empty "lock" "You are not signed in" "Signing in is one click in the browser. The token it brings is kept in a file only you can read."
                (ui-button "Sign in" :kind :primary :tag 'leetcode)))
     (*lc-trouble*
      (ui-empty "offline" "The problems cannot be fetched" (string-upcase *lc-trouble* :end 1)
                (ui-button "Try again" :icon "refresh" :kind :primary :tag 'leetcode)
                (ui-button "Help" :kind :quiet :tag 'leetcode-help)))
     (t (block :width :fill :align :center :pad 56 (ui-spinner "Fetching the problems"))))))

(defun %lc-list-draw (&optional top)
  "Put the list, or what is up in its place, on its buffer."
  (when *lc-list-page*
    (scene-set-in *lc-list-page*
                  (cond ((eq *lc-list-view* :tracks) (%lc-tracks-page))
                        ((and *lc-table* (not *lc-asking*)) (%lc-problems-page))
                        (t (%lc-door-page)))
                  top)
    (let ((solved (jget *lc-list* "solved")))
      (modeline-fact :solved (and solved (format nil "~d solved" solved)) :buffer *lc-list-page*))))

(define-derived-mode leetcode-page-mode nil)
(define-derived-mode leetcode-list-mode nil)

(defun %lc-window (name)
  "The id of a window showing the buffer NAME, or NIL."
  (first (find name (window-list) :key #'second :test #'string=)))

(defun %lc-page-window ()
  "The id of a window showing the page, or NIL."
  (%lc-window *lc-page-buffer*))

(defun %lc-leave-page ()
  "From the page, go to the window beside it: a file or the list goes there, and not
over the page."
  (when (string= (buffer-name) *lc-page-buffer*)
    (let ((other (find *lc-page-buffer* (window-list) :key #'second :test #'string/=)))
      (when other (select-window (first other))))))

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
     (unless (equal slug *lc-page-slug*)
       (setf *lc-answers* nil *lc-solution* nil *lc-history* nil *lc-case* nil))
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
    (%lc-leave-page)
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

(defun %lc-given (lines)
  "What of a solution's LINES is the site's: all of it down to the line that names
the method, or NIL when it is not a solution."
  (when (find-if (lambda (line) (search "leetcode: " line)) lines :end (min 5 (length lines)))
    (let ((end (position-if (lambda (line)
                              (and (find #\( line)
                                   (not (member (char (string-left-trim " " line) 0) '(#\# #\/ #\*)))))
                            lines)))
      (when end (subseq lines 0 (1+ end))))))

(defun %lc-not-yours-p (path diagnostic)
  "True if DIAGNOSTIC is about what the site wrote: a name it defines (`List' and
`ListNode' are in no solution, and are there when one runs), or a warning about the
lines it gave, such as one that `twoSum' is no name for a function."
  (let* ((message (or (jget diagnostic "message") ""))
         ;; Asked for every diagnostic of every file there is a server for, and a look at
         ;; the top says no for nearly all of them without a line of it being cut out.
         (text (or (gethash path *lsp-shadow*) ""))
         (lines (when (search "leetcode: " text :end2 (min 1000 (length text))) (%lsp-shadow-lines path)))
         (given (and lines (%lc-given lines)))
         (row (jget diagnostic "range" "start" "line")))
    (when (and given row)
      (or (and (< row (length given)) (> (or (jget diagnostic "severity") 1) 1))
          (and (= row (jget diagnostic "range" "end" "line"))
               (flet ((says (&rest all) (some (lambda (words) (search words message :test #'char-equal)) all))
                      (letter-p (c) (or (alphanumericp c) (char= c #\_))))
                 (let* ((line (aref lines row))
                        (name (subseq line (%lsp-char-column line (jget diagnostic "range" "start" "character"))
                                      (%lsp-char-column line (jget diagnostic "range" "end" "character")))))
                   (and (plusp (length name)) (every #'letter-p name)
                        (or (says "unknown type" "no template named")
                            ;; Only a name that is a type's: `nums' in a function of your
                            ;; own that has no `nums' is a mistake, though the site's has one.
                            (and (says "undefined name" "is not defined" "undeclared") (upper-case-p (char name 0))))
                        (some (lambda (line)
                                (loop for at = (search name line) then (search name line :start2 (1+ at))
                                      while at
                                      thereis (let ((end (+ at (length name))))
                                                (and (or (zerop at) (not (letter-p (char line (1- at)))))
                                                     (or (= end (length line)) (not (letter-p (char line end))))))))
                              given)))))))))

(pushnew '%lc-not-yours-p *lsp-unwanted-functions*)

(defun %lc-switched ()
  "`%lc-arrived' for a switch, in the languages there are problems in: it reads the
buffer's head, which no other buffer should pay for."
  (when (member (major-mode) '("python-mode" "c-mode" "cpp-mode") :test #'string=)
    (%lc-arrived)))

(defun %lc-fetch-list (&optional fresh)
  "Ask the child for the rows and draw the list when they come. They are kept by it, so
only the first time waits for the server; FRESH asks that again."
  (unless *lc-asking* (setf *lc-trouble* nil))
  (%lc-call "browse" (jobj "fresh" (if fresh t :false))
            (lambda (r)
              (setf *lc-table* (scene-table (jget r "rows") *lc-table*)
                    *lc-list* (list (assoc "tags" r :test #'string=) (assoc "solved" r :test #'string=))
                    *lc-trouble* nil)
              (%lc-list-draw))
            (lambda (why)
              (setf *lc-trouble* why)
              (%lc-list-draw))))

(defun %lc-list-show (view)
  "Put the buffer of the list on screen, showing VIEW of it."
  (%lc-leave-page)
  (setf *lc-list-view* view)
  (create-buffer *lc-list-buffer*)
  (scene-set)
  (setf *lc-list-page* (%query "buffer-id" 0 0))
  (leetcode-list-mode)
  (%lc-list-draw t))

(defun leetcode ()
  "Every LeetCode problem there is: `/' types a filter, `RET' opens one beside its
page. `e', `m', `h' and `u' show some of them, by difficulty and by what is solved."
  (if (%lc-window *lc-list-buffer*)
      (progn (setf *lc-list-view* :problems) (%lc-list-draw t))
      (%lc-list-show :problems))
  (%lc-fetch-list)
  nil)

(defun leetcode-find ()
  "Open a LeetCode problem by name, from a prompt. Type words from the title, a number,
a difficulty, a topic, or a track: `cpp', `linux' or `jax'."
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

(defun leetcode-refresh ()
  "Fetch the list of problems from the server again."
  (%lc-fetch-list t)
  (message "leetcode: fetching the list again")
  nil)

(defun leetcode-easy () "Show or hide the easy problems in the list." (%lc-toggle-level "Easy"))
(defun leetcode-medium () "Show or hide the medium problems in the list." (%lc-toggle-level "Medium"))
(defun leetcode-hard () "Show or hide the hard problems in the list." (%lc-toggle-level "Hard"))

(defun leetcode-state ()
  "Go round what the list shows: every problem, those to do, those solved."
  (setf *lc-state* (ecase *lc-state* ((nil) :todo) (:todo :solved) (:solved nil)))
  (%lc-list-draw t))

(defun leetcode-topic ()
  "Show the problems of one topic in the list, or with an empty answer of every one."
  (completing-read "Topic: " (jget *lc-list* "tags")
                   (lambda (pick)
                     (when pick
                       (setf *lc-topic* (find pick (jget *lc-list* "tags") :test #'string-equal))
                       (%lc-list-draw t))))
  nil)

(defun leetcode-clear ()
  "Take every filter off the list, and what was typed."
  (setf *lc-topic* nil *lc-only* nil *lc-levels* nil *lc-state* nil)
  (scene-type "")
  (%lc-list-draw t))

(defun leetcode-quit-list ()
  "Close the list of problems."
  (kill-buffer *lc-list-buffer*)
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
  "The tracks there are — C and C++, Linux internals, JAX — and how far along you are.
`RET' opens the first problem of one that you have not solved. Each problem of a track
adds one idea to those before it."
  (setf *lc-tracks* :loading)
  (%lc-list-show :tracks)
  (%lc-call "track_list" nil
            (lambda (tracks) (setf *lc-tracks* tracks) (%lc-list-draw))
            (lambda (why)
              (declare (ignore why))
              (setf *lc-tracks* nil *lc-list-view* :problems)
              (%lc-list-draw)))
  nil)

(defun %lc-beside (by)
  "Open the problem BY places on from the page's in the list, or in its track."
  (let ((slug (%lc-slug-here)))
    (when slug
      (%lc-call "neighbour" (jobj "problem" slug "by" by)
                (lambda (answer)
                  (if answer
                      (%lc-opened answer)
                      (message (if (plusp by) "leetcode: that was the last one" "leetcode: that is the first one"))))))
    nil))

(defun leetcode-after ()
  "Open the problem after this one in the list, or the next step of its track."
  (%lc-beside 1))

(defun leetcode-before ()
  "Open the problem before this one in the list, or the step before in its track."
  (%lc-beside -1))

(defun leetcode-next ()
  "Open the next problem of this track: the first one you have not solved. From a
problem that is in no track, show the tracks."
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
                (overlay-put ov 'gutter-face "error")
                (overlay-put ov 'wave "error")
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
         (setf (gethash slug *lc-results*) kind
               (gethash slug *lc-ran*) code)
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
  (setf (gethash slug *lc-results*) result
        *lc-case* nil)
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
  "List this problem's earlier results. `RET' opens one, with its code."
  (let ((slug (%lc-slug-here)))
    (when slug
      (when (or (null *lc-history*) (not (equal slug *lc-page-slug*))) (setf *lc-history* :loading))
      (let ((shown *lc-history*))
        (%lc-show slug :history)
        ;; Turning to another problem's page forgets this one's.
        (setf *lc-history* shown)
        (%lc-draw t))
      (%lc-call "history" (jobj "problem" slug)
                (lambda (r) (setf *lc-history* (jget r "items")) (%lc-draw))
                (lambda (why) (declare (ignore why)) (setf *lc-history* nil) (%lc-draw)))))
  nil)

(defun %lc-show-submission (id)
  "Turn the page to an earlier result. It takes the last one's place there, and
the next run takes its."
  (let ((slug *lc-page-slug*))
    (%lc-call "submission" (jobj "id" id)
              (lambda (r)
                ;; Marked, so that the page has the way back to the list.
                (setf (gethash slug *lc-results*) (cons (cons "back" t) r)
                      *lc-case* nil)
                (%lc-show slug :result)))))

(defun leetcode-next-case ()
  "Show the next of the result's cases."
  (let ((cases (length (jget (%lc-shown-result) "cases"))))
    (when (plusp cases)
      (setf *lc-case* (mod (1+ (or *lc-case* (position-if-not (lambda (c) (jget c "ok"))
                                                              (jget (%lc-shown-result) "cases"))
                                   0))
                           cases))
      (%lc-draw)))
  nil)

(defun %lc-shown-result ()
  (let ((result (gethash *lc-page-slug* *lc-results*)))
    (unless (keywordp result) result)))

(defun %lc-show-solution ()
  (let ((slug (%lc-slug-here))) (when slug (%lc-show slug :solution))))

(defun leetcode-solution ()
  "Turn to a working solution to this problem, which is hidden until you ask again."
  (let ((slug (%lc-slug-here)))
    (cond
      ((null slug))
      ((not (and (equal slug *lc-page-slug*) (eq *lc-page-view* :solution) (%lc-page-window)))
       (%lc-show slug :solution))
      ((null *lc-solution*)
       (setf *lc-solution* :loading)
       (%lc-draw)
       (%lc-call "solution" (jobj "problem" slug)
                 (lambda (r) (setf *lc-solution* r) (%lc-draw t))
                 (lambda (why) (declare (ignore why)) (setf *lc-solution* nil) (%lc-draw))))))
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
        "SPC L /" "leetcode-find"   "SPC L t" "leetcode-track"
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
        "n" "leetcode-next"    "v" "leetcode-interview" "l" "leetcode"
        "]" "leetcode-after"   "[" "leetcode-before"   "c" "leetcode-next-case"
        "?" "leetcode-help")
      by #'cddr
      do (define-key "leetcode-mode" (format nil "SPC m ~a" key) command)
         (define-mode-key 'leetcode-page-mode key command)
         (define-mode-key 'leetcode-page-mode (format nil "SPC m ~a" key) command))

(dolist (mode '("leetcode-mode" "leetcode-page-mode"))
  (define-key mode "C-c C-c" "leetcode-test")
  (define-key mode "C-c C-s" "leetcode-submit"))

(ui-keys "leetcode-page-mode")
(define-mode-key 'leetcode-page-mode "<tab>" "leetcode-next-case")
(define-mode-key 'leetcode-page-mode "q" "leetcode-quit-page")

(ui-keys "leetcode-list-mode")
(loop for (key command) on
      '("e" "leetcode-easy"  "m" "leetcode-medium" "h" "leetcode-hard"
        "u" "leetcode-state" "f" "leetcode-topic"  "x" "leetcode-clear"
        "r" "leetcode-random" "t" "leetcode-track" "l" "leetcode"
        "g r" "leetcode-refresh" "q" "leetcode-quit-list" "?" "leetcode-help"
        "SPC m ?" "leetcode-help")
      by #'cddr
      do (define-mode-key 'leetcode-list-mode key command))

(when (fboundp 'which-key-describe)
  (loop for (command label) on
        '("leetcode" "All problems"          "leetcode-random" "Random unsolved"
          "leetcode-find" "Open by name"     "leetcode-after" "The one after"
          "leetcode-before" "The one before" "leetcode-next-case" "Next case"
          "leetcode-easy" "Easy"             "leetcode-medium" "Medium"
          "leetcode-hard" "Hard"             "leetcode-state" "To do, solved, all"
          "leetcode-topic" "One topic"       "leetcode-clear" "Clear the filters"
          "leetcode-refresh" "Fetch again"   "leetcode-quit-list" "Close"
          "leetcode-track" "Tracks: C++, Linux, JAX" "leetcode-next" "Next in this track"
          "leetcode-interview" "Interview questions"
          "leetcode-connect" "Sign in"       "leetcode-cancel" "Stop signing in"
          "leetcode-listen" "Open in editor on/off"
          "leetcode-help" "Help"             "leetcode-test" "Test"
          "leetcode-submit" "Submit"         "leetcode-test-input" "Test my own input"
          "leetcode-problem" "Problem"       "leetcode-result" "Result"
          "leetcode-history" "Submissions"       "leetcode-solution" "Show a solution"
          "leetcode-browse" "Open on the site" "leetcode-copy" "Copy the statement")
        by #'cddr
        do (which-key-describe command label)))
