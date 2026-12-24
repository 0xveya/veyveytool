# Copies every hit the game works out into a ring of 8 slots, 4 in each of two
# pages. Runs near the end of the damage function, in place of its
# `mov r14, [rsp+0x50]`. There, rdi is the victim's damage module, rbx the
# hit's record, rbp the attacker if it is a character (else 0), r14b the
# function's fourth argument and r15b whether the victim was already dead.
# The game sets every volatile register and flag again before it reads them.
movabs r8, OFFSET count_loc
mov eax, 1
lock xadd QWORD PTR [r8], rax
mov ecx, eax
and ecx, 0x3
imul ecx, ecx, 0x380
movabs r9, OFFSET first_page
movabs r10, OFFSET second_page
test al, 0x4
cmovnz r9, r10
add r9, rcx
# +0x00: the hit's number + 1, or 0 while the slot is written.
mov QWORD PTR [r9], 0
lea r10, [rax+0x1]
# +0x08: when the frame began.
xor eax, eax
movabs rcx, OFFSET flipper_loc
mov rcx, QWORD PTR [rcx]
test rcx, rcx
jz no_frame
mov rax, QWORD PTR [rcx+0x20]
no_frame:
mov QWORD PTR [r9+0x8], rax
# +0x10: victim, +0x18: its handle, +0x20: its NPC parameter, +0x24: HP left.
mov rcx, QWORD PTR [rdi+0x8]
mov QWORD PTR [r9+0x10], rcx
mov rax, QWORD PTR [rcx+0x8]
mov QWORD PTR [r9+0x18], rax
mov eax, DWORD PTR [rcx+0x60]
mov DWORD PTR [r9+0x20], eax
mov rcx, QWORD PTR [rcx+0x190]
mov rcx, QWORD PTR [rcx]
mov eax, DWORD PTR [rcx+0x138]
mov DWORD PTR [r9+0x24], eax
# +0x28: attacker, +0x30: its handle, +0x38: its NPC parameter.
xor eax, eax
xor edx, edx
mov QWORD PTR [r9+0x28], rbp
test rbp, rbp
jz no_attacker
mov rax, QWORD PTR [rbp+0x8]
mov edx, DWORD PTR [rbp+0x60]
no_attacker:
mov QWORD PTR [r9+0x30], rax
mov DWORD PTR [r9+0x38], edx
# +0x3c: r14b, +0x3d: r15b, +0x40: the address the function returns to.
xor eax, eax
mov al, r15b
shl eax, 8
mov al, r14b
mov DWORD PTR [r9+0x3c], eax
mov rax, QWORD PTR [rsp+0x48]
mov QWORD PTR [r9+0x40], rax
# +0x80: the game's record, 0x270 bytes.
xor ecx, ecx
copy:
movups xmm0, XMMWORD PTR [rbx+rcx]
movups XMMWORD PTR [r9+rcx+0x80], xmm0
add ecx, 0x10
cmp ecx, 0x270
jb copy
mov QWORD PTR [r9], r10
mov r14, QWORD PTR [rsp+0x50]
jmp OFFSET hook_loc
