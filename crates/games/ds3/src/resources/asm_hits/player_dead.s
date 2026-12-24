# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je dead
mov rax, QWORD PTR [rax+0x80]
test rax, rax
je dead
mov rax, QWORD PTR [rax+modules]
test rax, rax
je dead
mov rax, QWORD PTR [rax+0x18]
test rax, rax
je dead
cmp DWORD PTR [rax+0xd8], 0x0
ret
dead:
xor eax, eax
ret
