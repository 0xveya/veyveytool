push rax
push rcx
push rdx
push r8
push r9
sub rsp, 0x98
movups XMMWORD PTR [rsp+0x20], xmm0
movups XMMWORD PTR [rsp+0x30], xmm1
movups XMMWORD PTR [rsp+0x40], xmm2
movups XMMWORD PTR [rsp+0x50], xmm3
movups XMMWORD PTR [rsp+0x60], xmm4
movups XMMWORD PTR [rsp+0x70], xmm5
mov rcx, QWORD PTR [rdi+0x8]
mov rax, QWORD PTR [rcx]
lea rdx, [rsp+0x80]
call QWORD PTR [rax+0x28]
movabs rdx, OFFSET world_chr_man
mov rdx, QWORD PTR [rdx]
movabs r8, OFFSET player_ins
mov rdx, QWORD PTR [rdx+r8]
mov rdx, QWORD PTR [rdx+0x190]
mov rdx, QWORD PTR [rdx+0x68]
movss xmm2, DWORD PTR [rdx+0x74]
movss xmm0, DWORD PTR [rdx+0x70]
subss xmm0, DWORD PTR [rax]
subss xmm2, DWORD PTR [rax+0x4]
movss xmm1, DWORD PTR [rdx+0x78]
subss xmm1, DWORD PTR [rax+0x8]
mulss xmm2, xmm2
mulss xmm0, xmm0
mulss xmm1, xmm1
addss xmm0, xmm2
addss xmm0, xmm1
movabs r8, OFFSET max_dist_loc
movss xmm1, DWORD PTR [r8]
comiss xmm0, xmm1
setb al
movups xmm5, XMMWORD PTR [rsp+0x70]
movups xmm4, XMMWORD PTR [rsp+0x60]
movups xmm3, XMMWORD PTR [rsp+0x50]
movups xmm2, XMMWORD PTR [rsp+0x40]
movups xmm1, XMMWORD PTR [rsp+0x30]
movups xmm0, XMMWORD PTR [rsp+0x20]
add rsp, 0x98
pop r9
pop r8
pop rdx
pop rcx
test al, al
je skip_render
pop rax
lea rdx, [rsp+0x40]
jmp OFFSET hook_loc
skip_render:
pop rax
jmp OFFSET skip_loc
