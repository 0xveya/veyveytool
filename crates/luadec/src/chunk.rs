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

pub fn parse(data: &[u8]) -> Result<Chunk> {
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
    ensure!(layout.number == 8, "only double lua_Number is supported");
    r.f64()?; // test number
    let main = function(&mut r, &layout).context("main function")?;
    Ok(Chunk { layout, main })
}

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
    Ok(Some(shift_jis(&bytes[..len - 1])))
}

fn count(r: &mut Reader) -> Result<usize> {
    let n = r.i32()?;
    ensure!((0..10_000_000).contains(&n), "bad count {n}");
    Ok(n as usize)
}

fn function(r: &mut Reader, layout: &Layout) -> Result<Function> {
    let source = string(r, layout)?.unwrap_or_default();
    let line = r.i32()?;
    let upvalue_count = r.u8()?;
    let params = r.u8()?;
    let vararg = r.u8()? != 0;
    let max_stack = r.u8()?;
    let lines = count(r)?;
    r.skip(lines * 4)?;
    let mut locals = Vec::new();
    for _ in 0..count(r)? {
        let name = string(r, layout)?.unwrap_or_default();
        let start = r.i32()? as usize;
        let end = r.i32()? as usize;
        locals.push(Local { name, start, end });
    }
    let mut upvalues = Vec::new();
    for _ in 0..count(r)? {
        upvalues.push(string(r, layout)?.unwrap_or_default());
    }
    let mut constants = Vec::new();
    for _ in 0..count(r)? {
        constants.push(match r.u8()? {
            0 => Constant::Nil,
            1 => Constant::Bool(r.u8()? != 0),
            3 => Constant::Number(r.f64()?),
            4 => Constant::String(string(r, layout)?.unwrap_or_default()),
            other => anyhow::bail!("unknown constant type {other}"),
        });
    }
    let mut functions = Vec::new();
    for _ in 0..count(r)? {
        functions.push(function(r, layout)?);
    }
    let mut code = Vec::new();
    for _ in 0..count(r)? {
        code.push(r.u32()?);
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
