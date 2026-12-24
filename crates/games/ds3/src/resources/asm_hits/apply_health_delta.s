# From AutoHitCounter, see LICENSE.AutoHitCounter.
cmp BYTE PTR [rip+throw_flag], 0x1
je skip_all
push rax
call player_dead
je skip
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je skip
mov rax, QWORD PTR [rax+0x80]
test rax, rax
je skip
mov rax, QWORD PTR [rax+modules]
test rax, rax
je skip
cmp rcx, QWORD PTR [rax+0x18]
jne skip
mov rax, QWORD PTR [rax+0x18]
mov eax, DWORD PTR [rax+0xd8]
add eax, edx
test eax, eax
jg skip
push rcx
push rdx
push r8
push r9
mov edx, 0x62b9700
mov rcx, QWORD PTR [rip+world_chr_man]
mov rcx, QWORD PTR [rcx+0x80]
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call has_sp_effect_id
mov rsp, rbp
pop rbp
pop r9
pop r8
pop rdx
pop rcx
test al, al
jne skip
inc DWORD PTR [rip+hits]
skip:
pop rax
skip_all:
mov rcx, QWORD PTR [rcx+0x8]
movzx edx, r8b
jmp resume
