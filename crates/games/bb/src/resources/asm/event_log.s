movabs r8, OFFSET write_index
mov eax, DWORD PTR [r8]
mov r10d, eax
imul eax, eax, 0x5
movabs r11, OFFSET buffer
add r11, rax
mov DWORD PTR [r11], esi
test edx, edx
setne BYTE PTR [r11+0x4]
inc r10d
and r10d, 0x1ff
mov DWORD PTR [r8], r10d
mov r8d, edx
mov ecx, DWORD PTR [rdi+0x1c]
jmp OFFSET return_offset