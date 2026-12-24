# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov BYTE PTR [rip+aux_flag], 0x0
push rax
call player_dead
je exit
cmp DWORD PTR [rsp+0x54], 0x5f550e6
je exit
push rbx
mov rbx, QWORD PTR [rip+game_manager_imp]
mov rbx, QWORD PTR [rbx+0xd0]
cmp rbx, QWORD PTR [rcx+0x8]
jne normal
cmp DWORD PTR [rsp+0x5c], 0xbf45942
jne check_wall
cmp DWORD PTR [rip+map_id], 0x32230000
jne normal
cmp BYTE PTR [rip+ignore_spikes_flag], 0x0
je count_hit
jmp normal
check_wall:
cmp DWORD PTR [rsp+0x5c], 0xbf4555a
je count_hit
mov eax, DWORD PTR [rsp+0x5c]
sub eax, 0xbf38a30
cmp eax, 0x14
jbe normal
cmp rbx, QWORD PTR [r9+0x70]
je normal
cmp DWORD PTR [rsp+0x5c], 0x5f5b22a
jne not_wet_poison
mov BYTE PTR [rip+wet_poison_flag], 0x1
jmp normal
not_wet_poison:
mov BYTE PTR [rip+aux_flag], 0x1
cmp DWORD PTR [r8+0x34], 0x0
jg count_hit
mov eax, DWORD PTR [rsp+0x5c]
sub eax, 0xbec102a
cmp eax, 0x14
ja check_exploders
jmp count_hit
check_exploders:
cmp DWORD PTR [rsp+0x5c], 0x232ad0b4
jne normal
count_hit:
inc DWORD PTR [rip+hits]
normal:
pop rbx
exit:
pop rax
mov QWORD PTR [rsp+0x10], rbx
jmp resume
