//! Minimal x86_64 instruction-length decoder and trampoline hooker for
//! `kernelbase.dll` filesystem functions.
//!
//! A function starts with a 5-byte jump to a relay placed near it, so only the
//! first instruction or two have to move. If no memory is free within reach, a
//! 14-byte absolute jump is written instead.
//!
//! Never touches `.text` or `.rdata` of the game executable itself.

/// Size of a 64-bit absolute indirect jump: `FF 25 00 00 00 00 <u64>`.
pub const ABS_JMP_LEN: usize = 14;

/// Size of a relative jump: `E9 <i32>`.
pub const REL_JMP_LEN: usize = 5;

/// Decoded x64 instruction length and optional RIP-relative `disp32` offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodedInsn {
    pub len: usize,
    /// Offset within this instruction of a 32-bit RIP-relative displacement, if any.
    pub rip_disp_offset: Option<usize>,
    /// True if this instruction is an unconditional control transfer (`JMP`/`RET`).
    pub is_branch: bool,
}

/// Decode the length of one x86_64 instruction starting at `code[0]`.
/// Covers the full instruction subset found in Windows / Wine system DLL
/// function prologues (`kernelbase.dll` / `kernel32.dll`).
pub fn decode_x64_insn(code: &[u8]) -> Option<DecodedInsn> {
    let mut i = 0usize;
    let mut op_size_override = false;
    let mut rex: u8 = 0;

    // Legacy prefixes.
    while i < code.len() {
        match code[i] {
            0xF0 | 0xF2 | 0xF3 | 0x2E | 0x36 | 0x3E | 0x26 | 0x64 | 0x65 | 0x67 => i += 1,
            0x66 => {
                op_size_override = true;
                i += 1;
            }
            _ => break,
        }
    }
    // Optional REX prefix (0x40..=0x4F).
    if i < code.len() && (0x40..=0x4F).contains(&code[i]) {
        rex = code[i];
        i += 1;
    }
    let rex_w = (rex & 0x08) != 0;
    let op = *code.get(i)?;
    i += 1;

    match op {
        // 1-byte push/pop/nop/int3/ret
        0x50..=0x5F | 0x90 | 0x9C | 0x9D | 0xC3 | 0xCC | 0xC9 => Some(DecodedInsn {
            len: i,
            rip_disp_offset: None,
            is_branch: op == 0xC3,
        }),
        // 1-byte imm8 ops: push imm8, sub/add/cmp al, imm8, jmp rel8, jcc rel8
        0x04
        | 0x0C
        | 0x14
        | 0x1C
        | 0x24
        | 0x2C
        | 0x34
        | 0x3C
        | 0x6A
        | 0xA8
        | 0xB0..=0xB7
        | 0xEB
        | 0x70..=0x7F => {
            if i + 1 > code.len() {
                return None;
            }
            Some(DecodedInsn {
                len: i + 1,
                rip_disp_offset: None,
                is_branch: matches!(op, 0xEB | 0x70..=0x7F),
            })
        }
        // mov r64, imm64 (with REX.W) or mov r32, imm32 (or imm16 with 0x66)
        0xB8..=0xBF => {
            let imm = if rex_w {
                8
            } else if op_size_override {
                2
            } else {
                4
            };
            (i + imm <= code.len()).then_some(DecodedInsn {
                len: i + imm,
                rip_disp_offset: None,
                is_branch: false,
            })
        }
        // imm32 (or imm16 with 0x66) ops: push imm32, alu rax, imm32, call/jmp rel32
        0x05 | 0x0D | 0x15 | 0x1D | 0x25 | 0x2D | 0x35 | 0x3D | 0x68 | 0xA9 | 0xE8 | 0xE9 => {
            let imm = if op_size_override && !matches!(op, 0xE8 | 0xE9) {
                2
            } else {
                4
            };
            if i + imm > code.len() {
                return None;
            }
            let is_rel = matches!(op, 0xE8 | 0xE9);
            Some(DecodedInsn {
                len: i + imm,
                rip_disp_offset: is_rel.then_some(i),
                is_branch: op == 0xE9,
            })
        }
        // Standard ModRM without immediate: ALU, TEST, XCHG, MOV, LEA, MOVSXD
        0x00..=0x03
        | 0x08..=0x0B
        | 0x10..=0x13
        | 0x18..=0x1B
        | 0x20..=0x23
        | 0x28..=0x2B
        | 0x30..=0x33
        | 0x38..=0x3B
        | 0x63
        | 0x84..=0x8E
        | 0x8F => decode_modrm(code, i, 0, false),
        // ModRM + imm8: ALU r/m, imm8; shift r/m, imm8; mov r/m8, imm8; imul r, r/m, imm8
        0x6B | 0x80 | 0x83 | 0xC0 | 0xC1 | 0xC6 => decode_modrm(code, i, 1, false),
        // ModRM + imm32 (or imm16 with 0x66): ALU r/m, imm32; mov r/m, imm32; imul
        0x69 | 0x81 | 0xC7 => {
            let imm = if op_size_override { 2 } else { 4 };
            decode_modrm(code, i, imm, false)
        }
        // Group 3 (F6/F7): reg==0|1 (TEST) has immediate, others have 0 immediate
        0xF6 | 0xF7 => {
            let modrm = *code.get(i)?;
            let reg = (modrm >> 3) & 7;
            let imm = if reg <= 1 {
                if op == 0xF6 {
                    1
                } else if op_size_override {
                    2
                } else {
                    4
                }
            } else {
                0
            };
            decode_modrm(code, i, imm, false)
        }
        // Group 5 (0xFF): inc/dec/call/jmp/push r/m64
        0xFF => {
            let modrm = *code.get(i)?;
            let reg = (modrm >> 3) & 7;
            decode_modrm(code, i, 0, reg == 4 || reg == 5)
        }
        // Two-byte opcode escape (0x0F ...)
        0x0F => {
            let op2 = *code.get(i)?;
            i += 1;
            match op2 {
                // Jcc rel32
                0x80..=0x8F => (i + 4 <= code.len()).then_some(DecodedInsn {
                    len: i + 4,
                    rip_disp_offset: Some(i),
                    is_branch: true,
                }),
                // NOP r/m, CMOVcc, MOVZX, MOVSX, BSWAP/BT/etc., SSE MOVUPS/MOVAPS/MOVDQA
                0x1F
                | 0x10..=0x17
                | 0x28..=0x2F
                | 0x40..=0x4F
                | 0x6E
                | 0x6F
                | 0x7E
                | 0x7F
                | 0xAF
                | 0xB6
                | 0xB7
                | 0xBE
                | 0xBF => decode_modrm(code, i, 0, false),
                _ => None,
            }
        }
        _ => None,
    }
}

