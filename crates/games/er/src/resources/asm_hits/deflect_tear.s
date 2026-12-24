# From AutoHitCounter, see LICENSE.AutoHitCounter.
movss xmm5, DWORD PTR [rbp-0x60]
cmp BYTE PTR [rip+raptor_flag], 0x1
je done
cmp BYTE PTR [rip+throw_flag], 0x1
je done
cmp BYTE PTR [rip+deflect_tear_flag], 0x0
je done
mov BYTE PTR [rip+deflect_tear_flag], 0x0
cmp DWORD PTR [rbp+0x20], 0x0
jg count_hit
cmp BYTE PTR [r15+0x259], 0x0
jne count_hit
jmp done
count_hit:
inc DWORD PTR [rip+hits]
done:
jmp resume
