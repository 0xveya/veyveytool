# From AutoHitCounter, see LICENSE.AutoHitCounter.
or BYTE PTR [rbx+set_throw_state_flag], 0x20
push rax
call player_dead
je exit
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0x80]
test rax, rax
je exit
mov rax, QWORD PTR [rax+modules]
test rax, rax
je exit
cmp rdi, QWORD PTR [rax+0x98]
jne exit
mov BYTE PTR [rip+throw_flag], 0x1
exit:
pop rax
jmp resume
