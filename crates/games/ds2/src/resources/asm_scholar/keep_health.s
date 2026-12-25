push rcx
push rdx
cmp eax, DWORD PTR [rbx+0x168]
jge exit
movabs rdx, OFFSET flags
cmp BYTE PTR [rdx+0x2], 0x0 # everyone, no damage
jne keep
movabs rcx, OFFSET game_man_imp
mov rcx, QWORD PTR [rcx]
mov rcx, QWORD PTR [rcx+0xd0]
cmp rcx, rbx
jne enemy
cmp BYTE PTR [rdx], 0x0 # the player, no damage
jne keep
jmp no_death
enemy:
cmp BYTE PTR [rdx+0x1], 0x0 # the target, no damage
je no_death
movabs rcx, OFFSET saved_target
cmp QWORD PTR [rcx], rbx
jne no_death
keep:
mov eax, DWORD PTR [rbx+0x168]
no_death:
cmp BYTE PTR [rdx+0x3], 0x0 # everyone, no death
je exit
cmp eax, 0x1
jge exit
mov eax, 0x1
exit:
pop rdx
pop rcx
mov DWORD PTR [rbx+0x168], eax
jmp OFFSET return_offset