;;;; ide-test.lisp — the test you are in, run, and its answer beside it
;;;;
;;;; `SPC m t' in a test runs that test; anywhere else it runs what it ran last, so
;;;; that you can go and mend the code and press it again there. `SPC m T' runs all
;;;; of them. The command's output goes to a pane below and the keyboard stays where
;;;; it was; when it is over each test function has ✓ or ✗ beside it, and the line
;;;; that failed says why.
;;;;
;;;; pytest for Python, CTest for C++ (which is how GoogleTest and Catch2 are run by
;;;; CMake). Both can write their results as JUnit's XML, and that is what is read
;;;; here: the output is for people and changes with every plugin.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; The results, as XML
;;;
;;; Not an XML parser. It is a report two programs write, whose attributes are
;;; quoted and escaped as they should be and whose elements do not nest.

(defun %xml-text (text)
  "TEXT with its entities turned back into characters."
  (with-output-to-string (out)
    (loop with i = 0 while (< i (length text))
          do (let* ((end (and (char= (char text i) #\&)
                              (position #\; text :start i :end (min (length text) (+ i 10)))))
                    (name (and end (subseq text (1+ i) end)))
                    (plain (cdr (assoc name '(("amp" . #\&) ("lt" . #\<) ("gt" . #\>)
                                              ("quot" . #\") ("apos" . #\'))
                                       :test #'equal)))
                    (code (and name (null plain) (> (length name) 1) (char= (char name 0) #\#)
                               (if (char-equal (char name 1) #\x)
                                   (parse-integer name :start 2 :radix 16 :junk-allowed t)
                                   (parse-integer name :start 1 :junk-allowed t)))))
               (cond (plain (write-char plain out) (setf i (1+ end)))
                     (code (write-char (code-char code) out) (setf i (1+ end)))
                     (t (write-char (char text i) out) (incf i)))))))

(defun %xml-attribute (tag name)
  "The value of NAME in TAG, the text of a start tag."
  (let* ((key (format nil " ~a=\"" name)) (at (search key tag)))
    (when at
      (let ((from (+ at (length key))))
        (%xml-text (subseq tag from (or (position #\" tag :start from) (length tag))))))))

(defun %xml-element (text name &optional (start 0) (end (length text)))
  "(TAG BODY . NEXT) of the first NAME element in TEXT from START, or NIL."
  (let* ((open (format nil "<~a" name))
         (at (loop for i = (search open text :start2 start :end2 end)
                     then (search open text :start2 (1+ i) :end2 end)
                   while i
                   ;; `<testcase' and not `<testcases'.
                   when (find (char text (min (+ i (length open)) (1- end))) " />")
                     return i))
         (stop (and at (position #\> text :start at :end end))))
    (when stop
      (if (char= (char text (1- stop)) #\/)
          (list* (subseq text at stop) "" (1+ stop))
          (let* ((shut (format nil "</~a>" name))
                 (over (or (search shut text :start2 stop :end2 end) end)))
            (list* (subseq text at stop) (subseq text (1+ stop) over)
                   (min end (+ over (length shut)))))))))

;;; ---------------------------------------------------------------------------
;;; What became of each test
;;;
;;; A row is (PATH NAMES STATUS MESSAGE LINE): the file, the test's name under the
;;; names of the classes it is in as `(definitions)' gives them, `:passed',
;;; `:failed' or `:skipped', and for one that failed what it said and the line of the
;;; file it said it on. PATH is NIL where the report does not say.

(defun %test-first-line (text)
  (let ((text (string-left-trim '(#\Space #\Newline #\Tab) (or text ""))))
    (subseq text 0 (position #\Newline text))))

(defun %test-line-in (file text)
  "The last line number TEXT gives after FILE: where in the test it went wrong,
which is further down than how it was called."
  (let ((line nil) (key (concatenate 'string file ":")))
    (loop for i = (search key text) then (search key text :start2 (1+ i))
          while i
          do (let ((n (parse-integer text :start (+ i (length key)) :junk-allowed t)))
               (when n (setf line n))))
    line))

(defun %pytest-row (tag body root)
  (let* ((file (%xml-attribute tag "file"))
         (name (or (%xml-attribute tag "name") ""))
         ;; A test with parameters is a function run several times.
         (name (subseq name 0 (position #\[ name)))
         (class (or (%xml-attribute tag "classname") ""))
         (module (and file (substitute #\. #\/ (subseq file 0 (position #\. file :from-end t)))))
         (classes (and module (> (length class) (1+ (length module)))
                       (split-string (subseq class (1+ (length module))) #\.)))
         (wrong (or (%xml-element body "failure") (%xml-element body "error"))))
    (list (and file (concatenate 'string root file))
          (append classes (list name))
          (cond (wrong :failed) ((%xml-element body "skipped") :skipped) (t :passed))
          (and wrong (%test-first-line (%xml-attribute (first wrong) "message")))
          (and wrong file (%test-line-in file (%xml-text (second wrong)))))))

(defun %ctest-row (tag body)
  "GoogleTest says `/a/b.cpp:12: Failure' and then what it expected."
  (let* ((name (or (%xml-attribute tag "name") ""))
         (failed (or (%xml-element body "failure") (equal (%xml-attribute tag "status") "fail")))
         (said (and failed (%xml-text (or (second (%xml-element body "system-out")) ""))))
         (at (and said (search ": Failure" said)))
         (from (and at (1+ (or (position #\Newline said :end at :from-end t) -1))))
         (place (and at (%place-parts (subseq said from at)))))
    ;; `Values/Suite.Case/0' is one of the values `Suite.Case' was run with.
    (let ((parts (split-string name #\/)))
      (list (car place)
            (list (or (find #\. parts :test #'find) name))
            (cond (failed :failed)
                  ((member (%xml-attribute tag "status") '("disabled" "notrun") :test #'equal) :skipped)
                  (t :passed))
            (and failed
                 (if at
                     ;; `Expected equality of these values:', and the values each on a
                     ;; line of its own.
                     (let* ((words (split-string (substitute #\Space #\Newline (subseq said (+ at 9)))
                                                 #\Space))
                            (line (format nil "~{~a~^ ~}" (remove "" words :test #'string=))))
                       (subseq line 0 (min 100 (or (search " [ FAILED" line) (length line)))))
                     "failed"))
            (and place (parse-integer (cdr place) :start 1 :junk-allowed t))))))

(defun %test-rows (text root pytest)
  (loop for e = (%xml-element text "testcase") then (%xml-element text "testcase" (cddr e))
        while e
        collect (if pytest
                    (%pytest-row (first e) (second e) root)
                    (%ctest-row (first e) (second e)))))

;;; ---------------------------------------------------------------------------
;;; Beside the tests

(defvar *test-results* nil "The rows of the last run, less those a newer run replaced.")
(defvar *test-overlays* (make-hash-table :test #'equal) "Path -> the marks in its buffer.")
(defvar *test-undrawn* nil
  "Paths whose results are not in their buffer yet: only the one on screen can be
drawn in, and only once it has been parsed.")

(defun %test-functions ()
  "((NAMES . LINE) ...) for the functions of the live buffer, NAMES as in a row."
  (let ((in nil))
    (loop for (name kind nil nil depth line) in (definitions)
          do (setf in (append (subseq in 0 (min depth (length in))) (list name)))
          when (eq kind :function) collect (cons in line))))

(defun %test-mark (line glyph face &optional after)
  "Put GLYPH beside LINE. The mark is on the newline, where its colour is not the
text's."
  (let* ((end (line-end line))
         (ov (and (< end (point-max)) (make-overlay end (1+ end)))))
    (when ov
      (when face (overlay-put ov 'face face))
      (when glyph (overlay-put ov 'gutter glyph))
      (when after (overlay-put ov 'after after))
      (push ov (gethash (buffer-file-name) *test-overlays*)))))

(defun ide-test-draw ()
  "Mark the tests of the buffer on screen with what became of them, if that is new."
  (let ((path (buffer-file-name)))
    (when (and path (member path *test-undrawn* :test #'string=) (definitions))
      (setf *test-undrawn* (remove path *test-undrawn* :test #'string=))
      (mapc #'delete-overlay (shiftf (gethash path *test-overlays*) nil))
      (loop for (names . line) in (%test-functions)
            ;; GoogleTest does not care which namespace a test is in.
            for own = (if (derived-mode-p 'c-mode) (last names) names)
            for rows = (remove-if-not (lambda (r)
                                        (and (equal (second r) own)
                                             (or (null (first r)) (equal (first r) path))))
                                      *test-results*)
            for failed = (find :failed rows :key #'third)
            do (cond (failed
                      (%test-mark line "✗" "error")
                      ;; In no face, so that it is there to be read wherever the
                      ;; cursor is: you have just asked.
                      (let ((at (or (fifth failed) line)))
                        (when (<= at (line-count))
                          (%test-mark at nil nil (format nil "✗ ~a" (fourth failed))))))
                     ((null rows))
                     ((every (lambda (r) (eq (third r) :skipped)) rows)
                      (%test-mark line "○" "comment"))
                     (t (%test-mark line "✓" "git-added"))))))
  nil)

(add-hook '*buffer-switch-functions* 'ide-test-draw)
(add-hook '*definitions-functions* 'ide-test-draw)

;;; ---------------------------------------------------------------------------
;;; Running them

(defvar *test-last* nil "(ROOT PYTEST-P WHAT . ARGUMENTS) of the last run.")

(defun %test-report-file () (%expand-home "~/.zemacs.d/run/tests.xml"))

(defparameter *pytest-script*
  "py=$1; uv=$2; shift 2
if \"$py\" -c 'import pytest' 2>/dev/null; then exec \"$py\" -m pytest \"$@\"; fi
if [ -n \"$uv\" ]; then
  echo 'pytest is not installed here, so uv lends one. To have it: uv add --dev pytest'
  exec \"$uv\" run --quiet --no-project --with pytest python -m pytest \"$@\"
fi
echo 'pytest is not installed. In the project: uv add --dev pytest, or pip install pytest'
exit 4"
  "Run pytest with the project's Python, or one uv borrows on top of it.")

(defun %test-run (root pytest what &rest arguments)
  (let ((report (%test-report-file)) (path (buffer-file-name)))
    (setf *test-last* (list* root pytest what arguments))
    (when (and path (buffer-modified-p)) (save-file))
    (ensure-directories-exist report)
    (when (probe-file report) (delete-file report))
    (message (format nil "testing ~a" what))
    (if pytest
        (let* ((venv (%lsp-venv root)) (uv (%lsp-program-for "uv" root)))
          (apply #'%ide-aside "tests" root "/usr/bin/env"
                 (append (and venv (list (format nil "VIRTUAL_ENV=~a" venv)))
                         (list "/bin/sh" "-c" *pytest-script* "sh"
                               (if venv (format nil "~abin/python" (%lsp-directory venv)) "python3")
                               (if (or (find #\/ uv) (executable-find uv)) uv "")
                               "-q" "--rootdir" root "-o" "junit_family=xunit1"
                               (format nil "--junitxml=~a" report))
                         arguments)))
        (apply #'%ide-aside "tests" root "/bin/sh" "-c"
               "cmake=$1; ctest=$2; shift 2; \"$cmake\" --build build && exec \"$ctest\" \"$@\""
               "sh" (%lsp-program-for "cmake" root) (%lsp-program-for "ctest" root)
               "--test-dir" "build" "--output-on-failure" "--no-tests=error"
               "--output-junit" report arguments))))

(defun %pytest-file-p (path)
  (let ((name (pathname-name path)))
    (or (eql 0 (search "test_" name))
        (and (> (length name) 5) (string= "_test" name :start2 (- (length name) 5))))))

(defun %test-at-point (path root)
  "Run the test point is in. NIL when it is in none."
  (let ((names (definitions-at-point)))
    (if (derived-mode-p 'python-mode)
        (when (%pytest-file-p path)
          (let* ((n (position-if (lambda (name) (eql 0 (search "test" name))) names))
                 ;; In a class and in none of its tests: the class.
                 (names (cond (n (subseq names 0 (1+ n)))
                              ((eql 0 (search "Test" (or (first names) ""))) (list (first names))))))
            (%test-run root t (if names (car (last names)) (file-namestring path))
                       (format nil "~a~{::~a~}" path names))
            t))
        (let* ((name (find #\. names :test #'find)) (dot (position #\. name)))
          (when name
            (%test-run root nil name "-R"
                       (format nil "(^|/)~a\\.~a(/|$)" (subseq name 0 dot) (subseq name (1+ dot))))
            t)))))

(defun %test-able-p (root)
  "Whether there is anything to run the tests of ROOT with, saying so if not."
  (cond ((derived-mode-p 'python-mode) t)
        ((not (probe-file (concatenate 'string root "build/CMakeCache.txt")))
         (message "tests are run by CTest, which needs the project built in build/: SPC p c")
         nil)
        (t t)))

(defun ide-test ()
  "Run the test the cursor is in; from anywhere else, what was run last."
  (let* ((path (buffer-file-name)) (root (and path (lsp-project-root path))))
    (cond ((null path) (message "test: this buffer has no file"))
          ((and (%test-able-p root) (%test-at-point path root)))
          ((and *test-last* (equal root (first *test-last*))) (apply #'%test-run *test-last*))
          (t (ide-test-all))))
  nil)

(defun ide-test-all ()
  "Run every test of this project."
  (let* ((path (buffer-file-name)) (root (and path (lsp-project-root path))))
    (cond ((null path) (message "test: this buffer has no file"))
          ((%test-able-p root)
           (%test-run root (and (derived-mode-p 'python-mode) t) "everything"))))
  nil)

(defun ide-test-finished (name status)
  "Read the report, mark the tests, and put the pane away when there is nothing in
it to look at."
  (when (equal name "*tests*")
    (let* ((text (ignore-errors (%file-text (%test-report-file))))
           (rows (and text (%test-rows text (first *test-last*) (second *test-last*))))
           (failed (count :failed rows :key #'third))
           (passed (count :passed rows :key #'third)))
      (cond
        ((null rows)
         (message (if (eql status 0) "no tests were run" "the tests did not run; the output says why")))
        (t
         (setf *test-results*
               (append rows (remove-if (lambda (old)
                                         (find-if (lambda (new)
                                                    (and (equal (first old) (first new))
                                                         (equal (second old) (second new))))
                                                  rows))
                                       *test-results*)))
         (%test-changed rows)
         (when (and (zerop failed) (eql status 0)) (%ide-close-pane name))
         (message (format nil "~:[~a failed, ~;~*~]~a passed~:[~;. `] e' goes to what failed~]"
                          (zerop failed) failed passed (plusp failed))))))))

(defun %test-changed (rows)
  "Have every buffer the results are about marked when it is next on screen. A CTest
that passed does not say its file, so then it may be any of them."
  (dolist (path (append (mapcar #'first rows)
                        (and (some (lambda (r) (null (first r))) rows)
                             (mapcar #'second (buffer-info)))))
    (when path (pushnew path *test-undrawn* :test #'string=)))
  (ide-test-draw))

(add-hook '*terminal-exit-functions* 'ide-test-finished)

(dolist (mode '(python-mode c-mode))
  (define-mode-key mode "SPC m t" "ide-test")
  (define-mode-key mode "SPC m T" "ide-test-all"))

(pushnew "ide-test-draw" *hidden-commands* :test #'string=)
(when (fboundp 'which-key-describe)
  (which-key-describe "ide-test" "Run this test, or the last one again")
  (which-key-describe "ide-test-all" "Run every test"))
