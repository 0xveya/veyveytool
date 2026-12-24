# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov rcx, QWORD PTR [rbx+0x448]
test rcx, rcx
je exit
push rax
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je pop_exit
cmp rbx, QWORD PTR [rax+0x68]
jne pop_exit
cmp BYTE PTR [rcx+0x20], 0x6
je pop_exit
mov BYTE PTR [rip+throw_flag], 0x0
pop_exit:
pop rax
exit:
jmp resume
