# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov BYTE PTR ds:[aux_flag], 0x0
push eax
call player_dead
je exit
cmp DWORD PTR [ebp-0x20c], 0x5f550e6
je exit
push ebx
mov ebx, DWORD PTR ds:[game_manager_imp]
mov ebx, DWORD PTR [ebx+0x74]
cmp ebx, DWORD PTR [ecx+0x10]
jne normal
cmp DWORD PTR [ebp-0x20c], 0xbf45942
jne check_wall
cmp DWORD PTR ds:[map_id], 0x32230000
jne normal
cmp BYTE PTR ds:[ignore_spikes_flag], 0x0
je count_hit
jmp normal
check_wall:
cmp DWORD PTR [ebp-0x20c], 0xbf4555a
je count_hit
mov eax, DWORD PTR [ebp-0x20c]
sub eax, 0xbf38a30
cmp eax, 0x14
jbe normal
mov eax, DWORD PTR [esp+0x14]
cmp ebx, DWORD PTR [eax+0x60]
je normal
cmp DWORD PTR [ebp-0x20c], 0x5f5b22a
jne not_wet_poison
mov BYTE PTR ds:[wet_poison_flag], 0x1
jmp normal
not_wet_poison:
mov BYTE PTR ds:[aux_flag], 0x1
mov eax, DWORD PTR [esp+0x10]
cmp DWORD PTR [eax+0x34], 0x0
jg count_hit
mov eax, DWORD PTR [ebp-0x20c]
sub eax, 0xbec102a
cmp eax, 0x14
ja check_exploders
jmp count_hit
check_exploders:
cmp DWORD PTR [ebp-0x20c], 0x232ad0b4
jne normal
count_hit:
inc DWORD PTR ds:[hits]
normal:
pop ebx
exit:
pop eax
push ebp
mov ebp, esp
sub esp, 0x8
jmp resume
