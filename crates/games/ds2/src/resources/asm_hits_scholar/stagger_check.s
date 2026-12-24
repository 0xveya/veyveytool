# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov BYTE PTR [r14+0x17], cl
mov rax, QWORD PTR [rdi+0x8]
cmp cl, 0x2
jne early_exit
push rax
mov rax, QWORD PTR [rip+game_manager_imp]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0xd0]
test rax, rax
je exit
cmp rax, QWORD PTR [rbx+0x8]
jne exit
cmp QWORD PTR [rbp+0x0], 0x0
je exit
inc DWORD PTR [rip+hits]
exit:
pop rax
early_exit:
jmp resume
