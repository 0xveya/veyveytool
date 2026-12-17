cmp DWORD PTR [r14+0x60], OFFSET npc_param
jne exit
cmp r10, 0x13158d0
je lock
cmp r10, 0x13158e5
jne exit
lock:
mov DWORD PTR [rcx+0x8], 0xbf800000
exit:
mulss xmm6, DWORD PTR [rcx+0x8]
jmp OFFSET hook_loc
