# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov BYTE PTR [rip+env_death_flag], 0x0
cmp BYTE PTR [rip+throw_flag], 0x1
je skip_all
push rax
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0x68]
test rax, rax
je exit
cmp DWORD PTR [rax+0x3e8], 0x0
je exit
cmp rcx, rax
jne exit
cmp rdx, rax
je exit
test rdx, rdx
je null_attacker
cmp DWORD PTR [rdx+0xc8], 0x81269
je exit
null_attacker:
cmp DWORD PTR [r8+0x3c], 0x1388
je set_env_flag
cmp DWORD PTR [r8+0x3c], 0x13e2
je set_env_flag
cmp DWORD PTR [r8+0x3c], 0x13e3
je set_env_flag
cmp DWORD PTR [r8], 0x0
jg count
cmp DWORD PTR [r8+0x4], 0x0
jg count
cmp DWORD PTR [r8+0x8], 0x0
jg count
cmp DWORD PTR [r8+0xc], 0x0
jg count
movzx eax, BYTE PTR [r8+0x1c]
dec eax
cmp eax, 0xa
ja exit
count:
inc DWORD PTR [rip+hits]
jmp exit
set_env_flag:
mov BYTE PTR [rip+env_death_flag], 0x1
exit:
pop rax
skip_all:
mov QWORD PTR [rsp+0x10], rbp
jmp resume