fn decode_modrm(
    code: &[u8],
    modrm_pos: usize,
    imm_len: usize,
    is_branch: bool,
) -> Option<DecodedInsn> {
    let modrm = *code.get(modrm_pos)?;
    let mut i = modrm_pos + 1;
    let md = modrm >> 6;
    let rm = modrm & 7;
    let mut rip_disp_offset = None;

    match md {
        0b00 => {
            if rm == 0b100 {
                // SIB byte
                let sib = *code.get(i)?;
                i += 1;
                if (sib & 7) == 0b101 {
                    i += 4; // disp32
                }
            } else if rm == 0b101 {
                // RIP-relative disp32
                rip_disp_offset = Some(i);
                i += 4;
            }
        }
        0b01 => {
            if rm == 0b100 {
                i += 1; // SIB
            }
            i += 1; // disp8
        }
        0b10 => {
            if rm == 0b100 {
                i += 1; // SIB
            }
            i += 4; // disp32
        }
        _ => {}
    }

    i += imm_len;
    (i <= code.len()).then_some(DecodedInsn {
        len: i,
        rip_disp_offset,
        is_branch,
    })
}

/// Measure how many prologue bytes (at least `jump_len`) must be copied without
/// splitting an instruction. Returns `None` if an unrecognized instruction or
/// one that depends on its own address comes before that.
pub fn measure_prologue(code: &[u8], jump_len: usize) -> Option<usize> {
    let mut total = 0usize;
    while total < jump_len {
        let insn = decode_x64_insn(code.get(total..)?)?;
        if insn.rip_disp_offset.is_some() || insn.is_branch {
            return None;
        }
        total += insn.len;
    }
    Some(total)
}

/// Write a 14-byte `jmp qword ptr [rip+0]; dq target` at `dst`.
pub fn write_abs_jmp(dst: &mut [u8], target: u64) {
    dst[0] = 0xFF;
    dst[1] = 0x25;
    dst[2..6].copy_from_slice(&0u32.to_le_bytes());
    dst[6..14].copy_from_slice(&target.to_le_bytes());
}

/// The `E9` jump from `at` to `to`, if it is within reach.
pub fn rel_jmp(at: u64, to: u64) -> Option<[u8; REL_JMP_LEN]> {
    let next = at.checked_add(REL_JMP_LEN as u64)?;
    let distance = i32::try_from(to.wrapping_sub(next).cast_signed()).ok()?;
    let mut jump = [0xE9; REL_JMP_LEN];
    jump[1..].copy_from_slice(&distance.to_le_bytes());
    Some(jump)
}

