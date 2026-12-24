# From AutoHitCounter, see LICENSE.AutoHitCounter.
push rax
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je skip
mov rax, QWORD PTR [rax+0x80]
test rax, rax
je skip
cmp QWORD PTR [rdi], rax
jne skip
movss DWORD PTR [rip+stored_height], xmm6
# 20 metres; positive floats compare like integers.
cmp DWORD PTR [rip+stored_height], 0x41a00000
jg skip
mov BYTE PTR [rip+fall_counted_flag], 0x0
skip:
pop rax
mulss xmm6, DWORD PTR [rip+float100]
jmp resume
