//! Compile the offline map TSVs into borrowed, typed rows.
use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::quote;
use std::{env, fs, path::PathBuf};
use syn::{Ident, LitStr, parse_macro_input};

fn point([x, y, z]: [f64; 3]) -> Tokens {
    quote!([#x, #y, #z])
}

fn cell(column: &str, value: &str) -> Result<Tokens, String> {
    let parse_error = |e: serde_json::Error| e.to_string();
    Ok(match column {
        "offset" => point(serde_json::from_str(value).map_err(parse_error)?),
        "center" | "from_xyz" | "to_xyz" => {
            if value.is_empty() {
                quote!(None)
            } else {
                let xyz = point(serde_json::from_str(value).map_err(parse_error)?);
                quote!(Some(#xyz))
            }
        }
        "points" | "via" => {
            let points: Vec<[f64; 3]> = serde_json::from_str(value).map_err(parse_error)?;
            let points = points.into_iter().map(point);
            quote!(&[#(#points),*])
        }
        "requirements" => {
            let ids: Vec<String> = serde_json::from_str(value).map_err(parse_error)?;
            quote!(&[#(#ids),*])
        }
        "one_way" => {
            let flag = value.parse::<bool>().map_err(|e| e.to_string())?;
            quote!(#flag)
        }
        "floor" | "destination" if value.is_empty() => quote!(None),
        "floor" | "destination" => quote!(Some(#value)),
        _ => quote!(#value),
    })
}

fn table(game: &str, name: &str, row: Ident) -> Result<Tokens, String> {
    let path = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").ok_or("Missing crate directory")?)
        .join("../../data/maps/tables")
        .join(game)
        .join(format!("{name}.tsv"));
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut lines = text.lines();
    let headers: Vec<_> = lines
        .next()
        .ok_or("Missing header")?
        .split('\t')
        .map(|column| syn::parse_str::<Ident>(column).map_err(|e| format!("{name}: {e}")))
        .collect::<Result<_, _>>()?;
    let mut rows = Vec::new();
    for (i, line) in lines.enumerate() {
        let location = format!("{game}/{name}.tsv:{}", i + 2);
        let mut fields = line.split('\t');
        let mut values = Vec::new();
        for header in &headers {
            let field = fields
                .next()
                .ok_or_else(|| format!("{location}: missing {header}"))?;
            values.push(
                cell(&header.to_string(), field)
                    .map_err(|e| format!("{location}: {header}: {e}"))?,
            );
        }
        if fields.next().is_some() {
            return Err(format!("{location}: extra column"));
        }
        rows.push(quote!(#row { #(#headers: #values),* }));
    }
    let file = path.to_str().ok_or("Map path is not UTF-8")?;
    // Track the input in rustc's dependency graph even on stable Rust.
    Ok(quote!({ const _: &str = include_str!(#file); &[#(#rows),*] }))
}

/// Load the five tables for one schematic map.
#[proc_macro]
pub fn schematic(input: TokenStream) -> TokenStream {
    let id = parse_macro_input!(input as LitStr);
    match compile(&id.value()) {
        Ok(tokens) => tokens.into(),
        Err(message) => syn::Error::new(id.span(), message)
            .to_compile_error()
            .into(),
    }
}

fn compile(game: &str) -> Result<Tokens, String> {
    let source = table(game, "source", syn::parse_quote!(SourceRow))?;
    let layers = table(game, "layers", syn::parse_quote!(LayerRow))?;
    let geometry = table(game, "geometry", syn::parse_quote!(GeometryRow))?;
    let places = table(game, "places", syn::parse_quote!(PlaceRow))?;
    let routes = table(game, "routes", syn::parse_quote!(RouteRow))?;
    // Coordinates in the tables can land on values close to PI or TAU.
    Ok(quote!({
        #[allow(clippy::approx_constant)]
        let tables = Tables { id: #game, source: #source, layers: #layers, geometry: #geometry, places: #places, routes: #routes };
        tables
    }))
}
