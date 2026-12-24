pub mod error;

use {
    crate::{attached::AddressSize, pe::error::ParsePeError},
    pelite::{
        FileMap,
        pe32::Pe as Pe32,
        pe64::{Pe as Pe64, headers::SectionHeaders},
    },
    std::path::PathBuf,
};

pub struct PeParser {
    file_map: FileMap,
}

pub enum PeFile<'a> {
    Pe32(pelite::pe32::PeFile<'a>),
    Pe64(pelite::pe64::PeFile<'a>),
}

impl PeParser {
    pub fn new<T>(path: T) -> Result<Self, ParsePeError>
    where
        T: Into<PathBuf>,
    {
        let path = path.into();
        let file_map = FileMap::open(&path)?;

        Ok(Self { file_map })
    }

    fn pe_file(&self) -> Result<PeFile<'_>, ParsePeError> {
        if let Ok(pe) = pelite::pe64::PeFile::from_bytes(&self.file_map) {
            return Ok(PeFile::Pe64(pe));
        }

        let pe = pelite::pe32::PeFile::from_bytes(&self.file_map)?;

        Ok(PeFile::Pe32(pe))
    }

    pub fn version_info(&self) -> Result<(u16, u16, u16), ParsePeError> {
        let version_info = match self.pe_file()? {
            PeFile::Pe32(pe) => pe.resources()?.version_info()?,
            PeFile::Pe64(pe) => pe.resources()?.version_info()?,
        };

        let version = version_info
            .fixed()
            .ok_or(ParsePeError::MissingVersion)?
            .dwProductVersion;

        Ok((version.Major, version.Minor, version.Patch))
    }

    pub fn size_of_image(&self) -> Result<u32, ParsePeError> {
        let size = match self.pe_file()? {
            PeFile::Pe32(pe) => pe.optional_header().SizeOfImage,
            PeFile::Pe64(pe) => pe.optional_header().SizeOfImage,
        };

        Ok(size)
    }

    pub fn address_size(&self) -> Result<AddressSize, ParsePeError> {
        let size = match self.pe_file()? {
            PeFile::Pe32(_) => AddressSize::Bits32,
            PeFile::Pe64(_) => AddressSize::Bits64,
        };

        Ok(size)
    }

    pub fn section_headers(&self) -> Result<&SectionHeaders, ParsePeError> {
        let headers = match self.pe_file()? {
            PeFile::Pe32(pe) => pe.section_headers(),
            PeFile::Pe64(pe) => pe.section_headers(),
        };
        Ok(headers)
    }

    /// Where the module keeps the address of `function` from `dll`, counted
    /// from its base.
    pub fn import(&self, dll: &str, function: &str) -> Result<Option<u32>, ParsePeError> {
        macro_rules! find {
            ($pe:expr, $width:literal, $number:ty) => {{
                for descriptor in $pe.imports()? {
                    let name = descriptor.dll_name()?;
                    if !name.as_ref().eq_ignore_ascii_case(dll.as_bytes()) {
                        continue;
                    }
                    let image = descriptor.image();
                    let names = match image.OriginalFirstThunk {
                        0 => image.FirstThunk,
                        names => names,
                    };
                    // pelite's own reader wants the list aligned, which the one
                    // in Dark Souls III isn't.
                    let names = $pe.slice_bytes(names)?.as_chunks::<$width>().0;
                    let names = names.iter().map(|name| <$number>::from_le_bytes(*name));
                    for (index, name) in names.take_while(|name| *name != 0).enumerate() {
                        let by_number = 1 << (<$number>::BITS - 1);
                        // Two bytes in front of the name are a hint where to
                        // look it up.
                        if name & by_number == 0
                            && $pe.derva_c_str(name as u32 + 2)?.as_ref() == function.as_bytes()
                        {
                            return Ok(Some(image.FirstThunk + index as u32 * $width));
                        }
                    }
                }
            }};
        }
        match self.pe_file()? {
            PeFile::Pe32(pe) => find!(pe, 4, u32),
            PeFile::Pe64(pe) => find!(pe, 8, u64),
        }
        Ok(None)
    }
}
