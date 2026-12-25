" Runs the cases in real Vim and writes down what came out:
"   vim -u NONE -N -es -S record.vim -- cases.txt expected.txt
set autoindent shiftwidth=2 expandtab nojoinspaces nrformats= startofline
set noignorecase nosmartcase backspace=indent,eol,start nowrapscan wrapscan
set matchpairs=(:),{:},[:] clipboard= noswapfile
let s:named = '<\ze\c\%(esc\|cr\|tab\|bs\|del\|left\|right\|up\|down\|home\|end\|lt\|space\|c-.\)>'
let s:out = []
for s:case in readfile(argv(0))
  if s:case =~# '^#' || s:case ==# ''
    continue
  endif
  let [s:text, s:keys] = split(s:case, "\t", 1)
  enew!
  setlocal autoindent shiftwidth=2 expandtab
  for s:r in split('abcdefghijklmnopqrstuvwxyz0123456789-', '\zs')
    call setreg(s:r, [])
  endfor
  call setreg('"', [])
  let @/ = ''
  call setcharsearch({'char': ''})
  let s:old = &undolevels
  set undolevels=-1
  call setline(1, split(substitute(s:text, '\\n', "\n", 'g'), "\n", 1))
  let &undolevels = s:old
  call cursor(1, 1)
  let s:keys = substitute(escape(s:keys, '\"'), s:named, '\\<', 'g')
  silent! call feedkeys(eval('"' .. s:keys .. '"'), 'xt')
  let s:text = join(getline(1, '$'), "\n")
  let s:row = [s:text, line('.'), col('.'), getreg('"')]
  call add(s:out, join(map(s:row, {_, v -> substitute(substitute(v, '\\', '\\\\', 'g'), "\n", '\\n', 'g')}), "\t"))
endfor
call writefile(s:out, argv(1))
qall!
