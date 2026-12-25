;;; quill.el --- Quill coloring and mistakes for Emacs -*- lexical-binding: t; -*-

;; Each kind of word has its own color.
;; Mistakes come from `quill lsp`, the same check every other editor uses.

(defgroup quill nil "Quill." :group 'languages)

(defface quill-say
  '((((background light)) :foreground "#C45C12")
    (t :foreground "#F0A35E"))
  "say." :group 'quill)
(defface quill-when
  '((((background light)) :foreground "#1D408A")
    (t :foreground "#7EAEF5"))
  "when and else." :group 'quill)
(defface quill-truth
  '((((background light)) :foreground "#157A42")
    (t :foreground "#5ECA8C"))
  "true and false." :group 'quill)
(defface quill-bind
  '((((background light)) :foreground "#6E4A96")
    (t :foreground "#C9A6F2"))
  "var, set, and add." :group 'quill)
(defface quill-check
  '((((background light)) :foreground "#9A3D6A")
    (t :foreground "#F0A0B4"))
  "check and examples." :group 'quill)
(defface quill-logic
  '((((background light)) :foreground "#0F6E68")
    (t :foreground "#5EC4C0"))
  "and, or, and not." :group 'quill)
(defface quill-loop
  '((((background light)) :foreground "#5A6A14")
    (t :foreground "#C6D86A"))
  "for and in." :group 'quill)
(defface quill-list
  '((((background light)) :foreground "#8C4E32")
    (t :foreground "#D4896A"))
  "list." :group 'quill)
(defface quill-record
  '((((background light)) :foreground "#3E5C32")
    (t :foreground "#A8C5A0"))
  "record." :group 'quill)
(defface quill-of
  '((((background light)) :foreground "#8A5A00")
    (t :foreground "#E8C547"))
  "of." :group 'quill)
(defface quill-at
  '((((background light)) :foreground "#5C2E9A")
    (t :foreground "#B07CFF"))
  "at." :group 'quill)
(defface quill-ask
  '((((background light)) :foreground "#15556A")
    (t :foreground "#6EC1D6"))
  "get, sum, with, count, first, average, and sorted: asking for data." :group 'quill)
(defface quill-text
  '((((background light)) :foreground "#3A44A0")
    (t :foreground "#949CF5"))
  "trim, uppercase, lowercase, length, contains, starts with, ends with, join, and replace: text tools." :group 'quill)
(defface quill-fn
  '((((background light)) :foreground "#8A3D78")
    (t :foreground "#E8A0D4"))
  "fn and return." :group 'quill)
(defface quill-maybe
  '((((background light)) :foreground "#A85A38")
    (t :foreground "#F0B090"))
  "maybe, found, and missing." :group 'quill)
(defface quill-fail
  '((((background light)) :foreground "#A33B3B")
    (t :foreground "#E08A8A"))
  "fails, fail, on, transaction, and try." :group 'quill)
(defface quill-contract
  '((((background light)) :foreground "#7A5A20")
    (t :foreground "#C8A06A"))
  "require, ensure, and result inside ensure." :group 'quill)
(defface quill-rule
  '((((background light)) :foreground "#1A5270")
    (t :foreground "#6AA8C8"))
  "where, type, and is one of: a range, the records to keep, a kind of record, a choice." :group 'quill)
(defface quill-money
  '((((background light)) :foreground "#2E7A5C")
    (t :foreground "#8FD3B5"))
  "round, split, and convert: money that never loses a cent." :group 'quill)
(defface quill-chance
  '((((background light)) :foreground "#9A4E28")
    (t :foreground "#E6A07A"))
  "random, pick, hash, and seed: a draw, a fingerprint, a fixed seed for tests." :group 'quill)
(defface quill-clock
  '((((background light)) :foreground "#3E6A1E")
    (t :foreground "#8DBF6A"))
  "today, now, date and time before text, units after a number, and between: time passing." :group 'quill)
(defface quill-module
  '((((background light)) :foreground "#3D5270")
    (t :foreground "#A8C0D8"))
  "bring, route, and respond: other files, Quill modules, and web routes." :group 'quill)
(defface quill-permit
  '((((background light)) :foreground "#8C4E20")
    (t :foreground "#C47848"))
  "permit and allow: what a program may touch, and who may call it." :group 'quill)
(defface quill-ask-model
  '((((background light)) :foreground "#8E2C8A")
    (t :foreground "#E57BE0"))
  "ask: a question for an AI model." :group 'quill)
(defface quill-string
  '((((background light)) :foreground "#6B3A22")
    (t :foreground "#F3E6D0"))
  "Text." :group 'quill)
(defface quill-number
  '((((background light)) :foreground "#9A4A12")
    (t :foreground "#E7C98A"))
  "Numbers." :group 'quill)
(defface quill-comment
  '((((background light)) :foreground "#8A8175")
    (t :foreground "#9A9186"))
  "Comments." :group 'quill)

(defvar quill-font-lock
  '(("--.*" . 'quill-comment)
    ("---[ \t]+example:" . 'quill-check)
    ;; A field may have any name: event.type, type: text, type = "paid".
    ("[[:alnum:]_)]\\.\\([[:alpha:]_][[:alnum:]_]*\\)" 1 'default)
    ("\\b\\([[:alpha:]_][[:alnum:]_]*\\)[ \t]*\\(?::\\|=\\(?:[^=]\\|$\\)\\)" 1 'default)
    ("\\b\\(say\\)\\b" . 'quill-say)
    ("\\b\\(when\\|else\\)\\b" . 'quill-when)
    ("\\b\\(var\\|set\\)\\b" . 'quill-bind)
    ("^[ \t]*\\(add\\)[ \t]+[A-Za-z_\"0-9(]" 1 'quill-bind)
    ("\\b\\(check\\)\\b" . 'quill-check)
    ("\\b\\(and\\|or\\|not\\)\\b" . 'quill-logic)
    ("\\b\\(for\\|in\\)\\b" . 'quill-loop)
    ("\\b\\(list\\)\\b" . 'quill-list)
    ("\\b\\(record\\)\\b" . 'quill-record)
    ("\\b\\(of\\)\\b" . 'quill-of)
    ("\\b\\(at\\)\\b" . 'quill-at)
    ("\\b\\(trim\\|uppercase\\|lowercase\\|join\\|replace\\)[ \t]+[A-Za-z_\"0-9]" 1 'quill-text)
    ("\\b\\(length\\)[ \t]+of\\b" 1 'quill-text)
    ("[A-Za-z0-9_\")][ \t]+\\(contains\\)[ \t]+[^ \t\n=]" 1 'quill-text)
    ("\\b\\(\\(?:starts\\|ends\\)[ \t]+with\\)\\b" 1 'quill-text)
    ("\\b\\(get\\|sum\\|with\\)\\b" . 'quill-ask)
    ("\\b\\(count\\|first\\)[ \t]+of\\b" 1 'quill-ask)
    ("\\b\\(bearer\\)[ \t]+of\\b" 1 'quill-ask)
    ("\\b\\(average\\)[ \t]+\\(?:[A-Za-z_][A-Za-z0-9_]*[ \t]+\\)?of\\b" 1 'quill-ask)
    ("\\b\\(sorted\\)[ \t]+by\\b" 1 'quill-ask)
    ("[A-Za-z0-9_\")][ \t]+\\(sorted\\)[ \t]*\\(?:$\\|--\\|[),}]\\)" 1 'quill-ask)
    ("\\b\\(fn\\|return\\)\\b" . 'quill-fn)
    ("\\b\\(maybe\\|found\\|missing\\)\\b" . 'quill-maybe)
    ("\\b\\(fails\\|fail\\|on\\|try\\|transaction\\)\\b" . 'quill-fail)
    ("\\b\\(require\\|ensure\\)\\b" . 'quill-contract)
    ("\\b\\(where\\|type\\|as\\)\\b" . 'quill-rule)
    ("\\b\\(?:where\\|and\\|or\\|not\\)[ \t]+\\(it\\)\\b" 1 'quill-rule)
    ("\\btype[ \t]+[A-Z][A-Za-z0-9_]*[ \t]+\\(is[ \t]+one\\)\\b" 1 'quill-rule)
    ("\\b\\(round\\|split\\|convert\\)\\b" . 'quill-money)
    ("\\b\\(random\\|hash\\|seed\\)[ \t]+[A-Za-z_\"0-9\\-]" 1 'quill-chance)
    ("\\b\\(pick\\)[ \t]+from\\b" 1 'quill-chance)
    ("\\b\\(today\\|now\\)\\b" . 'quill-clock)
    ("\\b\\(date\\|time\\)[ \t]+\"" 1 'quill-clock)
    ("[0-9][ \t]+\\(\\(?:second\\|minute\\|hour\\|day\\|week\\|month\\|year\\)s?\\)\\b" 1 'quill-clock)
    ("\\b\\(\\(?:days\\|hours\\|minutes\\|seconds\\)[ \t]+between\\)\\b" 1 'quill-clock)
    ("\\b\\(bring\\|route\\|respond\\)\\b" . 'quill-module)
    ("\\b\\(permit\\|allow\\)\\b" . 'quill-permit)
    ("\\b\\(ask\\)\\b" . 'quill-ask-model)
    ("\\bensure\\b" ("\\bresult\\b" nil nil (0 'quill-contract)))
    ("\\b\\(true\\|false\\)\\b" . 'quill-truth)
    ("\\b[0-9]+\\(\\.[0-9]+\\)?\\b" . 'quill-number)
    ("\"\\(\\\\.\\|[^\"]\\)*\"" . 'quill-string)))

;;;###autoload
(define-derived-mode quill-mode prog-mode "Quill"
  "A major mode for Quill."
  (setq font-lock-defaults '(quill-font-lock))
  (setq-local comment-start "-- ")
  (setq-local indent-tabs-mode nil)
  (setq-local tab-width 2)
  (when (and (executable-find "quill") (fboundp 'eglot-ensure))
    (eglot-ensure)))

;;;###autoload
(add-to-list 'auto-mode-alist '("\\.quill\\'" . quill-mode))
;;;###autoload
(add-to-list 'auto-mode-alist '("\\.ql\\'" . quill-mode))

(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs '(quill-mode . ("quill" "lsp"))))

(provide 'quill)
;;; quill.el ends here
