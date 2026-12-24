# From AutoHitCounter, see LICENSE.AutoHitCounter.
or DWORD PTR [rbx+0xb8], eax
cmp BYTE PTR [rip+aux_flag], 0x0
je skip
inc DWORD PTR [rip+hits]
skip:
jmp resume
