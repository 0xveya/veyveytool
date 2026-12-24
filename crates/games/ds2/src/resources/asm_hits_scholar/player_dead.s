# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov rax, QWORD PTR [rip+game_manager_imp]
test rax, rax
je dead
mov rax, QWORD PTR [rax+0xd0]
test rax, rax
je dead
cmp DWORD PTR [rax+0x168], 0x0
ret
dead:
xor eax, eax
ret
