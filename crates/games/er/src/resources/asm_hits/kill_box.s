# From AutoHitCounter, see LICENSE.AutoHitCounter.
call is_no_death_enabled
cmp BYTE PTR [rip+kill_box_counted_flag], 0x1
je exit_no_pop
push rcx
mov rcx, QWORD PTR [rip+world_chr_man]
test rcx, rcx
je exit
mov rcx, QWORD PTR [rcx+player_ins_offset]
test rcx, rcx
je exit
cmp QWORD PTR [rbx], rcx
jne exit
push rdx
push rax
mov rcx, QWORD PTR [rbx]
mov rcx, QWORD PTR [rcx+0x178]
mov edx, 0x8f
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call has_state_info
mov rsp, rbp
pop rbp
test al, al
jne shielded
push r8
push r9
push r10
push r11
mov rcx, QWORD PTR [rip+virtual_mem_flag]
mov edx, 0x98c0b1
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call get_event
mov rsp, rbp
pop rbp
test al, al
je count_hit
mov rcx, QWORD PTR [rip+virtual_mem_flag]
mov edx, 0x65
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call get_event
mov rsp, rbp
pop rbp
test al, al
je skip_full_epi
count_hit:
inc DWORD PTR [rip+hits]
mov BYTE PTR [rip+kill_box_counted_flag], 0x1
skip_full_epi:
pop r11
pop r10
pop r9
pop r8
shielded:
pop rax
pop rdx
exit:
pop rcx
exit_no_pop:
jmp resume
