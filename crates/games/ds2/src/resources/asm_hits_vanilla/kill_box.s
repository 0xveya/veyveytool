# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov eax, DWORD PTR [ecx]
mov ecx, DWORD PTR [ebp+0x8]
push edx
mov edx, DWORD PTR [game_manager_imp]
test edx, edx
je skip
cmp eax, DWORD PTR [edx+0x74]
jne skip
test ecx, ecx
jne skip
inc DWORD PTR [hits]
skip:
pop edx
jmp resume
