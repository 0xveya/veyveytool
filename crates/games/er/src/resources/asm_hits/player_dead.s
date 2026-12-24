# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov rax, QWORD PTR [rip+world_chr_man]
test rax, rax
je dead
mov rax, QWORD PTR [rax+player_ins_offset]
test rax, rax
je dead
mov rax, QWORD PTR [rax+0x190]
test rax, rax
je dead
mov rax, QWORD PTR [rax]
test rax, rax
je dead
cmp DWORD PTR [rax+0x138], 0x0
ret
dead:
xor eax, eax
ret
