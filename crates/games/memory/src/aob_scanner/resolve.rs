use crate::{
    aob_scanner::{AobScanner, ScanError, pattern::AddressingMode},
    attached,
};

impl AobScanner {
    /// Turn a match into a module-relative address.
    pub(super) fn resolve_address(&self, offset: u64) -> Result<u64, ScanError> {
        let offset = offset
            .checked_add_signed(self.scan.offset)
            .ok_or(ScanError::Overflow {
                scan_name: self.scan.name,
            })?;
        let absolute_off = match self.scan.scan_mode {
            AddressingMode::Absolute => offset,
            AddressingMode::Direct32 => self.read_u32(offset)? as u64,
            AddressingMode::Relative {
                bytes_to_next_instr,
            } => {
                let rel_offset = self.read_i32(offset)?;

                offset
                    .checked_add_signed(rel_offset as i64 + bytes_to_next_instr as i64)
                    .ok_or(ScanError::OverflowRelative {
                        scan_name: self.scan.name,
                    })?
            }
            AddressingMode::VfTableRelative { table_offset } => {
                let rel_offset = self.read_i32(offset)?;

                let table = offset.checked_add_signed(rel_offset as i64 + 4).ok_or(
                    ScanError::OverflowRelative {
                        scan_name: self.scan.name,
                    },
                )?;

                let function_pointer =
                    table
                        .checked_add(table_offset)
                        .ok_or(ScanError::OverflowRelative {
                            scan_name: self.scan.name,
                        })?;

                match attached::is_32() {
                    true => self.read_u32(function_pointer)? as u64,
                    false => self.read_u64(function_pointer)?,
                }
            }
        };
        absolute_off
            .checked_sub(self.constraints.start)
            .ok_or(ScanError::Overflow {
                scan_name: self.scan.name,
            })
    }

    fn read_i32(&self, offset: u64) -> Result<i32, ScanError> {
        let mut bytes = [0u8; 4];
        self.read_bytes(offset, &mut bytes)?;
        Ok(i32::from_le_bytes(bytes))
    }

    fn read_u32(&self, offset: u64) -> Result<u32, ScanError> {
        let mut bytes = [0u8; 4];
        self.read_bytes(offset, &mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn read_u64(&self, offset: u64) -> Result<u64, ScanError> {
        let mut bytes = [0u8; 8];
        self.read_bytes(offset, &mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }
}
