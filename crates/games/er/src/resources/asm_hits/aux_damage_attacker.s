# From AutoHitCounter, see LICENSE.AutoHitCounter.
push rax
mov rax, QWORD PTR [rip+world_chr_man]
cmp rbx, QWORD PTR [rax+player_ins_offset]
jne skip
test rsi, rsi
je count_hit
cmp rsi, QWORD PTR [rax+player_ins_offset]
je skip
cmp DWORD PTR [rsi+0x60], 0xf4240
je skip
count_hit:
mov BYTE PTR [rip+aux_flag], 0x1
jmp exit
skip:
mov BYTE PTR [rip+aux_flag], 0x0
exit:
pop rax
mov rcx, QWORD PTR [rbx+0x190]
jmp resume
