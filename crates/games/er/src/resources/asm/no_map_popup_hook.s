push rcx
push rdx
push r8
push r9
push rax
movabs rcx, OFFSET virt_mem_flag
mov rcx, QWORD PTR [rcx]
mov rdx, QWORD PTR [rsp+0x70]
mov edx, DWORD PTR [rdx+0x18]
xor r8d, r8d
movabs rax, OFFSET fn_set_event
sub rsp, 0x28
call rax
add rsp, 0x28
pop rax
pop r9
pop r8
pop rdx
pop rcx
jmp OFFSET hook_loc
