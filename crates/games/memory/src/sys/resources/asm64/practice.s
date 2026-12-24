sub rsp, 0x28
movabs rcx, OFFSET arg0
movabs rdx, OFFSET arg1
movabs r8, OFFSET arg2
movabs r9, OFFSET arg3
movabs rax, OFFSET arg4
mov QWORD PTR [rsp+0x20], rax
movabs rax, OFFSET function
call rax
add rsp, 0x28
ret
