sub rsp, 0x4b8
mov r9d, OFFSET param_count
movabs rax, OFFSET params_end
mov QWORD PTR [rsp+0x4a0], rax
movabs rax, OFFSET saved_npc_talk
mov rax, QWORD PTR [rax]
mov rdx, QWORD PTR [rax]
movabs rcx, OFFSET result
lea r8, [rsp+0x20]
movabs rax, OFFSET fn_env_query
call rax
add rsp, 0x4b8
ret
