sub rsp, 0x28
movabs rcx, OFFSET spell_bag
mov r8d, 0x1
mov eax, 0x42c80000 # 100.0 percent
movd xmm1, eax
movabs rax, OFFSET fn_restore_casts
call rax
add rsp, 0x28
ret