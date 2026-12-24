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
    pub relocations: &'static [Relocation],
}

/// A place in a template that an address or value goes into.
pub struct Relocation {
    pub symbol: &'static str,
    pub offset: u32,
    /// 1, 4 or 8 bytes.
    pub size: u8,
    /// Counted from the place itself instead of from zero.
    pub relative: bool,
    pub addend: i64,
}

/// Why a template can't be linked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("nothing is known about {0}")]
    Unknown(&'static str),
    #[error("{0} is too far away")]
    TooFar(&'static str),
}

impl AsmTemplate {
    /// The code as it has to be at `address`, with every symbol filled in.
    pub fn link(
        &self,
        address: u64,
        mut value: impl FnMut(&'static str) -> Option<u64>,
    ) -> Result<Vec<u8>, LinkError> {
        let mut code = self.bytes.to_vec();
        for relocation in self.relocations {
            let symbol = relocation.symbol;
            let at = relocation.offset as usize;
            let mut value = value(symbol)
                .ok_or(LinkError::Unknown(symbol))?
                .wrapping_add_signed(relocation.addend);
            if relocation.relative {
                value = value.wrapping_sub(address + at as u64);
            }
            if relocation.size == 8 {
                code[at..at + 8].copy_from_slice(&value.to_le_bytes());
                continue;
            }
            if relocation.size == 1 {
                let byte = i8::try_from(value as i64).map_err(|_| LinkError::TooFar(symbol))?;
                code[at] = byte as u8;
                continue;
            }
            // In 32-bit games every distance wraps around.
            let fits = i32::try_from(value as i64).is_ok()
                || crate::attached::is_32()
                || (!relocation.relative && u32::try_from(value).is_ok());
            if !fits {
                return Err(LinkError::TooFar(symbol));
            }
            code[at..at + 4].copy_from_slice(&(value as u32).to_le_bytes());
        }
        Ok(code)
    }
}

impl AsmFolder {
    #[track_caller]
    pub fn template(&self, name: &str) -> &'static AsmTemplate {
        self.functions
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("no assembled function {name}"))
    }

    /// A fresh copy of the named function to patch.
    #[track_caller]
    pub fn get_function(&self, name: &str) -> AsmFunction {
        let template = self.template(name);
        AsmFunction {
            relocations: template
                .relocations
                .iter()
                .map(|relocation| (relocation.symbol, u64::from(relocation.offset)))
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

#[cfg(test)]
mod tests {
    use super::{AsmTemplate, LinkError, Relocation};

    #[test]
    fn values_take_only_the_room_they_have() {
        let place = |symbol, offset, size, relative, addend| Relocation {
            symbol,
            offset,
            size,
            relative,
            addend,
        };
        let template = AsmTemplate {
            name: "test",
            bytes: &[0xcc; 16],
            relocations: Box::leak(Box::new([
                place("byte", 0, 1, false, 0),
                place("call", 2, 4, true, -4),
                place("long", 7, 8, false, 1),
            ])),
        };
        let link = |byte| {
            template.link(0x1000, |symbol| match symbol {
                "byte" => Some(byte),
                "call" => Some(0x1100),
                _ => Some(0x1122_3344_5566_7787),
            })
        };
        let code = link(0x7f).unwrap();
        assert_eq!(code[..2], [0x7f, 0xcc]);
        assert_eq!(code[2..7], [0xfa, 0, 0, 0, 0xcc]);
        assert_eq!(code[7..15], 0x1122_3344_5566_7788_u64.to_le_bytes());
        assert_eq!(code[15], 0xcc);
        assert_eq!(link(0x80), Err(LinkError::TooFar("byte")));
        assert_eq!(template.link(0, |_| None), Err(LinkError::Unknown("byte")));
    }
}
