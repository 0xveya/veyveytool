# From AutoHitCounter, see LICENSE.AutoHitCounter.
lea edx, [edx+ebx*1+0x110]
cmp BYTE PTR ds:[wet_poison_flag], 0x0
je early_exit
push eax
mov eax, ds:[game_manager_imp]
test eax, eax
je exit
mov eax, DWORD PTR [eax+0x74]
test eax, eax
je exit
cmp edi, 0xb
jne exit
push esi
mov esi, DWORD PTR [esi+0x48]
cmp eax, DWORD PTR [esi+0x4]
pop esi
jne exit
mov BYTE PTR ds:[wet_poison_flag], 0x0
exit:
pop eax
early_exit:
jmp resume
