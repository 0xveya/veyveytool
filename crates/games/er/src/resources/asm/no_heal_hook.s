push rcx
push rdx
mov rdx, QWORD PTR [rcx+0x8]
movabs rcx, OFFSET target_ptr_loc
cmp rdx, QWORD PTR [rcx]
pop rdx
pop rcx
jne store
cmp eax, DWORD PTR [rcx+0x138]
jle store
mov eax, DWORD PTR [rcx+0x138]
store:
mov DWORD PTR [rcx+0x138], eax
jmp OFFSET hook_loc
