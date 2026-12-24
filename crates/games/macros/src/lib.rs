use {
    proc_macro::TokenStream,
    quote::quote,
    syn::{
        parse::{Parse, ParseStream},
        *,
    },
};

enum CaveBaseArgs {
    Raw(u64),
    ArchSpecific { x86: u64, x64: u64 },
}

impl Parse for CaveBaseArgs {
    fn parse(input: parse::ParseStream) -> Result<Self> {
        if input.peek(syn::LitInt) {
            let value = parse_hex(input)?;

            if !input.is_empty() {
                return Err(input.error("expected a single hexadecimal number"));
            }

            return Ok(CaveBaseArgs::Raw(value));
        }

        let first_name: Ident = input.parse()?;
        input.parse::<Token![=]>()?;
        let first_value = parse_hex(input)?;

        input.parse::<Token![,]>()?;

        let second_name: Ident = input.parse()?;
        input.parse::<Token![=]>()?;
        let second_value = parse_hex(input)?;

        if !input.is_empty() {
            return Err(input.error("unexpected tokens"));
        }

        match (
            first_name.to_string().as_str(),
            second_name.to_string().as_str(),
        ) {
            ("x86", "x64") => Ok(CaveBaseArgs::ArchSpecific {
                x86: first_value,
                x64: second_value,
            }),

            ("x64", "x86") => Ok(CaveBaseArgs::ArchSpecific {
                x86: second_value,
                x64: first_value,
            }),

            _ => Err(syn::Error::new(
                first_name.span(),
                "expected `x86` and `x64`",
            )),
        }
    }
}

fn parse_hex(input: ParseStream) -> Result<u64> {
    let lit: syn::LitInt = input.parse()?;
    let text = lit.to_string();

    if !text.starts_with("0x") {
        return Err(syn::Error::new(lit.span(), "expected a hexadecimal number"));
    }

    u64::from_str_radix(&text[2..], 16)
        .map_err(|_| syn::Error::new(lit.span(), "invalid hexadecimal number"))
}

#[proc_macro_attribute]
pub fn code_cave(args: TokenStream, input: TokenStream) -> TokenStream {
    let args = parse_macro_input!(args as CaveBaseArgs);
    let input = parse_macro_input!(input as DeriveInput);
    let struct_name = &input.ident;

    let base_offset = match args {
        CaveBaseArgs::Raw(off) => {
            quote! { #off }
        }
        CaveBaseArgs::ArchSpecific { x86, x64 } => {
            quote! {
                match veyveytool_memory::attached::is_32() {
                    true => #x86,
                    false => #x64,
                }
            }
        }
    };

    let derive = quote! {
        #[repr(u64)]
        #[derive(Clone, Copy, Debug, strum::EnumIter)]
        #input
    };

    let address = quote! {
        impl veyveytool_memory::address::Address for #struct_name {
            fn u64_address(&self) -> u64 {
                veyveytool_memory::attached::module_base()
                    .saturating_add(#base_offset)
                    .saturating_add(*self as u64)
            }

            fn game(&self) -> Option<veyveytool_memory::game_version::Game> {
                Some(crate::mem::crate_game())
            }
        }
    };

    let u64 = quote! {
        impl From<#struct_name> for u64 {
            fn from(value: #struct_name) -> u64 {
                <#struct_name as veyveytool_memory::address::Address>::u64_address(&value)
            }
        }
    };

    let patch = quote! {
        impl veyveytool_memory::asm::Patch<veyveytool_memory::address::POINTER> for #struct_name {
            fn patch(self, fun: &mut veyveytool_memory::asm::AsmFunction, relocation: &'static str) {
                let addr = <Self as veyveytool_memory::address::Address>::u64_address(&self);
                let bytes: &[u8] = if veyveytool_memory::attached::is_32() {
                    &(addr as u32).to_le_bytes()
                } else {
                    &addr.to_le_bytes()
                };
                veyveytool_memory::asm::patch_asm_fun(fun, relocation, bytes);
            }
        }
    };

    let output = quote! {
        #derive
        #address
        #u64
        #patch
    };

    output.into()
}

fn pascal_to_snake(s: &str) -> String {
    let mut result = String::new();

    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() {
            if i != 0 {
                result.push('_');
            }
            result.extend(c.to_lowercase());
        } else {
            result.push(c);
        }
    }

    result
}

