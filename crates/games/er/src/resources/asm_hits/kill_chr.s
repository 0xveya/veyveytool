# From AutoHitCounter, see LICENSE.AutoHitCounter.
push rax
call player_dead
je exit
mov rax, QWORD PTR [rip+world_chr_man]
cmp rcx, QWORD PTR [rax+player_ins_offset]
jne exit
inc DWORD PTR [rip+hits]
exit:
pop rax
mov rbx, rcx
mov rcx, QWORD PTR [rcx+0x190]
jmp resume
