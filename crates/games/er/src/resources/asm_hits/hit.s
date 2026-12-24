# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov BYTE PTR [rip+state_info_flag], 0x0
mov BYTE PTR [rip+deflect_tear_flag], 0x0
mov BYTE PTR [rip+raptor_flag], 0x0
mov BYTE PTR [rip+throw_transition_flag], 0x0
mov QWORD PTR [rsp+0x8], rbx
cmp BYTE PTR [rip+throw_flag], 0x1
je skip_all
push rax
call player_dead
pop rax
je skip_all
test rdx, rdx
je null_attacker
cmp DWORD PTR [rdx+0x60], 0x4c4b400
je skip_all
cmp DWORD PTR [rdx+0x60], 0xf4240
je skip_all
cmp DWORD PTR [rdx+0x60], 0x0
je skip_all
push rax
mov eax, DWORD PTR [r8+0x40]
sub eax, 0x4e33880
cmp eax, 0x1388
pop rax
jb skip_all
cmp DWORD PTR [r8+0x40], 0x133
je skip_all
cmp DWORD PTR [r8+0x40], 0x130
je skip_all
null_attacker:
push rax
push rdi
push rdx
push rbx
mov rdi, rdx
mov rdx, QWORD PTR [rip+world_chr_man]
mov rax, QWORD PTR [rdx+player_ins_offset]
cmp rdi, rax
je skip_count
mov rax, QWORD PTR [rax+0x190]
cmp rcx, QWORD PTR [rax+0x98]
je validate_hit
mov rax, QWORD PTR [rax+0xe8]
mov rax, QWORD PTR [rax+0x10]
cmp DWORD PTR [rax+0x50], 0x0
je skip_count
push rcx
push r8
push r9
mov rcx, rdx
lea rdx, [rax+0x18]
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call chr_ins_by_handle
mov rsp, rbp
pop rbp
pop r9
pop r8
pop rcx
test rax, rax
je skip_count
mov rax, QWORD PTR [rax+0x190]
cmp rcx, QWORD PTR [rax+0x98]
jne skip_count
validate_hit:
push rcx
push r8
push r9
mov rcx, QWORD PTR [rip+world_chr_man]
mov rcx, QWORD PTR [rcx+player_ins_offset]
mov rcx, QWORD PTR [rcx+0x178]
mov edx, 0x18894
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call has_sp_effect_id
mov rsp, rbp
pop rbp
pop r9
pop r8
pop rcx
test al, al
je no_raptor
mov BYTE PTR [rip+raptor_flag], 0x1
jmp skip_count
no_raptor:
cmp DWORD PTR [r8], 0x0
jg check_is_phys_only
cmp DWORD PTR [r8+0x4], 0x0
jg real_hit
cmp DWORD PTR [r8+0x8], 0x0
jg validate_fire
cmp DWORD PTR [r8+0xc], 0x0
jg real_hit
cmp DWORD PTR [r8+0x10], 0x0
jg real_hit
jmp check_stagger
check_is_phys_only:
cmp DWORD PTR [r8+0x4], 0x0
jg real_hit
cmp DWORD PTR [r8+0x8], 0x0
jg real_hit
cmp DWORD PTR [r8+0xc], 0x0
jg real_hit
cmp DWORD PTR [r8+0x10], 0x0
jg real_hit
mov BYTE PTR [rip+deflect_tear_flag], 0x1
jmp skip_count
check_stagger:
cmp BYTE PTR [r8+0xd9], 0x0
jne check_throw_trans
cmp DWORD PTR [r8+0x70], 0x0
jge real_hit
movzx ebx, BYTE PTR [r8+0x24]
dec ebx
cmp ebx, 0xa
ja check_state_info
mov BYTE PTR [rip+stagger_flag], 0x1
check_state_info:
test BYTE PTR [r8+0x267], 0x8
jne skip_count
mov BYTE PTR [rip+state_info_flag], 0x1
jmp skip_count
check_throw_trans:
cmp BYTE PTR [r8+0xd9], 0x1
jne real_hit
mov BYTE PTR [rip+throw_transition_flag], 0x1
jmp skip_count
validate_fire:
test rdi, rdi
jne real_hit
mov rdi, QWORD PTR [rip+game_data_man]
cmp DWORD PTR [rdi+0xcc], 0x2ceb086
je real_hit
cmp DWORD PTR [rdi+0xcc], 0x2ceb46e
jne skip_count
real_hit:
inc DWORD PTR [rip+hits]
skip_count:
pop rbx
pop rdx
pop rdi
pop rax
skip_all:
jmp resume
