" Quill syntax. Each kind of word has its own color.
if exists("b:current_syntax")
  finish
endif

syn keyword quillSay say
syn keyword quillWhen when else
syn keyword quillBind var set
syn match quillBind "^\s*\zsadd\ze[ \t]\+[A-Za-z_\"0-9(]"
syn keyword quillCheck check
syn keyword quillLogic and or not
syn keyword quillLoop for in
syn keyword quillList list
syn keyword quillRecord record
syn keyword quillOf of
syn keyword quillAt at
syn keyword quillAsk get sum with
syn match quillAsk "\<\(count\|first\)\ze\s\+of\>"
syn match quillAsk "\<bearer\ze\s\+of\>"
syn match quillAsk "\<average\ze\s\+\(\h\w*\s\+\)\?of\>"
syn match quillAsk "\<sorted\ze\s\+by\>"
syn match quillAsk "\%(\<\%(say\|in\|of\|return\)\s\+\)\@<!\%([A-Za-z0-9_)\"]\s\+\)\@<=\<sorted\>\ze\s*\%($\|--\|[),}]\)"
syn match quillText "\<\(trim\|uppercase\|lowercase\|join\|replace\)\ze[ \t]\+[A-Za-z_\"0-9]"
syn match quillText "\<length\ze\s\+of\>"
syn match quillText "[A-Za-z0-9_\")][ \t]\+\zscontains\ze[ \t]\+[^ \t=]"
syn match quillText "\<\(starts\|ends\)\s\+with\>"
syn keyword quillFn fn return
syn keyword quillMaybe maybe found missing
syn keyword quillFail fails fail on try transaction
syn keyword quillContract require ensure
syn keyword quillRule where type as
syn match quillRule "\%(\<\%(where\|and\|or\|not\)\s\+\)\@<=it\>"
syn match quillRule "\<type\s\+\u\w*\s\+\zsis\s\+one\>"
syn keyword quillMoney round split convert
syn match quillChance "\<\(random\|hash\|seed\)\ze[ \t]\+[A-Za-z_\"0-9\-]"
syn match quillChance "\<pick\ze[ \t]\+from\>"
syn keyword quillClock today now
syn match quillClock "\<\(date\|time\)\ze[ \t]\+\""
syn match quillClock "\d[ \t]\+\zs\(seconds\=\|minutes\=\|hours\=\|days\=\|weeks\=\|months\=\|years\=\)\>"
syn match quillClock "\<\(days\|hours\|minutes\|seconds\)[ \t]\+between\>"
syn keyword quillModule bring route respond
syn keyword quillPermit permit allow
syn keyword quillAskModel ask
syn match quillResult "\(\<ensure\>.*\)\@<=\<result\>"
syn keyword quillTruth true false
syn match quillComment "--.*$" contains=@NoSpell
syn match quillExample "---\s\+example:"
syn region quillString start='"' skip='\\.' end='"' contains=quillEscape,quillInterpolation
syn region quillString start='"""' end='"""' contains=quillEscape,quillInterpolation
syn match quillEscape "\\." contained
syn region quillInterpolation start="{" end="}" contained contains=quillField,quillSay,quillWhen,quillBind,quillCheck,quillLogic,quillLoop,quillList,quillRecord,quillOf,quillAt,quillAsk,quillText,quillFn,quillMaybe,quillFail,quillContract,quillRule,quillMoney,quillChance,quillClock,quillModule,quillPermit,quillAskModel,quillTruth,quillNumber,quillOperator
syn match quillNumber "\<\d\+\(\.\d\+\)\?"
" A field may have any name: event.type, type: text, type = "paid". A keyword wins over a
" match that starts at the same place, so these start one character earlier.
syn match quillField "[A-Za-z0-9_)]\@1<=\.\h\w*"
syn match quillField "[ \t]\h\w*\ze[ \t]*\(:\|==\@!\)"
syn match quillOperator "->\|==\|!=\|<=\|>=\|[=+\-*/%<>]"

