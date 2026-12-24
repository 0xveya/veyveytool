# From AutoHitCounter, see LICENSE.AutoHitCounter.
movss xmm2, DWORD PTR [ebp+0xc]
cmp BYTE PTR ds:[aux_flag], 0x0
je check_wet
mov BYTE PTR ds:[aux_flag], 0x0
cmp eax, 0x2
je skip
inc DWORD PTR ds:[hits]
jmp skip
check_wet:
cmp BYTE PTR ds:[wet_poison_flag], 0x0
je skip
cmp eax, 0x0
jne skip
mov BYTE PTR ds:[wet_poison_flag], 0x0
inc DWORD PTR ds:[hits]
skip:
jmp resume
