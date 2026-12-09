//! A bounds-checked byte cursor for FromSoftware's little/big-endian formats.
use anyhow::{Result, bail, ensure};

#[derive(Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    pub big_endian: bool,
}

macro_rules! read_num {
    ($name:ident, $at:ident, $ty:ty) => {
        pub fn $name(&mut self) -> Result<$ty> {
            let value = self.$at(self.pos)?;
            self.pos += std::mem::size_of::<$ty>();
            Ok(value)
        }
        pub fn $at(&self, at: usize) -> Result<$ty> {
            let bytes = self.slice(at, std::mem::size_of::<$ty>())?;
            let array = bytes.try_into().expect("sized slice");
            Ok(if self.big_endian {
                <$ty>::from_be_bytes(array)
            } else {
                <$ty>::from_le_bytes(array)
            })
        }
    };
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            big_endian: false,
        }
    }
    pub fn big(data: &'a [u8]) -> Self {
        Self {
            big_endian: true,
            ..Self::new(data)
        }
    }
    pub fn data(&self) -> &'a [u8] {
        self.data
    }
    pub fn len(&self) -> usize {
        self.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn pos(&self) -> usize {
        self.pos
    }
    pub fn seek(&mut self, pos: usize) -> Result<()> {
        ensure!(
            pos <= self.data.len(),
            "offset {pos:#x} is past the end ({:#x})",
            self.data.len()
        );
        self.pos = pos;
        Ok(())
    }
    pub fn skip(&mut self, count: usize) -> Result<()> {
        match self.pos.checked_add(count) {
            Some(pos) => self.seek(pos),
            None => bail!("skip of {count} bytes at {:#x} overflows", self.pos),
        }
    }
    /// Checks that `count` records of `stride` bytes starting at `at` lie inside
    /// the data and returns `count`. Use it before allocating from a file-supplied count.
    pub fn table(&self, at: usize, count: usize, stride: usize) -> Result<usize> {
        let fits = count
            .checked_mul(stride)
            .and_then(|len| at.checked_add(len))
            .is_some_and(|end| end <= self.data.len());
        ensure!(
            fits,
            "table of {count} x {stride} bytes at {at:#x} is past the end ({:#x})",
            self.data.len()
        );
        Ok(count)
    }
    pub fn slice(&self, at: usize, len: usize) -> Result<&'a [u8]> {
        match at.checked_add(len) {
            Some(end) if end <= self.data.len() => Ok(&self.data[at..end]),
            _ => bail!(
                "read of {len} bytes at {at:#x} is past the end ({:#x})",
                self.data.len()
            ),
        }
    }
    pub fn bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let slice = self.slice(self.pos, len)?;
        self.pos += len;
        Ok(slice)
    }
    pub fn magic(&mut self, expected: &[u8]) -> Result<()> {
        let found = self.bytes(expected.len())?;
        ensure!(
            found == expected,
            "expected magic {:?}, found {:?}",
            String::from_utf8_lossy(expected),
            String::from_utf8_lossy(found)
        );
        Ok(())
    }
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }
    pub fn u8_at(&self, at: usize) -> Result<u8> {
        Ok(self.slice(at, 1)?[0])
    }
    read_num!(u16, u16_at, u16);
    read_num!(i16, i16_at, i16);
    read_num!(u32, u32_at, u32);
    read_num!(i32, i32_at, i32);
    read_num!(u64, u64_at, u64);
    read_num!(i64, i64_at, i64);
    read_num!(f32, f32_at, f32);
    read_num!(f64, f64_at, f64);

    /// A 32- or 64-bit offset/count, as chosen by the format.
    pub fn varint(&mut self, wide: bool) -> Result<u64> {
        if wide {
            self.u64()
        } else {
            Ok(u64::from(self.u32()?))
        }
    }

    /// A null-terminated UTF-16 string at `at`.
    pub fn utf16_at(&self, at: usize) -> Result<String> {
        let mut units = Vec::new();
        let mut cursor = at;
        loop {
            let unit = self.u16_at(cursor)?;
            if unit == 0 {
                break;
            }
            units.push(unit);
            cursor += 2;
        }
        Ok(String::from_utf16_lossy(&units))
    }

    /// A null-terminated Shift-JIS string at `at`.
    pub fn sjis_at(&self, at: usize) -> Result<String> {
        ensure!(
            at < self.data.len(),
            "string offset {at:#x} is past the end"
        );
        let rest = &self.data[at..];
        let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
        Ok(shift_jis(&rest[..end]))
    }
}

pub fn shift_jis(bytes: &[u8]) -> String {
    let (text, _, _) = encoding_rs::SHIFT_JIS.decode(bytes);
    text.into_owned()
}
