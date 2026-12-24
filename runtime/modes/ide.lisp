;;;; ide.lisp — what makes Python and C++ buffers an IDE's
;;;;
;;;; The typing half is not here. Splitting a line that is too long, carrying a
;;;; comment on, closing brackets and `g c' happen per keystroke, so they are
;;;; Rust (`crates/core/src/evil/code.rs') with `smart-keys' and `fill-column' as
;;;; their knobs. Completion, definitions, hover, rename and diagnostics are
;;;; `lsp.lisp', for every language with a server.
;;;;
;;;; This file is the rest: reformat (`SPC m f'), fixes and refactorings
;;;; (`SPC m a'), the signature of the call being typed, run and test (`SPC m r',
;;;; `SPC m t'), a header and its source (`SPC m s'), and the line length and
;;;; indent the project has written down.

(in-package :zemacs)

;;; ---------------------------------------------------------------------------
;;; Asking the server

(defun %ide-ask (method params callback)
  "Send METHOD about the live buffer and pass a result to CALLBACK. PARAMS go
beside the document's name; with none, the name is all that is sent. A buffer
shown to its server as something else (a notebook) is refused: edits to that
text are not edits to this one."
  (let* ((key (lsp-session-for-buffer)) (path (buffer-file-name))
         (document (and path (jobj "uri" (lsp-path-uri path)))))
    (if (or (null key) (gethash (major-mode) *lsp-views*))
        (message "no language server for this buffer")
        ;; Before the request, so the server answers about the text on screen.
        (progn
          (lsp-ensure)
          (rpc-request (%lsp-get key :conn) method
                       (if params (append (jobj "textDocument" document) params) document)
                       (lambda (result error)
                         (cond (error (message (format nil "lsp: ~a" (jget error "message"))))
                               ;; You have moved to another buffer meanwhile.
                               ((equal path (buffer-file-name)) (funcall callback result)))))))
    nil))

(defun %ide-format ()
  (let ((before (buffer-string)))
    (%ide-ask "textDocument/formatting"
              (jobj "options" (jobj "tabSize" (tab-width) "insertSpaces" t))
              (lambda (edits)
                (cond ((not (equal before (buffer-string)))
                       (message "format: the text changed meanwhile, try again"))
                      ((equal before (%lsp-edited before edits))
                       (message (if (and (null edits) (derived-mode-p 'python-mode)
                                         (not (%ide-ruff-p)))
                                    "format: no formatter here; M-x python-setup installs one"
                                    "format: nothing to change")))
                      (t (%lsp-edit-buffer (%lsp-edited before edits))
                         (message "formatted")))))))

(defun ide-format ()
  "Reformat this buffer: ruff for Python, clang-format for C and C++. `u' undoes
it. A C++ project with no `.clang-format' is asked about one first."
  (let ((path (buffer-file-name)))
    (if (and path (derived-mode-p 'c-mode) (null (%ide-find path '(".clang-format" "_clang-format"))))
        ;; clangd's own default indents by two whatever the file does, so a first
        ;; reformat without a style would touch every line.
        (let ((file (format nil "~a.clang-format" (lsp-project-root path))))
          (completing-read
           (format nil "No .clang-format. Write ~a (indent ~a, ~a columns)? "
                   file (tab-width) (fill-column))
           '("yes" "no, format in LLVM style")
           (lambda (answer)
             (when (equal answer "yes")
               (with-open-file (out file :direction :output :if-exists :error)
                 (format out "BasedOnStyle: LLVM~%IndentWidth: ~a~%AccessModifierOffset: -~a~%ColumnLimit: ~a~%"
                         (tab-width) (tab-width) (fill-column))))
             (when answer (%ide-format)))))
        (%ide-format)))
  nil)

(defun %ide-perform (action)
  "Carry out one CodeAction, or a bare Command."
  (let ((edit (jget action "edit")) (command (jget action "command")))
    (when edit (%lsp-apply-workspace-edit edit))
    (when command
      (let ((command (if (stringp command) action command)))
        (%ide-ask-command (jget command "command") (jget command "arguments"))))))

(defun %ide-ask-command (name arguments)
  (rpc-request (%lsp-get (lsp-session-for-buffer) :conn) "workspace/executeCommand"
               (jobj "command" name "arguments" (or arguments :empty-array))
               (lambda (result error)
                 (declare (ignore result))
                 (when error (message (format nil "lsp: ~a" (jget error "message")))))))

(defun ide-actions ()
  "Pick from the fixes and refactorings there are here, or for the selection."
  (let* ((text (buffer-string)) (region (region))
         (start (if region (%lsp-position-in text (car region)) (%lsp-point-position)))
         (end (if region (%lsp-position-in text (cdr region)) start))
         (first-line (jget start "line")) (last-line (jget end "line"))
         (here (remove-if-not (lambda (d)
                                (and (<= (or (jget d "range" "start" "line") 0) last-line)
                                     (>= (or (jget d "range" "end" "line") 0) first-line)))
                              (gethash (buffer-file-name) *lsp-raw-diagnostics*))))
    (%ide-ask "textDocument/codeAction"
              (jobj "range" (jobj "start" start "end" end)
                    "context" (jobj "diagnostics" (or here :empty-array)))
              (lambda (actions)
                (if (null actions)
                    (message "no fixes or refactorings here")
                    (flet ((title (action) (or (jget action "title") "")))
                      (completing-read
                       "Do: "
                       ;; Silencing a complaint is offered after mending it.
                       (stable-sort (mapcar #'title actions) #'<
                                    :key (lambda (title) (if (search "Disable" title) 1 0)))
                       (lambda (title)
                         (let ((action (find title actions :test #'equal :key #'title)))
                           (when action (%ide-perform action))))))))))
  nil)

(defun ide-other-file ()
  "Go between a C++ source file and its header."
  (%ide-ask "textDocument/switchSourceHeader" nil
            (lambda (uri)
              (if uri (find-file (lsp-uri-path uri)) (message "no matching header or source"))))
  nil)

;;; ---------------------------------------------------------------------------
;;; The signature of the call being typed

(defun %ide-signature-text (help)
  "The active signature of a `SignatureHelp', its active parameter in «»."
  (let* ((signatures (jget help "signatures"))
         (sig (or (nth (or (jget help "activeSignature") 0) signatures) (first signatures)))
         (label (jget sig "label"))
         (active (or (jget sig "activeParameter") (jget help "activeParameter") 0))
         (parameter (jget (nth active (jget sig "parameters")) "label"))
         ;; After the opening bracket: `f' is the first letter of `f(f)'.
         (at (and (stringp parameter) (plusp (length parameter))
                  (search parameter label :start2 (or (position #\( label) 0)))))
    (if at
        (concatenate 'string (subseq label 0 at) "«" parameter "»"
                     (subseq label (+ at (length parameter))))
        label)))

(defun ide-signature-maybe ()
  "After a `(' or `,' typed inside a call, show what it takes."
  (when (string= (evil-state) "insert")
    ;; Past blanks, because one frame's change can be `, ' and not just `,'.
    (let* ((before (string-right-trim " " (buffer-substring (line-start) (point))))
           (last (and (plusp (length before)) (char before (1- (length before))))))
      (cond ((and (member last '(#\( #\,))
                  (derived-mode-p 'prog-mode)
                  (jget (%lsp-get (lsp-session-for-buffer) :capabilities) "signatureHelpProvider"))
             (%ide-ask "textDocument/signatureHelp" (jobj "position" (%lsp-point-position))
                       (lambda (help)
                         (let ((text (%ide-signature-text help)))
                           (when text
                             (setf *lsp-signature-shown* t)
                             (status-message (substitute #\Space #\Newline text)))))))
            ((and *lsp-signature-shown* (eql last #\)))
             (setf *lsp-signature-shown* nil)
             (status-message ""))))))

(add-hook '*after-change-functions* 'ide-signature-maybe)

;;; ---------------------------------------------------------------------------
;;; Run and test

(defun %ide-output (name directory &rest words)
  "Run WORDS in the output pane called NAME, from DIRECTORY."
  (terminal (format nil "cd:~a" directory))
  (terminal (format nil "output:~a:~{~s~^ ~}" name words)))

(defun %ide-python (path)
  "The project's interpreter, or the one on $PATH."
  (let ((venv (%lsp-venv (lsp-project-root path))))
    (if venv (format nil "~abin/python" (%lsp-directory venv)) "python3")))

(defun %ide-compile (path)
  "The words that compile the live buffer's file, PATH, and the program they make."
  (let ((program (format nil "~a~a" (%expand-home "~/.zemacs.d/run/") (pathname-name path))))
    (values (append (if (derived-mode-p 'cpp-mode) '("c++" "-std=c++20") '("cc"))
                    (list "-g" "-Wall" "-Wextra" path "-o" program))
            program)))

(defun ide-run ()
  "Save this file and run it: Python with the project's interpreter, C and C++
compiled first. For a whole project's build use `SPC p c'."
  (let ((path (buffer-file-name)))
    (if (null path)
        (message "run: this buffer has no file")
        (let ((dir (directory-namestring path)) (name (pathname-name path)))
          (save-file)
          (cond ((derived-mode-p 'python-mode) (%ide-output name dir (%ide-python path) path))
                ((derived-mode-p 'c-mode)
                 (multiple-value-bind (words program) (%ide-compile path)
                   (ensure-directories-exist program)
                   ;; The paths are arguments and not part of the script, so no
                   ;; name a file can have is read by the shell.
                   (apply #'%ide-output name dir "/bin/sh" "-c" "\"$@\" && exec \"$0\""
                          program words)))
                (t (message "run: Python, C and C++ only"))))))
  nil)

(defun ide-test ()
  "Save, and run the project's Python tests with pytest."
  (let ((path (buffer-file-name)))
    (when path
      (save-file)
      (%ide-output "pytest" (lsp-project-root path) (%ide-python path)
                   "-m" "pytest" "-q")))
  nil)

;;; ---------------------------------------------------------------------------
;;; Ruff, beside pylsp

(defun %ide-pylsp ()
  "The pylsp this buffer's project runs, with links followed, or NIL.

One on $PATH counts only with a Python beside it. Starting a program passes over
a script whose interpreter is gone, which is what upgrading Homebrew's Python
makes of everything pipx installed, and takes the next; so must this, or it
answers for an environment that is not the one running."
  (let* ((path (buffer-file-name))
         (local (%lsp-program-for "pylsp" (if path (lsp-project-root path) "/"))))
    (if (find #\/ local)
        (truename local)
        (dolist (dir (split-string (or (ext:getenv "PATH") "") #\:))
          (let ((found (and (plusp (length dir))
                            (executable-find (concatenate 'string dir "/pylsp")))))
            (when (and found (probe-file (%ide-python-beside found)))
              (return found)))))))

(defun %ide-python-beside (program)
  (format nil "~apython3" (directory-namestring program)))

(defun %ide-ruff-p ()
  (let ((pylsp (%ide-pylsp)))
    (and pylsp (probe-file (merge-pathnames "ruff" (directory-namestring pylsp))) t)))

(defun python-setup ()
  "Install what checks and formats Python here: python-lsp-ruff, beside pylsp in
whatever environment pylsp is in, and pylsp itself when there is none."
  (let ((pylsp (%ide-pylsp)) (uv (executable-find "uv")))
    (cond ((and pylsp uv)
           (%ide-output "python-setup" "/" "uv" "pip" "install" "--python"
                        (%ide-python-beside pylsp) "python-lsp-ruff"))
          (pylsp
           (%ide-output "python-setup" "/" (%ide-python-beside pylsp)
                        "-m" "pip" "install" "python-lsp-ruff"))
          (uv (%ide-output "python-setup" "/" "uv" "tool" "install" "python-lsp-server"
                           "--with" "python-lsp-ruff"))
          (t (message "python-setup needs uv on $PATH — brew install uv"))))
  nil)

;;; ---------------------------------------------------------------------------
;;; The project's own line length and indent
;;;
;;; What `Enter' splits at should be what the project's formatter splits at.

(defun %ide-find (path names)
  "The nearest file called one of NAMES in PATH's directory or above it."
  (loop for dir = (%file-directory path) then (%parent-directory dir)
        while dir
        do (dolist (name names)
             (let ((file (concatenate 'string dir name)))
               (when (probe-file file) (return-from %ide-find file))))))

(defun %ide-number (file key)
  "The number after `KEY =' or `KEY:' at the start of a line of FILE."
  (ignore-errors
    (with-open-file (in file :external-format :utf-8)
      (loop for line = (read-line in nil) while line
            do (let ((n (length key)))
                 (when (and (> (length line) n) (string= key line :end2 n)
                            (find (char line n) " =:"))
                   (return (parse-integer (string-left-trim " =:" (subseq line n))
                                          :junk-allowed t))))))))

(defvar *ide-claims* nil
  "((MODE SETTING) . VALUE) for each claim this file has put in place of the
mode's own, with the value that was there, so that a project with no opinion
gets the mode's own back.")

(defun %ide-claim (mode setting value)
  "Claim SETTING for MODE while VALUE is a number; put back what was there when
it is not."
  (let* ((key (list mode setting)) (held (assoc key *ide-claims* :test #'equal))
         (own (assoc setting (gethash mode *mode-locals*))))
    (cond ((integerp value)
           (unless held (push (cons key own) *ide-claims*))
           (unless (and own (eql (cdr own) value)) (set-mode-local mode setting value)))
          (held
           (setf *ide-claims* (remove held *ide-claims*)
                 (gethash mode *mode-locals*)
                 (append (and (cdr held) (list (cdr held)))
                         (remove setting (gethash mode *mode-locals*) :key #'car)))
           (%refresh-settings)))))

(defun ide-project-style ()
  "Take the line length and indent of the project the live buffer is in."
  (let ((mode (major-mode)) (path (buffer-file-name)))
    (when path
      (cond ((equal mode "python-mode")
             (let ((file (%ide-find path '("ruff.toml" ".ruff.toml" "pyproject.toml"))))
               (%ide-claim mode 'fill-column (and file (%ide-number file "line-length")))))
            ((derived-mode-p 'c-mode)
             (let* ((file (%ide-find path '(".clang-format" "_clang-format")))
                    (columns (and file (%ide-number file "ColumnLimit"))))
               ;; Zero is clang-format's "no limit".
               (%ide-claim mode 'fill-column (if (eql columns 0) 400 columns))
               (%ide-claim mode 'tab-width (and file (%ide-number file "IndentWidth")))))))))

(add-hook '*buffer-switch-functions* 'ide-project-style)

;;; ---------------------------------------------------------------------------
;;; The modes

(defvar *c-mode-functions* nil
  "Functions called with no arguments when a buffer enters `c-mode' or
`cpp-mode'. As `*python-mode-functions*': push here, do not declare the mode
again.")

(define-derived-mode c-mode prog-mode
  (dolist (f *c-mode-functions*) (ignore-errors (funcall f))))
(define-derived-mode cpp-mode c-mode)

(add-hook '*python-mode-functions* 'ide-project-style)
(add-hook '*c-mode-functions* 'ide-project-style)

(defun ide-help ()
  "How to use the Python and C++ modes."
  (help "Python and C++"))

(dolist (mode '(python-mode c-mode))
  (loop for (key command) on '("f" "ide-format" "a" "ide-actions" "r" "ide-run" "?" "ide-help")
          by #'cddr
        do (define-mode-key mode (format nil "SPC m ~a" key) command)))
(define-mode-key 'python-mode "SPC m t" "ide-test")
(define-mode-key 'c-mode "SPC m s" "ide-other-file")

(when (boundp '*hidden-commands*)
  (dolist (n '("ide-signature-maybe" "ide-project-style"))
    (pushnew n *hidden-commands* :test #'string=)))

(when (fboundp 'which-key-describe)
  (loop for (command label) on
        '("ide-format" "Reformat" "ide-actions" "Fixes and refactorings"
          "ide-run" "Run this file" "ide-test" "Run the tests"
          "ide-other-file" "Header or source" "ide-help" "Help")
        by #'cddr
        do (which-key-describe command label)))
