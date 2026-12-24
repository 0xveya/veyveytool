# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov eax, ds:[game_manager_imp]
test eax, eax
je dead
mov eax, DWORD PTR [eax+0x74]
test eax, eax
je dead
cmp DWORD PTR [eax+0xfc], 0x0
ret
dead:
xor eax, eax
ret
