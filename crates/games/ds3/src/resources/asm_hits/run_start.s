# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov r8b, 0x1
xor edx, edx
inc DWORD PTR [rip+runs]
jmp resume
