mov ecx, OFFSET spell_bag
sub esp, 0x20
lea eax, [esp]
push eax
push 0x42c80000 # 100.0 percent
mov ecx, DWORD PTR [ecx+0x8]
mov eax, OFFSET fn_restore_casts
call eax
add esp, 0x20
ret