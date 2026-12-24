# From AutoHitCounter, see LICENSE.AutoHitCounter.
push rax
call player_dead
je skip
mov rax, QWORD PTR [rip+world_chr_man]
cmp rdx, QWORD PTR [rax+0x80]
jne skip
test r8, r8
je set_check_proc_flag
cmp r8, QWORD PTR [rax+0x80]
jne set_check_proc_flag
cmp r9d, 0x13ed
jne skip
set_check_proc_flag:
mov BYTE PTR [rip+aux_flag], 0x1
jmp exit
skip:
mov BYTE PTR [rip+aux_flag], 0x0
exit:
pop rax
mov r11, rsp
mov QWORD PTR [r11+0x8], rcx
jmp resume
