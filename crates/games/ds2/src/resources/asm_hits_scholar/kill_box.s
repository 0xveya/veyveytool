# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov r8, QWORD PTR [rcx]
push rcx
mov rcx, QWORD PTR [rip+game_manager_imp]
cmp r8, QWORD PTR [rcx+0xd0]
jne exit
test edx, edx
jne exit
inc DWORD PTR [rip+hits]
exit:
pop rcx
mov DWORD PTR [rsp+0x10], edx
jmp resume
