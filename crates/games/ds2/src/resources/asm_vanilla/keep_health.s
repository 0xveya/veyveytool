push eax
push edx
cmp ecx, DWORD PTR [esi+0xfc]
jge exit
mov edx, OFFSET flags
cmp BYTE PTR [edx+0x2], 0x0 # everyone, no damage
jne keep
mov eax, [game_man_imp]
mov eax, DWORD PTR [eax+0x74]
cmp eax, esi
jne enemy
cmp BYTE PTR [edx], 0x0 # the player, no damage
jne keep
jmp no_death
enemy:
cmp BYTE PTR [edx+0x1], 0x0 # the target, no damage
je no_death
mov eax, OFFSET saved_target
cmp DWORD PTR [eax], esi
jne no_death
keep:
mov ecx, DWORD PTR [esi+0xfc]
no_death:
cmp BYTE PTR [edx+0x3], 0x0 # everyone, no death
je exit
cmp ecx, 0x1
jge exit
mov ecx, 0x1
exit:
pop edx
pop eax
mov DWORD PTR [esi+0xfc], ecx
jmp OFFSET return_offset