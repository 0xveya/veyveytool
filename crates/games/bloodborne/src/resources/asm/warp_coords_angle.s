push rbp
movabs rbp, OFFSET property_loc
movups xmm0, XMMWORD PTR [rbp]
mov rbp, OFFSET physics_module_offset
vmovaps XMMWORD PTR [rax + rbp], xmm0
pop rbp
jmp OFFSET return_offset