push 0x40
push 0x3000
push OFFSET block_size
push 0x0
mov eax, OFFSET virtual_alloc
mov eax, [eax]
call eax
mov ecx, OFFSET result_place
mov [ecx], eax
ret
