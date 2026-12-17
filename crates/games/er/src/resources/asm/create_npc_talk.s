sub rsp, 0x28
movabs rcx, OFFSET saved_npc_talk
mov DWORD PTR [rsp+0x20], 0
lea rdx, [rsp+0x20]
mov r8d, 1000
xor r9d, r9d
movabs rax, OFFSET fn_npc_talk_ctor
call rax
add rsp, 0x28
ret
