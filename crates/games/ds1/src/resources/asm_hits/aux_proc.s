# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov r8d, DWORD PTR [rbx+0x434]
cmp BYTE PTR [rip+aux_flag], 0x0
je early_exit
push rax
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0x68]
test rax, rax
je exit
cmp rax, rbx
jne exit
test BYTE PTR [rax+0x948], 0xf
je exit
inc DWORD PTR [rip+hits]
exit:
pop rax
early_exit:
jmp resume
