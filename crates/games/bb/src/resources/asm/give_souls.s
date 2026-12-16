movabs rdi, OFFSET player_ins
mov esi, OFFSET amount
mov edx, 0x0
mov ecx, 0x1
movabs rax, OFFSET fn_give_souls
call rax
ret