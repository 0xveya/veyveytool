push rax
movabs rax, OFFSET saved_target
mov rax, QWORD PTR [rax]
test rax, rax
je skip
cmp rcx, QWORD PTR [rax+0x50]
jne skip
pop rax
mov QWORD PTR [rsp+0x8], rbx
jmp OFFSET return_offset
skip:
pop rax
xor eax, eax
ret
