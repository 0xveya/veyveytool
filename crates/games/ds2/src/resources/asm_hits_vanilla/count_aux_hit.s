# From AutoHitCounter, see LICENSE.AutoHitCounter.
movss xmm2, DWORD PTR [ebp+0xc]
cmp BYTE PTR [aux_flag], 0x0
je check_wet
mov BYTE PTR [aux_flag], 0x0
cmp eax, 0x2
je skip
inc DWORD PTR [hits]
jmp skip
check_wet:
cmp BYTE PTR [wet_poison_flag], 0x0
je skip
cmp eax, 0x0
jne skip
mov BYTE PTR [wet_poison_flag], 0x0
inc DWORD PTR [hits]
skip:
jmp resume
