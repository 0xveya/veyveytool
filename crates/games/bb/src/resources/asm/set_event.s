movabs rdi, OFFSET sprj_event_flag_man_ptr
mov rdi, QWORD PTR [rdi]
mov esi, OFFSET event_id
mov edx, OFFSET state
movabs rax, OFFSET fn_set_event
call rax
ret