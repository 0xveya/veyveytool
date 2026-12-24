# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov BYTE PTR [rip+aux_flag], 0x0
movzx eax, BYTE PTR [rax+0x156]
cmp QWORD PTR [rsp+0x10], 0x0
je early_exit
push rax
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0x68]
test rax, rax
je exit
cmp rax, QWORD PTR [rsp+0x10]
jne exit
cmp rax, QWORD PTR [rsp+0x18]
je exit
mov rax, QWORD PTR [rsp+0x18]
cmp DWORD PTR [rax+0xc8], 0x81269
je exit
mov BYTE PTR [rip+aux_flag], 0x1
exit:
pop rax
early_exit:
jmp resume
