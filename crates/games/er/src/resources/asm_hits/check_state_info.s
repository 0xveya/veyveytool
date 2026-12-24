# From AutoHitCounter, see LICENSE.AutoHitCounter.
cmp BYTE PTR [rip+state_info_flag], 0x0
je original
cmp BYTE PTR [rcx+0x156], 0x20
jne original
inc DWORD PTR [rip+hits]
original:
movzx eax, BYTE PTR [rcx+0x259]
jmp resume
