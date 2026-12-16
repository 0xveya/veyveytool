cmp BYTE PTR [r8 + 0x296d], 0x0
push r8
movabs r8, OFFSET saved_ptr_loc
mov QWORD PTR [r8], rbx
pop r8
jmp OFFSET hook_loc