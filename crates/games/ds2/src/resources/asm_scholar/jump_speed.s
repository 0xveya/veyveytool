push rax
movabs rax, OFFSET game_man_imp
mov rax, QWORD PTR [rax]
mov rax, QWORD PTR [rax+0xd0]
test rax, rax
je exit
mov rax, QWORD PTR [rax+0xf8]
mov rax, QWORD PTR [rax+0xf0]
movss xmm0, DWORD PTR [rax+0x3798] # the speed the player runs at
exit:
pop rax
movaps XMMWORD PTR [rsp+0x20], xmm0
jmp OFFSET return_offset
