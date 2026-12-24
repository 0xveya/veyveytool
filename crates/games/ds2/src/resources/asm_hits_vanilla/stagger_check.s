# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov BYTE PTR [edi+0x17], cl
mov edx, DWORD PTR [esi+0x10]
cmp cl, 0x2
jne early_exit
push eax
mov eax, ds:[game_manager_imp]
test eax, eax
je exit
mov eax, DWORD PTR [eax+0x74]
test eax, eax
je exit
cmp eax, DWORD PTR [esi+0x10]
jne exit
cmp DWORD PTR [ebp-0x180], 0x0
je exit
inc DWORD PTR ds:[hits]
exit:
pop eax
early_exit:
jmp resume
