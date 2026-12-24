//! Lua 5.0 binary chunks ("\x1bLua\x50"), as compiled for DeS/DS1/DSR.
use anyhow::{Context, Result, ensure};
use veyveytool_formats::reader::{Reader, shift_jis};

#[derive(Clone, Debug, PartialEq)]
pub enum Constant {
    Nil,
    Bool(bool),
    Number(f64),
    String(String),
}

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub source: String,
    pub line: i32,
    pub upvalue_count: u8,
    pub params: u8,
    pub vararg: bool,
    pub max_stack: u8,
    pub locals: Vec<Local>,
    pub upvalues: Vec<String>,
    pub constants: Vec<Constant>,
    pub functions: Vec<Function>,
    pub code: Vec<u32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub size_t: usize,
    pub int: usize,
    pub op: u32,
    pub a: u32,
    pub b: u32,
    pub c: u32,
    pub number: usize,
}

#[derive(Clone, Debug)]
pub struct Chunk {
    pub layout: Layout,
    pub main: Function,
}

fn parse_header<'a>(data: &'a [u8]) -> Result<(Reader<'a>, Layout)> {
    let mut r = Reader::new(data);
    r.magic(b"\x1bLua")?;
    let version = r.u8()?;
    ensure!(
        version == 0x50,
        "Lua version {version:#x} is not 5.0 (HavokScript/5.1 chunks are not supported)"
    );
    r.big_endian = r.u8()? == 0;
    let int = r.u8()? as usize;
    let size_t = r.u8()? as usize;
    let instruction = r.u8()?;
    ensure!(
        instruction == 4,
        "unsupported instruction size {instruction}"
    );
    let layout = Layout {
        size_t,
        int,
        op: u32::from(r.u8()?),
        a: u32::from(r.u8()?),
        b: u32::from(r.u8()?),
        c: u32::from(r.u8()?),
        number: r.u8()? as usize,
    };
    ensure!(
        int == 4 && (size_t == 4 || size_t == 8),
        "unsupported int/size_t sizes"
    );
    ensure!(
        layout.op + layout.a + layout.b + layout.c == u32::BITS,
        "the parts of an instruction don't fill it"
    );
    ensure!(
        (1..=8).contains(&layout.op)
            && [layout.a, layout.b, layout.c]
                .iter()
                .all(|bits| (1..=16).contains(bits)),
        "unsupported instruction parts"
    );
    ensure!(layout.number == 8, "only double lua_Number is supported");
    r.f64()?; // test number
    Ok((r, layout))
}

pub fn parse(data: &[u8]) -> Result<Chunk> {
    let (mut r, layout) = parse_header(data)?;
    let main = function(&mut r, &layout, 0).context("main function")?;
    Ok(Chunk { layout, main })
}

/// Fast header-only scanner returning only the string constants of the main chunk.
/// Skips lines, locals, upvalues, child functions, and bytecode without allocating them.
pub fn main_string_constants(data: &[u8]) -> Result<Vec<String>> {
    let (mut r, layout) = parse_header(data)?;
    skip_string(&mut r, &layout)?; // source
    r.skip(8)?; // line (i32) + upvalue_count + params + vararg + max_stack
    let lines = count(&mut r)?;
    r.skip(lines.checked_mul(4).context("line table overflow")?)?;
    let locals = count(&mut r)?;
    for _ in 0..locals {
        skip_string(&mut r, &layout)?;
        r.skip(8)?; // start + end
    }
    let upvalues = count(&mut r)?;
    for _ in 0..upvalues {
        skip_string(&mut r, &layout)?;
    }
    let n = count(&mut r)?;
    let mut out = Vec::with_capacity(capacity(&r, n, 2));
    for _ in 0..n {
        match r.u8()? {
            0 => {}
            1 => {
                r.skip(1)?;
            }
            3 => {
                r.skip(8)?;
            }
            4 => {
                if let Some(s) = string(&mut r, &layout)? {
                    out.push(s);
                } else {
                    out.push(String::new());
                }
            }
            other => anyhow::bail!("unknown constant type {other}"),
        }
    }
    Ok(out)
}

#[inline]
fn skip_string(r: &mut Reader, layout: &Layout) -> Result<()> {
    let len = if layout.size_t == 8 {
        r.u64()? as usize
    } else {
        r.u32()? as usize
    };
    if len > 0 {
        r.skip(len)?;
    }
    Ok(())
}

#[inline]
fn string(r: &mut Reader, layout: &Layout) -> Result<Option<String>> {
    let len = if layout.size_t == 8 {
        r.u64()? as usize
    } else {
        r.u32()? as usize
    };
    if len == 0 {
        return Ok(None);
    }
    let bytes = r.bytes(len)?;
    let slice = &bytes[..len - 1];
    if slice.is_ascii() {
        // SAFETY: ASCII bytes are always valid UTF-8.
        return Ok(Some(unsafe { String::from_utf8_unchecked(slice.to_vec()) }));
    }
    Ok(Some(shift_jis(slice)))
}

