push ebx
push esi
mov esi, DWORD PTR [ebp+0xc]
cmp DWORD PTR [esi+0x34], 0x0
je exit
push eax
mov eax, [game_man_imp]
mov eax, DWORD PTR [eax+0x74]
cmp eax, DWORD PTR [ecx+0x10] # who is hit
je done
cmp eax, DWORD PTR [edx+0x5c] # who hits
jne done
mov DWORD PTR [esi+0x34], 0x98967f
done:
pop eax
exit:
jmp OFFSET return_offset