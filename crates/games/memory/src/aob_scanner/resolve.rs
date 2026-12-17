use {
    crate::{
        address::{WIN32_PREFFERED_IMAGE_BASE, WIN64_PREFFERED_IMAGE_BASE},
        aob_scanner::{AobScanner, FileWithPath, ScanError, ScanLocation, pattern::AddressingMode},
        attached::{self, AddressSize},
        pe::{PeParser, error::ParsePeError},
    },
    std::path::Path,
};

struct PeSection {
    raw_start: u64,
    raw_end: u64,
    virtual_start: u64,
    virtual_end: u64,
}

pub(super) struct DiskPeInfo {
    address_size: AddressSize,
    sections: Vec<PeSection>,
}

impl DiskPeInfo {
    fn load(path: &Path) -> Result<Self, ParsePeError> {
        let image = PeParser::new(path)?;
        let address_size = image.address_size()?;
        let sections = image
            .section_headers()?
            .iter()
            .map(|section| {
                let raw_start = section.PointerToRawData as u64;
                let raw_size = section.SizeOfRawData as u64;
                let virtual_start = section.VirtualAddress as u64;
                PeSection {
                    raw_start,
                    raw_end: raw_start + raw_size,
                    virtual_start,
                    virtual_end: virtual_start + raw_size,
                }
            })
            .collect();

        Ok(Self {
            address_size,
            sections,
        })
    }

    fn file_offset_to_rva(&self, file_offset: u64) -> u64 {
        for section in &self.sections {
            if file_offset >= section.raw_start && file_offset < section.raw_end {
                return section.virtual_start + (file_offset - section.raw_start);
            }
        }
        panic!("Found offset is not in any section");
    }

    fn rva_to_file_offset(&self, rva: u64) -> u64 {
        for section in &self.sections {
            if rva >= section.virtual_start && rva < section.virtual_end {
                return section.raw_start + (rva - section.virtual_start);
            }
        }
        panic!("RVA is not in any section");
    }
}

impl FileWithPath {
    fn pe_info(&self) -> Result<&DiskPeInfo, ParsePeError> {
        if let Some(info) = self.pe.get() {
            return Ok(info);
        }
        let info = DiskPeInfo::load(&self.path)?;
        let _ = self.pe.set(info);
        Ok(self.pe.get().unwrap())
    }
}

impl AobScanner {
    pub(super) fn resolve_address(&self, offset: u64) -> Result<u64, ScanError> {
        let offset = offset
            .checked_add_signed(self.scan.offset)
            .ok_or(ScanError::Overflow {
                scan_name: self.scan.name,
            })?;

        let resolved =
            match &self.location {
                ScanLocation::Disk(f) => {
                    let file_offset = offset;
                    let pe = f.pe_info()?;
                    let rva = pe.file_offset_to_rva(file_offset);

                    match self.scan.scan_mode {
                        AddressingMode::Absolute => rva,
                        AddressingMode::Direct32 => (self.read_u32(file_offset)? as u64)
                            .saturating_sub(WIN32_PREFFERED_IMAGE_BASE),
                        AddressingMode::Relative {
                            bytes_to_next_instr,
                        } => {
                            let rel_offset = self.read_i32(file_offset)?;

                            rva.checked_add_signed(rel_offset as i64 + bytes_to_next_instr as i64)
                                .ok_or(ScanError::OverflowRelative {
                                    scan_name: self.scan.name,
                                })?
                        }
                        AddressingMode::VfTableRelative { table_offset } => {
                            let rel_offset = self.read_i32(file_offset)?;

                            let table = rva.checked_add_signed(rel_offset as i64 + 4).ok_or(
                                ScanError::OverflowRelative {
                                    scan_name: self.scan.name,
                                },
                            )?;

                            let target_rva = table.checked_add(table_offset).ok_or(
                                ScanError::OverflowRelative {
                                    scan_name: self.scan.name,
                                },
                            )?;
                            let function_pointer = pe.rva_to_file_offset(target_rva);

                            match pe.address_size {
                                AddressSize::Bits32 => (self.read_u32(function_pointer)? as u64)
                                    .saturating_sub(WIN32_PREFFERED_IMAGE_BASE),
                                AddressSize::Bits64 => self
                                    .read_u64(function_pointer)?
                                    .saturating_sub(WIN64_PREFFERED_IMAGE_BASE),
                            }
                        }
                    }
                }

                ScanLocation::Memory => {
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

                            let function_pointer = table.checked_add(table_offset).ok_or(
                                ScanError::OverflowRelative {
                                    scan_name: self.scan.name,
                                },
                            )?;

                            match attached::is_32() {
                                true => self.read_u32(function_pointer)? as u64,
                                false => self.read_u64(function_pointer)?,
                            }
                        }
                    };
                    absolute_off.saturating_sub(attached::module_base())
                }
            };

        Ok(resolved)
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
