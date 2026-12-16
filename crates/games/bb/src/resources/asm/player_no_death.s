cmp esi, 0x1
jge return
push rax
movabs rax, OFFSET world_chr_man
mov rax, QWORD PTR [rax]
mov rax, QWORD PTR [rax + 0x60]
cmp rax, QWORD PTR [rdi]
pop rax
jne return
mov esi, 0x1
return:
mov r8d, DWORD PTR [rdi + 0x8]
test esi, esi
jmp OFFSET hook_loc