# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov r8, QWORD PTR [rcx]
movsxd rax, edx
cmp BYTE PTR [rip+aux_flag], 0x0
je check_wet
mov BYTE PTR [rip+aux_flag], 0x0
cmp edx, 0x2
je skip
inc DWORD PTR [rip+hits]
jmp skip
check_wet:
cmp BYTE PTR [rip+wet_poison_flag], 0x0
je skip
cmp edx, 0x0
jne skip
mov BYTE PTR [rip+wet_poison_flag], 0x0
inc DWORD PTR [rip+hits]
skip:
jmp resume