#[proc_macro_attribute]
pub fn base_address(_args: TokenStream, input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let struct_name = &input.ident;

    let variants = match &input.data {
        syn::Data::Enum(data) => &data.variants,
        _ => panic!("expected an enum"),
    };

    let generated = variants.iter().map(|variant| {
        let variant_name = &variant.ident;

        let name = syn::Ident::new(
            &pascal_to_snake(&variant_name.to_string()),
            variant_name.span(),
        );

        quote! {
            Self::#variant_name => module_offsets.#name
        }
    });

    let derive = quote! {
        #[repr(u64)]
        #[derive(Clone, Copy, Debug)]
        #input
    };

    let address = quote! {
        impl veyveytool_memory::address::Address for #struct_name {
            fn u64_address(&self) -> u64 {
                let module_offsets = crate::offsets::module_offsets::r#struct::module_offsets();
                let offset = match self {
                    #(#generated),*
                };
                veyveytool_memory::attached::module_base() + offset
            }

            fn game(&self) -> Option<veyveytool_memory::game_version::Game> {
                Some(crate::mem::crate_game())
            }
        }
    };

    let u64 = quote! {
        impl From<#struct_name> for u64 {
            fn from(value: #struct_name) -> u64 {
                <#struct_name as veyveytool_memory::address::Address>::u64_address(&value)
            }
        }
    };

    let patch = quote! {
        impl veyveytool_memory::asm::Patch<veyveytool_memory::address::POINTER> for #struct_name {
            fn patch(self, fun: &mut veyveytool_memory::asm::AsmFunction, relocation: &'static str) {
                let addr = <Self as veyveytool_memory::address::Address>::u64_address(&self);
                let bytes: &[u8] = if veyveytool_memory::attached::is_32() {
                    &(addr as u32).to_le_bytes()
                } else {
                    &addr.to_le_bytes()
                };
                veyveytool_memory::asm::patch_asm_fun(fun, relocation, bytes);
            }
        }
    };

    let output = quote! {
        #derive
        #address
        #u64
        #patch
    };

    output.into()
}

#[proc_macro]
pub fn addresses(input: TokenStream) -> TokenStream {
    let path = parse_macro_input!(input as LitStr);
    address_table(&path).unwrap_or_else(|e| e.to_compile_error().into())
}

