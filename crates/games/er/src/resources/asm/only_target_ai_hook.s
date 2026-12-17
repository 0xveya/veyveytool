push rax
push rdx
mov rax, QWORD PTR [rcx+0x10]
movabs rdx, OFFSET target_ptr_loc
cmp rax, QWORD PTR [rdx]
pop rdx
pop rax
jne skip
mov QWORD PTR [rsp+0x8], rbx
jmp OFFSET hook_loc
skip:
xor al, al
ret
