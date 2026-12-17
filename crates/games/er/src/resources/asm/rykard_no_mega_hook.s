mov rcx, QWORD PTR [rcx+0x8]
cmp edx, 0x2ea5
jne normal
xor rcx, rcx
normal:
test rcx, rcx
jmp OFFSET hook_loc
