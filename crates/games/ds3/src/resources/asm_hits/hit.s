# From AutoHitCounter, see LICENSE.AutoHitCounter.
cmp BYTE PTR [rip+throw_flag], 0x1
je skip_all
push rax
call player_dead
pop rax
je skip_all
push rax
push rdi
push rdx
push rbx
mov rdi, rdx
mov rdx, QWORD PTR [rip+world_chr_man]
mov rax, QWORD PTR [rdx+0x80]
cmp rdi, rax
je skip_count
mov rax, QWORD PTR [rax+modules]
cmp rcx, QWORD PTR [rax+0x98]
jne skip_count
cmp DWORD PTR [r8+0x44], 0x130
je skip_count
test rdi, rdi
jne continue
cmp DWORD PTR [r8+0x40], 0x16c6
je real_hit
cmp DWORD PTR [r8+0x40], 0x14b4
je real_hit
cmp DWORD PTR [r8+0x40], 0x1b58
je real_hit
cmp DWORD PTR [r8+0x40], 0x145a
je real_hit
jmp skip_count
continue:
cmp DWORD PTR [r8], 0x0
jg real_hit
cmp DWORD PTR [r8+0x40], 0xd449dfc
je skip_count
cmp DWORD PTR [r8+0x4], 0x0
jg real_hit
cmp DWORD PTR [r8+0x8], 0x0
jg real_hit
cmp DWORD PTR [r8+0xc], 0x0
jg real_hit
cmp DWORD PTR [r8+0x10], 0x0
jg real_hit
cmp BYTE PTR [r8+0xcd], 0x0
jne real_hit
cmp DWORD PTR [r8+0x7c], 0x0
jge real_hit
movzx ebx, BYTE PTR [r8+0x24]
dec ebx
cmp ebx, 0xa
ja skip_count
mov BYTE PTR [rip+stagger_flag], 0x1
jmp skip_count
real_hit:
inc DWORD PTR [rip+hits]
skip_count:
pop rbx
pop rdx
pop rdi
pop rax
skip_all:
sub rsp, 0x50
mov rax, QWORD PTR [rcx+0x8]
jmp resume
