# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov QWORD PTR [rsp+0x40], rdi
push rax
movabs rax, OFFSET fall_damage_return
cmp QWORD PTR [rsp+0x30], rax
je process
cmp BYTE PTR [rip+env_death_flag], 0x0
je next
movabs rax, OFFSET env_death_return
cmp QWORD PTR [rsp+0x30], rax
je process
next:
movabs rax, OFFSET aux_death_return
cmp QWORD PTR [rsp+0x30], rax
jne exit
process:
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je exit
cmp rbx, QWORD PTR [rax+0x68]
jne exit
inc DWORD PTR [rip+hits]
exit:
pop rax
jmp resume
