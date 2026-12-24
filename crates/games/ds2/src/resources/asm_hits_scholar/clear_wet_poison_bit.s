# From AutoHitCounter, see LICENSE.AutoHitCounter.
and BYTE PTR [rdx+rbp*1+0x120], al
cmp BYTE PTR [rip+wet_poison_flag], 0x0
je early_exit
push rax
mov rax, QWORD PTR [rip+game_manager_imp]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0xd0]
test rax, rax
je exit
cmp BYTE PTR [rdi+0x50], 0xb
jne exit
push rdi
mov rdi, QWORD PTR [rdi+0x60]
cmp rax, QWORD PTR [rdi+0x8]
pop rdi
jne exit
mov BYTE PTR [rip+wet_poison_flag], 0x0
exit:
pop rax
early_exit:
jmp resume