#[inline]
fn count(r: &mut Reader) -> Result<usize> {
    let n = r.i32()?;
    ensure!((0..10_000_000).contains(&n), "bad count {n}");
    Ok(n as usize)
}

/// Up-front capacity for `n` records of at least `min_size` bytes each: the
/// count, but never more than the remaining bytes could hold, and at most
/// [`MAX_RESERVE`] so reservations held while nested functions parse stay small.
#[inline]
fn capacity(r: &Reader, n: usize, min_size: usize) -> usize {
    n.min(r.len().saturating_sub(r.pos()) / min_size.max(1))
        .min(MAX_RESERVE)
}

/// Largest up-front reservation per list; longer lists grow as they parse.
const MAX_RESERVE: usize = 4096;

/// As deep as Lua's own compiler lets functions nest.
const MAX_DEPTH: usize = 200;

fn function(r: &mut Reader, layout: &Layout, depth: usize) -> Result<Function> {
    ensure!(depth < MAX_DEPTH, "functions nested too deep");
    let source = string(r, layout)?.unwrap_or_default();
    let line = r.i32()?;
    let upvalue_count = r.u8()?;
    let params = r.u8()?;
    let vararg = r.u8()? != 0;
    let max_stack = r.u8()?;
    let lines = count(r)?;
    r.skip(lines * 4)?;
    let n = count(r)?;
    let mut locals = Vec::with_capacity(capacity(r, n, 12));
    for _ in 0..n {
        let name = string(r, layout)?.unwrap_or_default();
        let start = r.i32()? as usize;
        let end = r.i32()? as usize;
        locals.push(Local { name, start, end });
    }
    let n = count(r)?;
    let mut upvalues = Vec::with_capacity(capacity(r, n, 4));
    for _ in 0..n {
        upvalues.push(string(r, layout)?.unwrap_or_default());
    }
    let n = count(r)?;
    let mut constants = Vec::with_capacity(capacity(r, n, 1));
    for _ in 0..n {
        constants.push(match r.u8()? {
            0 => Constant::Nil,
            1 => Constant::Bool(r.u8()? != 0),
            3 => Constant::Number(r.f64()?),
            4 => Constant::String(string(r, layout)?.unwrap_or_default()),
            other => anyhow::bail!("unknown constant type {other}"),
        });
    }
    // Grown as parsed: nested functions would each reserve against the same
    // remaining bytes while their parents' reservations are still alive.
    let mut functions = Vec::new();
    for _ in 0..count(r)? {
        functions.push(function(r, layout, depth + 1)?);
    }
    let n = count(r)?;
    let raw_code = r.bytes(n.checked_mul(4).context("code table overflow")?)?;
    let mut code: Vec<u32> = Vec::with_capacity(n);
    if !r.big_endian && cfg!(target_endian = "little") {
        // SAFETY: `raw_code.len() == n * 4` and `code` has capacity `n`; copying
        // bytes into uninitialized `u32` elements on little-endian matches `from_le_bytes`.
        unsafe {
            std::ptr::copy_nonoverlapping(raw_code.as_ptr(), code.as_mut_ptr().cast::<u8>(), n * 4);
            code.set_len(n);
        }
    } else if r.big_endian {
        code.extend(
            raw_code
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&c| u32::from_be_bytes(c)),
        );
    } else {
        code.extend(
            raw_code
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&c| u32::from_le_bytes(c)),
        );
    }
    Ok(Function {
        source,
        line,
        upvalue_count,
        params,
        vararg,
        max_stack,
        locals,
        upvalues,
        constants,
        functions,
        code,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `depth` functions in each other, without any code.
    fn nested(sizes: [u8; 4], depth: usize) -> Vec<u8> {
        let mut data = b"\x1bLua\x50\x01\x04\x04\x04".to_vec();
        data.extend(sizes);
        data.push(8);
        data.extend(0f64.to_le_bytes());
        for level in 1..=depth {
            // No name, line, flags, lines, locals, upvalues and constants.
            data.extend([0; 4 + 4 + 4 + 4 * 4]);
            data.extend(u32::from(level < depth).to_le_bytes());
        }
        // The length of the code of each.
        data.resize(data.len() + depth * 4, 0);
        data
    }

    #[test]
    fn functions_can_only_nest_so_deep() {
        let mut function = &parse(&nested([6, 8, 9, 9], 200)).unwrap().main;
        let mut depth = 1;
        while let Some(inner) = function.functions.first() {
            (function, depth) = (inner, depth + 1);
        }
        assert_eq!(depth, 200);
        assert!(parse(&nested([6, 8, 9, 9], 100_000)).is_err());
    }

    #[test]
    fn instructions_have_32_bits() {
        assert!(parse(&nested([6, 9, 9, 8], 1)).is_ok());
        for sizes in [
            [6, 8, 9, 255],
            [33, 0, 0, 0],
            [6, 8, 9, 8],
            [32, 0, 0, 0],
            [9, 7, 8, 8],
            [6, 17, 8, 1],
            [8, 8, 16, 0],
        ] {
            assert!(parse(&nested(sizes, 1)).is_err(), "{sizes:?}");
        }
    }
}