#[cfg(windows)]
pub mod win {
    use super::{ABS_JMP_LEN, REL_JMP_LEN, measure_prologue, rel_jmp, write_abs_jmp};
    use std::ptr;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualProtect,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// Follow a Windows/Wine import stub (`FF 25 [rip+disp32]` or `48 FF 25 [rip+disp32]`
    /// or `E9 rel32`) up to 4 hops so we hook the real function body.
    unsafe fn resolve_target(mut ptr: *mut u8) -> *mut u8 {
        for _ in 0..4 {
            // SAFETY: Caller passes a valid readable executable function pointer.
            let b = unsafe { std::slice::from_raw_parts(ptr, 8) };
            if b[0] == 0xFF && b[1] == 0x25 {
                let disp = i32::from_le_bytes([b[2], b[3], b[4], b[5]]);
                let slot = ptr.wrapping_offset(6 + disp as isize) as *const *mut u8;
                // SAFETY: Indirect jump table slot in loaded PE image.
                let next = unsafe { *slot };
                if !next.is_null() {
                    ptr = next;
                    continue;
                }
            } else if b[0] == 0x48 && b[1] == 0xFF && b[2] == 0x25 {
                let disp = i32::from_le_bytes([b[3], b[4], b[5], b[6]]);
                let slot = ptr.wrapping_offset(7 + disp as isize) as *const *mut u8;
                // SAFETY: Indirect jump table slot in loaded PE image.
                let next = unsafe { *slot };
                if !next.is_null() {
                    ptr = next;
                    continue;
                }
            } else if b[0] == 0xE9 {
                let disp = i32::from_le_bytes([b[1], b[2], b[3], b[4]]);
                ptr = ptr.wrapping_offset(5 + disp as isize);
                continue;
            }
            break;
        }
        ptr
    }

    /// Reserve one executable page close enough to `target` for a relative jump.
    fn alloc_near(target: usize) -> *mut u8 {
        /// Windows hands out addresses in steps of this size.
        const STEP: usize = 0x1_0000;
        /// Stay well inside the 2 GiB a relative jump reaches.
        const REACH: usize = 0x7000_0000;
        let base = target & !(STEP - 1);
        for distance in (STEP..REACH).step_by(STEP) {
            for at in [base.checked_sub(distance), base.checked_add(distance)] {
                let Some(at) = at.filter(|&at| at >= STEP) else {
                    continue;
                };
                // SAFETY: Asks for new memory at an address; a taken one gives null.
                let page = unsafe {
                    VirtualAlloc(
                        at as *const _,
                        RELAY_LEN,
                        MEM_COMMIT | MEM_RESERVE,
                        PAGE_EXECUTE_READWRITE,
                    )
                };
                if !page.is_null() {
                    return page.cast();
                }
            }
        }
        ptr::null_mut()
    }

    /// Room for the moved prologue, its jump back, and the jump to the detour.
    const RELAY_LEN: usize = 128;

