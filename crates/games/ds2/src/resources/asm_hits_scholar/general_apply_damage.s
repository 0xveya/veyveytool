# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov ecx, DWORD PTR [rbx+0x168]
push rax
mov rax, QWORD PTR [rip+game_manager_imp]
cmp QWORD PTR [rax+0xd0], rbx
jne exit
mov eax, ecx
sub eax, esi
test eax, eax
jg exit
inc DWORD PTR [rip+hits]
exit:
pop rax
jmp resume
