/* Unwinding tables are an eighth of setup, and nothing reads them: a panic says
   what happened and ends the program. */
SECTIONS {
    /DISCARD/ : { *(.eh_frame) *(.eh_frame_hdr) *(.gcc_except_table) *(.gcc_except_table.*) *(.comment) }
} INSERT AFTER .rodata;
