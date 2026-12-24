# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov eax, DWORD PTR [esi+0xfc]
push ecx
mov ecx, DWORD PTR ds:[game_manager_imp]
test ecx, ecx
je exit
cmp DWORD PTR [ecx+0x74], esi
jne exit
mov ecx, eax
sub ecx, edx
test ecx, ecx
jg exit
inc DWORD PTR ds:[hits]
exit:
pop ecx
jmp resume
