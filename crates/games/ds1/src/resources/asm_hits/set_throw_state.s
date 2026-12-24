# From AutoHitCounter, see LICENSE.AutoHitCounter.
or DWORD PTR [rbx+0x1dc], 0x200000
push rax
push rcx
mov rax, QWORD PTR [rbx+0x10]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0x10]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0x448]
test rax, rax
je exit
mov eax, DWORD PTR [rax+0x24]
mov rcx, QWORD PTR [rip+world_chr_man]
test rcx, rcx
je exit
mov rcx, QWORD PTR [rcx+0x68]
test rcx, rcx
je exit
cmp eax, DWORD PTR [rcx+0x8]
jne exit
mov BYTE PTR [rip+throw_flag], 0x1
exit:
pop rcx
pop rax
jmp resume
