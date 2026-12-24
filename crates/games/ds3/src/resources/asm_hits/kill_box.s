# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov rbx, rcx
xor edx, edx
push rax
call player_dead
pop rax
je exit
push rcx
mov rcx, QWORD PTR [rip+world_chr_man]
cmp rax, QWORD PTR [rcx+0x80]
pop rcx
jne exit
inc DWORD PTR [rip+hits]
exit:
jmp resume
