# From AutoHitCounter, see LICENSE.AutoHitCounter.
push rax
call player_dead
pop rax
je skip
push rdx
add edx, DWORD PTR [rcx+0x138]
test edx, edx
jg skip_lookup
push rcx
push r8
mov r8, QWORD PTR [rip+world_chr_man]
mov rdx, QWORD PTR [r8+player_ins_offset]
mov rdx, QWORD PTR [rdx+0x190]
cmp QWORD PTR [rdx], rcx
je count_hit
mov rdx, QWORD PTR [rdx+0xe8]
mov rdx, QWORD PTR [rdx+0x10]
cmp DWORD PTR [rdx+0x50], 0x0
je skip_count
push r9
push rax
mov rcx, QWORD PTR [rcx+0x8]
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call is_torrent
mov rsp, rbp
pop rbp
test al, al
pop rax
pop r9
je skip_count
count_hit:
inc DWORD PTR [rip+hits]
skip_count:
pop r8
pop rcx
skip_lookup:
pop rdx
skip:
call env_killing_original
jmp resume
