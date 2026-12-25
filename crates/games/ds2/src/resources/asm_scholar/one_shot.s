movaps XMMWORD PTR [rsp+0x20], xmm6
cmp DWORD PTR [r8+0x34], 0x0
je exit
push rcx
movabs rcx, OFFSET game_man_imp
mov rcx, QWORD PTR [rcx]
mov rcx, QWORD PTR [rcx+0xd0]
cmp rcx, rax # who is hit
je done
cmp rcx, QWORD PTR [r9+0x70] # who hits
jne done
mov DWORD PTR [r8+0x34], 0x98967f
done:
pop rcx
exit:
jmp OFFSET return_offset