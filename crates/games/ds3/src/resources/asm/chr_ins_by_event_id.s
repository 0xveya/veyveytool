sub rsp, 0x28
lea rcx, [rsp+0x24]
mov DWORD PTR [rcx], OFFSET event_id
movabs rax, OFFSET fn_chr_ins
call rax
movabs rcx, OFFSET looked_up
mov QWORD PTR [rcx], rax
add rsp, 0x28
ret