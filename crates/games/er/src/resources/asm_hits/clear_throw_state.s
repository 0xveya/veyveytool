# From AutoHitCounter, see LICENSE.AutoHitCounter.
push rbx
sub rsp, 0x30
push rax
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je exit
mov rax, QWORD PTR [rax+player_ins_offset]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0x190]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0x88]
test rax, rax
je exit
cmp rcx, QWORD PTR [rax+0x10]
jne exit
mov BYTE PTR [rip+throw_flag], 0x0
exit:
pop rax
jmp resume
