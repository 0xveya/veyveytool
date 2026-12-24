# From AutoHitCounter, see LICENSE.AutoHitCounter.
cmp BYTE PTR [rip+stagger_flag], 0x0
je original
test eax, eax
je exit
inc DWORD PTR [rip+hits]
exit:
mov BYTE PTR [rip+stagger_flag], 0x0
original:
xorps xmm8, xmm8
test eax, eax
jmp resume
