//! Assembled code templates: the `asm_folder!` macro assembles a folder of
//! `.s` files at compile time; patch their relocations and write them into a
//! code cave.
mod folder;
mod patch;

pub use {folder::*, patch::*};

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// Hooks in the middle of a function, where the stack is aligned. The
    /// others start like a function does, right after its caller's `call`.
    const MID_FUNCTION: &[&str] = &[
        "infinite_poise_hook",
        "no_map_popup_hook",
        "reduced_target_view_hook",
        // Runs on a stack aligned for it.
        "run_thread",
    ];

    fn number(text: &str) -> i64 {
        let hex = text.trim().strip_prefix("0x").expect("hexadecimal");
        i64::from_str_radix(hex, 16).unwrap()
    }

    /// Follows `rsp` from the top of `code` to the bottom, which works as long
    /// as every way through it leaves the stack alike. Returns what each
    /// `call` breaks of the rules the 64-bit games' functions rely on.
    fn broken_calls(code: &str, mid_function: bool) -> Vec<String> {
        const SHADOW: i64 = 0x20;
        let mut depth: i64 = if mid_function { 0 } else { 8 };
        let mut lowest = None;
        let mut broken = Vec::new();
        for (index, line) in code.lines().enumerate() {
            let line = line.split('#').next().unwrap_or_default().trim();
            // Memory a callee may overwrite. Its `0x20`s belong to it.
            if let Some((_, rest)) = line.split_once("[rsp") {
                let at = rest.split(']').next().unwrap().strip_prefix('+');
                let at = at.map_or(0, number);
                if lowest.is_none_or(|(lowest, _)| at < lowest) {
                    lowest = Some((at, index + 1));
                }
            }
            if line.starts_with("push ") {
                depth += 8;
            } else if line.starts_with("pop ") {
                depth -= 8;
            } else if let Some(size) = line.strip_prefix("sub rsp,") {
                depth += number(size);
                lowest = None;
            } else if let Some(size) = line.strip_prefix("add rsp,") {
                depth -= number(size);
                lowest = None;
            } else if line.starts_with("call ") {
                if depth % 16 != 0 {
                    broken.push(format!("line {}: the stack isn't aligned", index + 1));
                }
                if let Some((_, line)) = lowest.filter(|(at, _)| *at < SHADOW) {
                    broken.push(format!("line {line}: a callee may overwrite this"));
                }
            }
        }
        broken
    }

    #[test]
    fn calls_into_64_bit_games_keep_to_the_calling_convention() {
        let games = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        // Bloodborne has another convention.
        for folder in [
            "ds2/src/resources/asm_scholar",
            "ds3/src/resources/asm",
            "er/src/resources/asm",
            "memory/src/sys/resources/asm64",
        ] {
            let mut calls = 0;
            for file in std::fs::read_dir(games.join(folder)).unwrap() {
                let path = file.unwrap().path();
                let code = std::fs::read_to_string(&path).unwrap();
                let name = path.file_stem().unwrap().to_str().unwrap();
                calls += code.matches("call ").count();
                let broken = broken_calls(&code, MID_FUNCTION.contains(&name));
                assert!(broken.is_empty(), "{}: {broken:#?}", path.display());
            }
            assert!(calls > 0, "{folder}");
        }
    }

    #[test]
    fn a_bad_call_is_seen() {
        assert!(broken_calls("sub rsp, 0x28\ncall rax", false).is_empty());
        assert_eq!(broken_calls("sub rsp, 0x20\ncall rax", false).len(), 1);
        let saved = "sub rsp, 0x40\nmovups [rsp+0x10], xmm0\ncall rax";
        assert_eq!(broken_calls(saved, true).len(), 1);
    }
}