    /// Install an inline hook at `target` redirecting to `detour`.
    /// `slot` receives the trampoline that runs the original prologue and jumps
    /// back to `target + stolen`. It is set before the first byte of `target`
    /// changes, so a thread that takes the jump right away finds it.
    ///
    /// # Safety
    /// `target` must point to a valid x64 function in a system DLL (never the
    /// game exe) and `detour` must match its ABI and signature.
    pub unsafe fn install_trampoline(
        target: *mut u8,
        detour: usize,
        slot: &AtomicUsize,
    ) -> Result<(), String> {
        if target.is_null() {
            return Err("null hook target".into());
        }
        // SAFETY: `target` is a valid exported Win32 function.
        let target = unsafe { resolve_target(target) };
        // SAFETY: Read up to 32 bytes of function prologue.
        let code = unsafe { std::slice::from_raw_parts(target, 32) };
        let unsupported = || format!("unsupported prologue at {target:?}: {:02x?}", &code[..16]);
        let short = measure_prologue(code, REL_JMP_LEN).ok_or_else(unsupported)?;

        let mut tramp = alloc_near(target as usize);
        // The jump to the detour lies behind the longest prologue and its jump back.
        let relay = tramp.wrapping_add(RELAY_LEN - ABS_JMP_LEN);
        let mut jump = rel_jmp(target as u64, relay as u64)
            .filter(|_| !tramp.is_null())
            .map(Vec::from);
        let stolen = if jump.is_some() {
            short
        } else {
            measure_prologue(code, ABS_JMP_LEN).ok_or_else(unsupported)?
        };
        if tramp.is_null() {
            // SAFETY: Reserves new memory anywhere.
            tramp = unsafe {
                VirtualAlloc(
                    ptr::null(),
                    RELAY_LEN,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_EXECUTE_READWRITE,
                )
            }
            .cast();
        }
        if tramp.is_null() {
            return Err("VirtualAlloc for trampoline failed".into());
        }

        // SAFETY: `tramp` has `RELAY_LEN` writable executable bytes, and `stolen`
        // is at most 32.
        unsafe {
            ptr::copy_nonoverlapping(target, tramp, stolen);
            let page = std::slice::from_raw_parts_mut(tramp, RELAY_LEN);
            write_abs_jmp(&mut page[stolen..], target.add(stolen) as usize as u64);
            write_abs_jmp(&mut page[RELAY_LEN - ABS_JMP_LEN..], detour as u64);
            FlushInstructionCache(GetCurrentProcess(), tramp.cast(), RELAY_LEN);
        }
        slot.store(tramp as usize, Ordering::Release);
        let jump = jump.take().unwrap_or_else(|| {
            let mut jump = vec![0; ABS_JMP_LEN];
            write_abs_jmp(&mut jump, detour as u64);
            jump
        });

        let mut old_prot: u32 = 0;
        // SAFETY: Temporarily make the target prologue writable.
        if unsafe { VirtualProtect(target.cast(), stolen, PAGE_EXECUTE_READWRITE, &mut old_prot) }
            == 0
        {
            return Err("VirtualProtect RWX failed".into());
        }

        // SAFETY: Target prologue is now writable; write the jump and fill up
        // the rest of the moved instructions.
        unsafe {
            let patch = std::slice::from_raw_parts_mut(target, stolen);
            patch.fill(0x90);
            patch[..jump.len()].copy_from_slice(&jump);
            let mut tmp: u32 = 0;
            VirtualProtect(target.cast(), stolen, old_prot, &mut tmp);
            FlushInstructionCache(GetCurrentProcess(), target.cast(), stolen);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_wine_kernelbase_prologues() {
        // Real Wine Proton Experimental CreateFileW prologue:
        // lea 0(%rsp), %rsp (8) | push rbp (1) | push r15..r12 (8) | push rdi (1)
        let create_file_w = [
            0x48, 0x8d, 0xa4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x55, 0x41, 0x57, 0x41, 0x56, 0x41,
            0x55, 0x41, 0x54, 0x57,
        ];
        assert_eq!(measure_prologue(&create_file_w, ABS_JMP_LEN), Some(15));

        // Real Wine CreateDirectoryW prologue:
        // lea 0(%rsp), %rsp (8) | push rbp,rdi,rsi,rbx (4) | sub $0xc8,%rsp (7)
        let create_dir_w = [
            0x48, 0x8d, 0xa4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x55, 0x57, 0x56, 0x53, 0x48, 0x81,
            0xec, 0xc8, 0x00, 0x00, 0x00,
        ];
        assert_eq!(measure_prologue(&create_dir_w, ABS_JMP_LEN), Some(19));

        // Real Wine FindFirstFileW prologue:
        // lea (8) | push rbp (1) | mov rsp,rbp (3) | sub $0x30,rsp (4)
        let find_first_w = [
            0x48, 0x8d, 0xa4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x55, 0x48, 0x89, 0xe5, 0x48, 0x83,
            0xec, 0x30,
        ];
        assert_eq!(measure_prologue(&find_first_w, ABS_JMP_LEN), Some(16));
    }

    #[test]
    fn decodes_windows_11_kernelbase_prologues() {
        // Typical Windows 10/11 MSVC prologue:
        // mov [rsp+8], rbx (5) | mov [rsp+10], rsi (5) | push rdi (1) | sub rsp, 0x40 (4)
        let win11 = [
            0x48, 0x89, 0x5c, 0x24, 0x08, 0x48, 0x89, 0x74, 0x24, 0x10, 0x57, 0x48, 0x83, 0xec,
            0x40, 0x48,
        ];
        assert_eq!(measure_prologue(&win11, ABS_JMP_LEN), Some(15));
    }

    #[test]
    fn a_short_jump_needs_only_the_first_instructions() {
        // `CreateFileW` of Proton 9 checks its argument right at the start:
        // lea 0(%rsp), %rsp (8) | test rcx, rcx (3) | je +0x13 (2) | cmp word [rcx], …
        let proton_9 = [
            0x48, 0x8d, 0xa4, 0x24, 0x00, 0x00, 0x00, 0x00, 0x48, 0x85, 0xc9, 0x74, 0x13, 0x66,
            0x83, 0x39, 0x00,
        ];
        assert_eq!(measure_prologue(&proton_9, REL_JMP_LEN), Some(8));
        assert_eq!(measure_prologue(&proton_9, ABS_JMP_LEN), None);
    }

    #[test]
    fn relative_jumps_know_their_reach() {
        assert_eq!(rel_jmp(0x1000, 0x2000), Some([0xE9, 0xFB, 0x0F, 0, 0]));
        assert_eq!(
            rel_jmp(0x2000, 0x1000),
            Some([0xE9, 0xFB, 0xEF, 0xFF, 0xFF])
        );
        assert_eq!(rel_jmp(0x1000, 0x1_0000_0000), None);
        assert_eq!(rel_jmp(0x7FFF_0000_0000, 0x1000), None);
    }
}
