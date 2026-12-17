use std::collections::VecDeque;

/// A folder of assembled functions, built at compile time by
/// `veyveytool_game_macros::asm_folder!`.
pub struct AsmFolder {
    pub functions: &'static [AsmTemplate],
}

/// One assembled `.s` file: its `.text` bytes and the symbols the caller
/// patches, in the order they appear.
pub struct AsmTemplate {
    pub name: &'static str,
    pub bytes: &'static [u8],
    pub relocations: &'static [(&'static str, u32)],
}

impl AsmFolder {
    /// A fresh copy of the named function to patch.
    #[track_caller]
    pub fn get_function(&self, name: &str) -> AsmFunction {
        let template = self
            .functions
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("no assembled function {name}"));
        AsmFunction {
            relocations: template
                .relocations
                .iter()
                .map(|&(symbol, offset)| (symbol, u64::from(offset)))
                .collect(),
            bytes: template.bytes.to_vec(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AsmFunction {
    relocations: VecDeque<(&'static str, u64)>,
    pub bytes: Vec<u8>,
}

impl AsmFunction {
    /// The offset of the first unpatched relocation named `name`. A symbol
    /// used more than once is patched in source order; different symbols in
    /// any order.
    #[track_caller]
    pub fn reloc(&mut self, name: &'static str) -> u64 {
        let at = self
            .relocations
            .iter()
            .position(|&(symbol, _)| symbol == name)
            .unwrap_or_else(|| panic!("no unpatched relocation {name}"));
        self.relocations.remove(at).map_or(0, |(_, offset)| offset)
    }
}
