mov QWORD PTR [rip+OFFSET sun_object], rcx
mov BYTE PTR [rcx+0x100], 1
lea rdx, [rsp+0x10]
cmovbe rax, rdx
mov eax, DWORD PTR [rax]
cmp BYTE PTR [rip+OFFSET sun_override], 0
je .Lstore
mov eax, DWORD PTR [rip+OFFSET sun_hour]
.Lstore:
mov DWORD PTR [rcx+0x104], eax
ret
