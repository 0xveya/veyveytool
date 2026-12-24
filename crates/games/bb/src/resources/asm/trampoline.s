push rax
movabs rax, OFFSET completion_flag_loc
mov BYTE PTR [rax], 0x2
movabs rax, OFFSET fn_custom
call rax
movabs rax, OFFSET completion_flag_loc
mov BYTE PTR [rax], 0x1
unhook:
movabs rax, OFFSET hook_loc
mov BYTE PTR [rax], 0x48
mov BYTE PTR [rax+1], 0x89
mov BYTE PTR [rax+2], 0xe5
mov BYTE PTR [rax+3], 0x41
mov BYTE PTR [rax+4], 0x57
return:
pop rax
mov rbp, rsp
push r15
jmp OFFSET return_offset