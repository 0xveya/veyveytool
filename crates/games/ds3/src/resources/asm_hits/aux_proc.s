# From AutoHitCounter, see LICENSE.AutoHitCounter.
or DWORD PTR [r10+0x4c], eax
mov ecx, DWORD PTR [r10+r11*4+0x24]
cmp BYTE PTR [rip+aux_flag], 0x0
je skip
inc DWORD PTR [rip+hits]
skip:
jmp resume