fn address_table(path: &LitStr) -> Result<TokenStream> {
    let file = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join(path.value());
    let source = std::fs::read_to_string(&file).map_err(|e| Error::new(path.span(), e))?;
    let mut lines = source.lines();
    let header: Vec<_> = lines.next().unwrap_or("").split('\t').collect();
    let mut output =
        quote! { const _: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", #path)); };
    let mut variants = Vec::new();
    let mut arms = Vec::new();
    let ident = |s: &&str| syn::parse_str::<Ident>(s);
    let integer = |s: &&str| syn::parse_str::<LitInt>(s);
    for (i, line) in lines.enumerate() {
        let row: Vec<_> = line.split('\t').collect();
        let error =
            |msg: &str| Error::new(path.span(), format!("{}:{}: {msg}", path.value(), i + 2));
        if row.len() != header.len() || row.iter().any(|cell| cell.is_empty()) {
            return Err(error("missing or extra field"));
        }
        let symbol = ident(&row[0]).map_err(|_| error("invalid symbol"))?;
        match header.as_slice() {
            ["version", fields @ ..] => {
                let fields = fields.iter().map(ident).collect::<Result<Vec<_>>>()?;
                let values = row[1..].iter().map(integer).collect::<Result<Vec<_>>>()?;
                output.extend(quote!{ pub const #symbol: ModuleOffsets = ModuleOffsets { #(#fields: #values),* }; });
            }
            ["offset", versions @ ..] => {
                let versions = versions.iter().map(ident).collect::<Result<Vec<_>>>()?;
                let values = row[1..].iter().map(integer).collect::<Result<Vec<_>>>()?;
                arms.push(quote!{ Self::#symbol => match version { #(DarkSouls1Version::#versions => #values),* } });
                variants.push(symbol);
            }
            ["symbol", "name", "origin", "offset", "mode", "pattern"] => {
                let name = row[1];
                let origin = integer(&row[2])?;
                let offset = match row[3].strip_prefix("-0x") {
                    Some(hex) => i64::from_str_radix(hex, 16).map(|v| -v),
                    None => match row[3].strip_prefix("0x") {
                        Some(hex) => i64::from_str_radix(hex, 16),
                        None => row[3].parse(),
                    },
                }
                .map_err(|_| error("invalid offset"))?;
                let mode = match row[4].split_once(':').unwrap_or((row[4], "")) {
                    ("Absolute", "") => quote!(Absolute),
                    ("Direct32", "") => quote!(Direct32),
                    ("Relative", n) => {
                        let n = integer(&n)?;
                        quote!(Relative {bytes_to_next_instr: #n})
                    }
                    ("VfTableRelative", n) => {
                        let n = integer(&n)?;
                        quote!(VfTableRelative {table_offset: #n})
                    }
                    _ => return Err(error("invalid addressing mode")),
                };
                let pattern = row[5];
                if !pattern.split_whitespace().any(|b| b != "?")
                    || pattern
                        .split_whitespace()
                        .any(|b| b != "?" && u8::from_str_radix(b, 16).is_err())
                {
                    return Err(error("invalid byte pattern"));
                }
                let types = quote!(veyveytool_memory::aob_scanner::pattern);
                output.extend(quote! {
                    pub const #symbol: #types::AobScan = #types::AobScan {
                        name:#name, scan_origin:#origin, offset:#offset, pattern:#pattern,
                        scan_mode: #types::AddressingMode::#mode,
                    };
                });
            }
            _ => return Err(error("unknown address table header")),
        }
    }
    if !variants.is_empty() {
        output.extend(quote! {
            #[derive(Clone, Copy)]
            pub(crate) enum Offset { #(#variants),* }
            impl Offset {
                fn rva(self, version: DarkSouls1Version) -> u64 { match self { #(#arms),* } }
            }
        });
    }
    Ok(output.into())
}

/// Assemble every `.s` file in a crate-relative folder at compile time:
/// `asm_folder!("src/resources/asm")`, or `asm_folder!("...", x86)` for
/// 32-bit code. Expands to a `veyveytool_memory::asm::AsmFolder` holding each
/// file's `.text` bytes and the symbols it references, in order.
#[proc_macro]
pub fn asm_folder(input: TokenStream) -> TokenStream {
    struct Args {
        path: LitStr,
        x86: bool,
    }
    impl Parse for Args {
        fn parse(input: ParseStream) -> Result<Self> {
            let path = input.parse()?;
            let x86 = if input.parse::<Option<Token![,]>>()?.is_some() {
                let arch: Ident = input.parse()?;
                if arch != "x86" {
                    return Err(Error::new(arch.span(), "expected x86"));
                }
                true
            } else {
                false
            };
            Ok(Self { path, x86 })
        }
    }
    let args = parse_macro_input!(input as Args);
    assemble_folder(&args.path, args.x86).unwrap_or_else(|e| e.to_compile_error().into())
}

/// Whether a place in the code counts from itself, and its size in bytes.
fn field(
    kind: object::RelocationKind,
    bits: u8,
    flags: object::RelocationFlags,
) -> Option<(bool, u8)> {
    use object::{RelocationFlags, RelocationKind};
    /// How MinGW's assembler marks a value within an address, as in
    /// `[rax + offset]`, with one byte or four. `object` doesn't know them.
    const BYTE: u16 = 15;
    const SIGNED_32: u16 = 17;
    let relative = match kind {
        RelocationKind::Absolute => false,
        RelocationKind::Relative | RelocationKind::PltRelative => true,
        _ => {
            return match flags {
                RelocationFlags::Coff { typ: BYTE } => Some((false, 1)),
                RelocationFlags::Coff { typ: SIGNED_32 } => Some((false, 4)),
                _ => None,
            };
        }
    };
    matches!(bits, 8 | 32 | 64).then_some((relative, bits / 8))
}

/// Appended to every template so its length excludes section padding.
const END_LABEL: &str = "__veyveytool_template_end";

fn assemble_folder(path: &LitStr, x86: bool) -> Result<TokenStream> {
    use object::{Object, ObjectSection, ObjectSymbol, RelocationTarget};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    let error = |msg: String| Error::new(path.span(), msg);
    let dir = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join(path.value());
    let mut sources: Vec<_> = std::fs::read_dir(&dir)
        .map_err(|e| error(format!("{}: {e}", dir.display())))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "s"))
        .collect();
    sources.sort();
    let mut functions = Vec::new();
    let mut tracked = Vec::new();
    for source in &sources {
        let name = source.file_stem().unwrap().to_string_lossy().into_owned();
        let object_path = std::env::temp_dir().join(format!(
            "veyveytool-asm-{}-{}-{name}.o",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // COFF (MinGW on Windows) pads .text to 16 bytes, so a template
        // would carry trailing nops past its `ret`. Mark the real end.
        let text_source = std::fs::read_to_string(source).map_err(|e| error(e.to_string()))?;
        let source_path = object_path.with_extension("s");
        std::fs::write(
            &source_path,
            format!("{text_source}\n.text\n{END_LABEL}:\n"),
        )
        .map_err(|e| error(e.to_string()))?;
        // VEYVEYTOOL_ASM_CC picks another assembler driver, e.g. MinGW's gcc
        // to check the Windows object format from Linux.
        let compiler = std::env::var_os("VEYVEYTOOL_ASM_CC").unwrap_or_else(|| "gcc".into());
        let mut gcc = std::process::Command::new(compiler);
        gcc.arg("-c");
        if x86 {
            gcc.arg("-m32");
        }
        let output = gcc
            .arg(&source_path)
            .args(["-Wa,-msyntax=intel", "-Wa,-mnaked-reg", "-o"])
            .arg(&object_path)
            .output()
            .map_err(|e| error(format!("running gcc: {e}")))?;
        if !output.status.success() {
            return Err(error(format!(
                "assembling {}:\n{}",
                source.display(),
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        let _ = std::fs::remove_file(&source_path);
        let bytes = std::fs::read(&object_path).map_err(|e| error(e.to_string()))?;
        let _ = std::fs::remove_file(&object_path);
        let file = object::File::parse(&*bytes).map_err(|e| error(e.to_string()))?;
        let text = file
            .section_by_name(".text")
            .ok_or_else(|| error(format!("{name}: no .text")))?;
        let code = text.data().map_err(|e| error(e.to_string()))?;
        let end = file
            .symbols()
            .find(|symbol| symbol.name() == Ok(END_LABEL))
            .map(|symbol| symbol.address() - text.address())
            .ok_or_else(|| error(format!("{name}: end label missing")))?;
        let code = &code[..usize::try_from(end)
            .ok()
            .filter(|&end| end <= code.len())
            .ok_or_else(|| error(format!("{name}: end label past .text")))?];
        let mut relocations = Vec::new();
        for (offset, relocation) in text.relocations() {
            if let RelocationTarget::Symbol(index) = relocation.target() {
                let symbol = file
                    .symbol_by_index(index)
                    .and_then(|s| s.name().map(str::to_owned))
                    .map_err(|e| error(e.to_string()))?;
                let offset = u32::try_from(offset).map_err(|e| error(e.to_string()))?;
                let (relative, size) =
                    field(relocation.kind(), relocation.size(), relocation.flags())
                        .ok_or_else(|| error(format!("{name}: can't fill in {symbol}")))?;
                let mut addend = relocation.addend();
                if relocation.has_implicit_addend() {
                    let at = offset as usize;
                    addend = addend.wrapping_add(match size {
                        1 => i8::from_le_bytes([code[at]]).into(),
                        4 => i32::from_le_bytes(code[at..at + 4].try_into().unwrap()).into(),
                        _ => i64::from_le_bytes(code[at..at + 8].try_into().unwrap()),
                    });
                }
                relocations.push(quote! {
                    ::veyveytool_memory::asm::Relocation {
                        symbol: #symbol,
                        offset: #offset,
                        size: #size,
                        relative: #relative,
                        addend: #addend,
                    }
                });
            }
        }
        let file_path = source.to_string_lossy().into_owned();
        tracked.push(quote! { include_bytes!(#file_path) });
        functions.push(quote! {
            ::veyveytool_memory::asm::AsmTemplate {
                name: #name,
                bytes: &[#(#code),*],
                relocations: &[#(#relocations),*],
            }
        });
    }
    Ok(quote! {{
        // Rebuild when a source changes.
        const _: &[&[u8]] = &[#(#tracked),*];
        ::veyveytool_memory::asm::AsmFolder { functions: &[#(#functions),*] }
    }}
    .into())
}

/// A static table from a crate-relative TSV file:
/// `table!(Item, "src/resources/weapons.tsv", ..Item::weapon())`.
///
/// The header names the struct's fields. A `:str` suffix marks a text column;
/// other cells are Rust expressions (`0x1f`, `Some(3)`, `[1., 2., 3.]`). An
/// empty cell leaves the field to the optional `..base` expression. Expands to
/// an array of struct literals in file order.
#[proc_macro]
pub fn table(input: TokenStream) -> TokenStream {
    struct Args {
        ty: Path,
        path: LitStr,
        base: Option<Expr>,
    }
    impl Parse for Args {
        fn parse(input: ParseStream) -> Result<Self> {
            let ty = input.parse()?;
            input.parse::<Token![,]>()?;
            let path = input.parse()?;
            let base = if input.parse::<Option<Token![,]>>()?.is_some() {
                input.parse::<Token![..]>()?;
                Some(input.parse()?)
            } else {
                None
            };
            Ok(Self { ty, path, base })
        }
    }
    let args = parse_macro_input!(input as Args);
    struct_table(&args.ty, &args.path, args.base.as_ref())
        .unwrap_or_else(|e| e.to_compile_error().into())
}

fn struct_table(ty: &Path, path: &LitStr, base: Option<&Expr>) -> Result<TokenStream> {
    let file = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .join(path.value());
    let source = std::fs::read_to_string(&file).map_err(|e| Error::new(path.span(), e))?;
    let mut lines = source.lines();
    let mut columns = Vec::new();
    for name in lines.next().unwrap_or("").split('\t') {
        let (field, text) = match name.strip_suffix(":str") {
            Some(field) => (field, true),
            None => (name, false),
        };
        let field = syn::parse_str::<Ident>(field)
            .map_err(|_| Error::new(path.span(), format!("invalid column {name}")))?;
        columns.push((field, text));
    }
    let rest = base.map(|b| quote! { ..#b });
    let mut rows = Vec::new();
    for (i, line) in lines.enumerate().filter(|(_, l)| !l.is_empty()) {
        let error =
            |msg: &str| Error::new(path.span(), format!("{}:{}: {msg}", path.value(), i + 2));
        let cells: Vec<_> = line.split('\t').collect();
        if cells.len() != columns.len() {
            return Err(error("wrong number of fields"));
        }
        let mut fields = Vec::new();
        for ((field, text), cell) in columns.iter().zip(cells) {
            if cell.is_empty() && !*text {
                if base.is_none() {
                    return Err(error(&format!("{field} is empty and there is no default")));
                }
                continue;
            }
            let value = if *text {
                let value = cell.replace("\\t", "\t").replace("\\n", "\n");
                quote! { #value }
            } else {
                let expr =
                    syn::parse_str::<Expr>(cell).map_err(|e| error(&format!("{field}: {e}")))?;
                quote! { #expr }
            };
            fields.push(quote! { #field: #value });
        }
        rows.push(quote! { #ty { #(#fields,)* #rest } });
    }
    Ok(quote! {{
        const _: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", #path));
        [#(#rows),*]
    }}
    .into())
}

#[cfg(test)]
mod tests {
    use super::field;
    use object::{RelocationFlags, RelocationKind};

    #[test]
    fn places_mingw_marks_in_its_own_way_are_known() {
        let coff = |typ| RelocationFlags::Coff { typ };
        // `call`, `movabs` and `[rax + offset]`, as MinGW writes them.
        let call = field(RelocationKind::Relative, 32, coff(4));
        let address = field(RelocationKind::Absolute, 64, coff(1));
        let offset = field(RelocationKind::Unknown, 0, coff(17));
        assert_eq!(call, Some((true, 4)));
        assert_eq!(address, Some((false, 8)));
        assert_eq!(offset, Some((false, 4)));
        let byte = field(RelocationKind::Unknown, 0, coff(15));
        assert_eq!(byte, Some((false, 1)));
        assert_eq!(field(RelocationKind::Unknown, 0, coff(18)), None);
    }
}
