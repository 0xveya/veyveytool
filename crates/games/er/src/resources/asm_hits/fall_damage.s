# From AutoHitCounter, see LICENSE.AutoHitCounter.
mov BYTE PTR [rsp+0x30], 0x1
push rax
push rcx
mov rcx, QWORD PTR [rip+world_chr_man]
mov rax, QWORD PTR [rcx+player_ins_offset]
test rax, rax
je skip_count
mov rax, QWORD PTR [rax+0x190]
cmp r15, QWORD PTR [rax]
je validate_fall
mov rax, QWORD PTR [rax+0xe8]
mov rax, QWORD PTR [rax+0x10]
cmp DWORD PTR [rax+0x50], 0x0
je skip_count
push rdx
push r8
push r9
mov rcx, QWORD PTR [r15+0x8]
push rbp
mov rbp, rsp
and rsp, -0x10
sub rsp, 0x20
call is_torrent
mov rsp, rbp
pop rbp
pop r9
pop r8
pop rdx
test al, al
je skip_count
validate_fall:
test dil, dil
jne real_hit
lea eax, [r14d+edx*1]
test eax, eax
jg skip_count
real_hit:
inc DWORD PTR [rip+hits]
skip_count:
pop rcx
pop rax
jmp resume
