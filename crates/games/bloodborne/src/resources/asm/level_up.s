movabs rdi, OFFSET level_up_struct
movabs rax, OFFSET fn_level_up
call rax
movabs rax, OFFSET world_chr_man
mov rax, QWORD PTR [rax]
test rax, rax
jz return
mov rax, QWORD PTR [rax+0x60]
test rax, rax
jz return
mov rax, QWORD PTR [rax+0x3b0]
mov rax, QWORD PTR [rax+0x20]
mov edi, DWORD PTR [rax+0xf8]
cmp edi, 0x0
jg return
mov DWORD PTR [rax+0xf8], 0x1
return:
ret