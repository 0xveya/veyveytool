# From AutoHitCounter, see LICENSE.AutoHitCounter. The drain ticks all the
# time, so its ticks are counted apart and the reader turns them into hits.
jbe resume
mulss xmm6, xmm0
cmp DWORD PTR [rbx+0x60], 0x2e83
jne skip
push rax
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0x80]
test rax, rax
je exit
cmp rsi, QWORD PTR [rax+0x11c8]
jne exit
inc DWORD PTR [rip+drains]
exit:
pop rax
skip:
jmp resume
