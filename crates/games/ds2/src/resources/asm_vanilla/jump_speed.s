sqrtps xmm0, xmm0
push eax
mov eax, [game_man_imp]
mov eax, DWORD PTR [eax+0x74]
test eax, eax
je exit
mov eax, DWORD PTR [eax+0x494]
movss xmm0, DWORD PTR [eax+0xe8] # the speed the player runs at
exit:
pop eax
movaps XMMWORD PTR [ebp-0x50], xmm0
jmp OFFSET return_offset
