# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov edi, 0x1
push rax
call player_dead
je early_exit
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je early_exit
mov rax, QWORD PTR [rax+player_ins_offset]
test rax, rax
je early_exit
mov rax, QWORD PTR [rax+0x190]
test rax, rax
je early_exit
cmp rbp, QWORD PTR [rax+0x98]
jne early_exit
test BYTE PTR [r14+0x267], 0x10
je early_exit
mov BYTE PTR [rip+throw_flag], 0x1
cmp BYTE PTR [rip+throw_transition_flag], 0x1
jne early_exit
mov BYTE PTR [rip+throw_transition_flag], 0x0
inc DWORD PTR [rip+hits]
early_exit:
pop rax
jmp resume