if &background == "light"
  hi def QuillSay guifg=#C45C12 ctermfg=166
  hi def QuillWhen guifg=#1D408A ctermfg=25
  hi def QuillTruth guifg=#157A42 ctermfg=28
  hi def QuillBind guifg=#6E4A96 ctermfg=97
  hi def QuillCheck guifg=#9A3D6A ctermfg=132
  hi def QuillLogic guifg=#0F6E68 ctermfg=23
  hi def QuillLoop guifg=#5A6A14 ctermfg=58
  hi def QuillList guifg=#8C4E32 ctermfg=94
  hi def QuillRecord guifg=#3E5C32 ctermfg=65
  hi def QuillOf guifg=#8A5A00 ctermfg=136
  hi def QuillAt guifg=#5C2E9A ctermfg=55
  hi def QuillAsk guifg=#15556A ctermfg=23
  hi def QuillText guifg=#3A44A0 ctermfg=61
  hi def QuillFn guifg=#8A3D78 ctermfg=90
  hi def QuillMaybe guifg=#A85A38 ctermfg=130
  hi def QuillFail guifg=#A33B3B ctermfg=131
  hi def QuillContract guifg=#7A5A20 ctermfg=94
  hi def QuillRule guifg=#1A5270 ctermfg=24
  hi def QuillMoney guifg=#2E7A5C ctermfg=29
  hi def QuillChance guifg=#9A4E28 ctermfg=94
  hi def QuillClock guifg=#3E6A1E ctermfg=64
  hi def QuillModule guifg=#3D5270 ctermfg=60
  hi def QuillPermit guifg=#8C4E20 ctermfg=94
  hi def QuillAskModel guifg=#8E2C8A ctermfg=90
  hi def QuillNumber guifg=#9A4A12 ctermfg=130
  hi def QuillString guifg=#6B3A22 ctermfg=94
  hi def QuillName guifg=#1C1916 ctermfg=234
  hi def QuillComment guifg=#8A8175 ctermfg=244
  hi def QuillOperator guifg=#5C4632 ctermfg=58
  hi def QuillEscape guifg=#C45C12 ctermfg=166
else
  hi def QuillSay guifg=#F0A35E ctermfg=215
  hi def QuillWhen guifg=#7EAEF5 ctermfg=111
  hi def QuillTruth guifg=#5ECA8C ctermfg=78
  hi def QuillBind guifg=#C9A6F2 ctermfg=183
  hi def QuillCheck guifg=#F0A0B4 ctermfg=218
  hi def QuillLogic guifg=#5EC4C0 ctermfg=73
  hi def QuillLoop guifg=#C6D86A ctermfg=149
  hi def QuillList guifg=#D4896A ctermfg=173
  hi def QuillRecord guifg=#A8C5A0 ctermfg=151
  hi def QuillOf guifg=#E8C547 ctermfg=221
  hi def QuillAt guifg=#B07CFF ctermfg=141
  hi def QuillAsk guifg=#6EC1D6 ctermfg=80
  hi def QuillText guifg=#949CF5 ctermfg=111
  hi def QuillFn guifg=#E8A0D4 ctermfg=182
  hi def QuillMaybe guifg=#F0B090 ctermfg=180
  hi def QuillFail guifg=#E08A8A ctermfg=174
  hi def QuillContract guifg=#C8A06A ctermfg=179
  hi def QuillRule guifg=#6AA8C8 ctermfg=74
  hi def QuillMoney guifg=#8FD3B5 ctermfg=115
  hi def QuillChance guifg=#E6A07A ctermfg=173
  hi def QuillClock guifg=#8DBF6A ctermfg=107
  hi def QuillModule guifg=#A8C0D8 ctermfg=152
  hi def QuillPermit guifg=#C47848 ctermfg=173
  hi def QuillAskModel guifg=#E57BE0 ctermfg=170
  hi def QuillNumber guifg=#E7C98A ctermfg=222
  hi def QuillString guifg=#F3E6D0 ctermfg=224
  hi def QuillName guifg=#F7F1E8 ctermfg=230
  hi def QuillComment guifg=#9A9186 ctermfg=245
  hi def QuillOperator guifg=#B7A898 ctermfg=144
  hi def QuillEscape guifg=#FFBE7A ctermfg=222
endif

hi def link quillSay QuillSay
hi def link quillWhen QuillWhen
hi def link quillTruth QuillTruth
hi def link quillBind QuillBind
hi def link quillCheck QuillCheck
hi def link quillExample QuillCheck
hi def link quillLogic QuillLogic
hi def link quillLoop QuillLoop
hi def link quillList QuillList
hi def link quillRecord QuillRecord
hi def link quillOf QuillOf
hi def link quillAt QuillAt
hi def link quillAsk QuillAsk
hi def link quillText QuillText
hi def link quillFn QuillFn
hi def link quillMaybe QuillMaybe
hi def link quillFail QuillFail
hi def link quillContract QuillContract
hi def link quillResult QuillContract
hi def link quillRule QuillRule
hi def link quillMoney QuillMoney
hi def link quillChance QuillChance
hi def link quillClock QuillClock
hi def link quillModule QuillModule
hi def link quillPermit QuillPermit
hi def link quillAskModel QuillAskModel
hi def link quillNumber QuillNumber
hi def link quillString QuillString
hi def link quillEscape QuillEscape
hi def link quillInterpolation QuillOperator
hi def link quillComment QuillComment
hi def link quillOperator QuillOperator
hi def link quillField QuillName

let b:current_syntax = "quill"
