push rbx
sub rsp, 0x20
movabs rbx, OFFSET first_place
again:
mov rcx, rbx
mov edx, OFFSET block_size
mov r8d, 0x3000
mov r9d, 0x40
movabs rax, OFFSET virtual_alloc
mov rax, [rax]
call rax
test rax, rax
jne done
sub rbx, 0x10000
movabs rax, OFFSET last_place
cmp rbx, rax
jae again
xor eax, eax
done:
movabs rcx, OFFSET result_place
mov [rcx], rax
add rsp, 0x20
pop rbx
ret
