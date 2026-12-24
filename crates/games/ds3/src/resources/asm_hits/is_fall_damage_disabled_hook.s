# From AutoHitCounter, see LICENSE.AutoHitCounter.
call is_fall_damage_disabled
push rax
push rbx
mov rbx, QWORD PTR [rip+world_chr_man]
test rbx, rbx
je exit
mov rbx, QWORD PTR [rbx+0x80]
test rbx, rbx
je exit
cmp rbx, QWORD PTR [rsi+0x8]
jne exit
test al, al
je material_blocked
cmp BYTE PTR [rip+fall_counted_flag], 0x1
je exit
# 20 metres; positive floats compare like integers.
cmp DWORD PTR [rip+stored_height], 0x41a00000
jle exit
push rcx
push rdx
mov rcx, rbx
mov edx, 0xfd2
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call has_sp_effect_id
mov rsp, rbp
pop rbp
test al, al
jne sp_exit
mov rcx, rbx
mov edx, 0xfdc
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call has_sp_effect_id
mov rsp, rbp
pop rbp
test al, al
jne sp_exit
mov rcx, rbx
mov edx, 0xfe6
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call has_sp_effect_id
mov rsp, rbp
pop rbp
test al, al
jne sp_exit
mov rcx, rbx
mov edx, 0xff0
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call has_sp_effect_id
mov rsp, rbp
pop rbp
test al, al
jne sp_exit
mov BYTE PTR [rip+fall_counted_flag], 0x1
inc DWORD PTR [rip+hits]
sp_exit:
mov BYTE PTR [rip+fall_counted_flag], 0x1
pop rdx
pop rcx
jmp exit
material_blocked:
# 20 metres; positive floats compare like integers.
cmp DWORD PTR [rip+stored_height], 0x41a00000
jle exit
mov BYTE PTR [rip+fall_counted_flag], 0x1
exit:
pop rbx
pop rax
jmp resume
