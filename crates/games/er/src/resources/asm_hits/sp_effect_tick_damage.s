# From AutoHitCounter, see LICENSE.AutoHitCounter.
push rbx
push rax
push r8
call player_dead
je skip
mov rbx, QWORD PTR [rip+world_chr_man]
test rbx, rbx
je skip
mov rbx, QWORD PTR [rbx+player_ins_offset]
test rbx, rbx
je skip
mov rax, QWORD PTR [rbx+0x190]
test rax, rax
je skip
cmp QWORD PTR [rax], rcx
jne skip
mov r8, QWORD PTR [rbx+0x178]
test r8, r8
je skip
mov r8, QWORD PTR [r8+0x8]
loop_start:
test r8, r8
je self_damage
mov eax, DWORD PTR [r8+0x8]
sub eax, 0x733c
cmp eax, 0x15
jbe next
mov eax, DWORD PTR [r8+0x60]
test eax, 0x800c0003
jne next
test al, 0x4
je next
mov rax, QWORD PTR [r8]
test rax, rax
je next
cmp DWORD PTR [rax+0xa0], 0x0
jle next
mov rax, QWORD PTR [r8+0x68]
cmp rax, 0xffffffffffffffff
je next
cmp rax, QWORD PTR [rbx+0x8]
jne check_state
jmp next
check_state:
mov rax, QWORD PTR [r8]
movzx eax, WORD PTR [rax+0x156]
cmp ax, 0x2
je next
cmp ax, 0x5
je next
cmp ax, 0x6
je next
cmp ax, 0xe
je next
cmp ax, 0x74
je next
cmp ax, 0x104
je next
cmp ax, 0x1b4
je next
cmp ax, 0x1b5
je next
jmp count_hit
next:
mov r8, QWORD PTR [r8+0x30]
jmp loop_start
self_damage:
mov ebx, DWORD PTR [rcx+0x138]
add ebx, edx
test ebx, ebx
jg skip
count_hit:
inc DWORD PTR [rip+hits]
skip:
pop r8
pop rax
pop rbx
movss DWORD PTR [rsp+0x20], xmm0
jmp resume
