mov ecx, OFFSET arg0
push OFFSET arg2
push OFFSET arg1
mov eax, OFFSET function
call eax
ret
