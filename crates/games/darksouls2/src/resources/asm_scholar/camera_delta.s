movss xmm6, DWORD PTR [rdx]
mulss xmm6, DWORD PTR [rip+speed]
movss DWORD PTR [rdx], xmm6
xor ebx, ebx
jmp OFFSET resume
