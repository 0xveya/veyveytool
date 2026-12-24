# From AutoHitCounter, see LICENSE.AutoHitCounter.
movaps XMMWORD PTR [rsp+0x40], xmm6
push rbx
mov rbx, QWORD PTR [rip+world_chr_man]
test rbx, rbx
je exit
cmp rax, QWORD PTR [rbx+0x80]
jne exit
mov BYTE PTR [rip+throw_flag], 0x0
exit:
pop rbx
jmp resume
