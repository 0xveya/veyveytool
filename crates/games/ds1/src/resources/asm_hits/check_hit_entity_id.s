# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov rcx, QWORD PTR [rip+world_chr_man]
test rcx, rcx
je normal
mov rcx, QWORD PTR [rcx+0x68]
test rcx, rcx
je normal
cmp DWORD PTR [rcx+0x3e8], 0x0
je normal
cmp rcx, rdi
jne normal
cmp DWORD PTR [r8+0x3c], 0x13e2
je set_env_flag
cmp DWORD PTR [r8+0x3c], 0x13e3
jne normal
set_env_flag:
mov BYTE PTR [rip+env_death_flag], 0x1
call QWORD PTR [rax+0x468]
mov BYTE PTR [rip+env_death_flag], 0x0
jmp resume
normal:
mov rcx, rdi
call QWORD PTR [rax+0x468]
jmp resume
