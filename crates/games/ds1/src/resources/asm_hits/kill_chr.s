# From AutoHitCounter, see LICENSE.AutoHitCounter.
push rax
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je exit
cmp rcx, QWORD PTR [rax+0x68]
jne exit
inc DWORD PTR [rip+hits]
exit:
pop rax
.long original
.byte 0x90
jmp resume
