use crate::Target;
use std::collections::HashMap;
use std::path::Path;
use veyveytool_unpacker::repack::{Manifest, read_manifest};

pub fn picture_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let mut name = stem;
    loop {
        if let Some((before, digits)) = name.strip_suffix(')').and_then(|s| s.rsplit_once(" ("))
            && digits.parse::<u32>().is_ok()
        {
            name = before;
        } else if let Some(suffix) = ["_edited", " copy", ".dds"]
            .into_iter()
            .find(|suffix| name.to_ascii_lowercase().ends_with(suffix))
        {
            name = &name[..name.len() - suffix.len()];
        } else {
            return name.to_owned();
        }
    }
}

fn manifest_target(path: &Path) -> Option<(String, String, Vec<usize>)> {
    let (mut dir, manifest) = path.ancestors().skip(1).find_map(|dir| {
        dir.join("_veyvey-manifest.json")
            .is_file()
            .then(|| read_manifest(dir).ok().map(|m| (dir, m)))
            .flatten()
    })?;
    let Manifest::Tpf {
        mut filename,
        textures,
        ..
    } = manifest
    else {
        return None;
    };
    let (index, texture) = textures.iter().enumerate().find(|(_, t)| {
        path.ends_with(&t.disk_path)
            || picture_name(Path::new(&t.disk_path)).eq_ignore_ascii_case(&picture_name(path))
    })?;
    let mut chain = vec![index];
    for parent in dir.ancestors().skip(1) {
        let Ok(Manifest::Binder {
            filename: outer,
            entries,
            ..
        }) = read_manifest(parent)
        else {
            continue;
        };
        let Some(index) = entries
            .iter()
            .position(|e| parent.join(&e.disk_path) == dir)
        else {
            break;
        };
        chain.push(index);
        filename = outer;
        dir = parent;
    }
    chain.reverse();
    let filename = filename.rsplit(['/', '\\']).next()?.to_owned();
    Some((crate::texture_name(&texture.name).into(), filename, chain))
}

/// The same texture in another file: an identical copy, or the one for the
/// other menu quality in Elden Ring.
fn same(a: &Target, b: &Target) -> bool {
    let quality = |t: &Target| t.file.replacen("menu/low/", "menu/hi/", 1);
    a.name.eq_ignore_ascii_case(&b.name) && (a.content == b.content || quality(a) == quality(b))
}

/// Every place in the index with one of these textures.
pub fn copies(index: &[Target], of: &[Target]) -> Vec<Target> {
    index
        .iter()
        .filter(|t| of.iter().any(|o| same(o, t)))
        .cloned()
        .collect()
}

/// Textures whose name or file contains `query`, copies together.
pub fn search(index: &[Target], query: &str) -> Vec<Vec<Target>> {
    let query = query.trim().to_ascii_lowercase();
    let mut groups: Vec<Vec<Target>> = Vec::new();
    let mut known = HashMap::new();
    for t in index {
        let name = t.name.to_ascii_lowercase();
        if !name.contains(&query) && !t.file.contains(&query) {
            continue;
        }
        let at = *known.entry((name, &t.content)).or_insert(groups.len());
        match groups.get_mut(at) {
            Some(group) => group.push(t.clone()),
            None => groups.push(vec![t.clone()]),
        }
    }
    groups
}

/// Copies share a choice. An explicit file::name restricts the choice.
pub fn groups(index: &[Target], path: &Path, as_name: Option<&str>) -> Vec<Vec<Target>> {
    let hint = as_name.is_none().then(|| manifest_target(path)).flatten();
    let guess = picture_name(path);
    let query = as_name.unwrap_or_else(|| hint.as_ref().map_or(guess.as_str(), |h| &h.0));
    let (file, name) = query
        .rsplit_once("::")
        .map_or((None, query), |(f, n)| (Some(f), n));
    let mut groups: Vec<Vec<Target>> = Vec::new();
    for target in index.iter().filter(|t| t.name.eq_ignore_ascii_case(name)) {
        if file.is_some_and(|f| !target.file.eq_ignore_ascii_case(f)) {
            continue;
        }
        if let Some((_, filename, chain)) = &hint
            && (!target
                .file
                .rsplit('/')
                .next()
                .is_some_and(|n| n.eq_ignore_ascii_case(filename))
                || target.chain != *chain)
        {
            continue;
        }
        if let Some(group) = groups.iter_mut().find(|g| same(&g[0], target)) {
            group.push(target.clone());
        } else {
            groups.push(vec![target.clone()]);
        }
    }
    if file.is_none() && !groups.is_empty() {
        let low = format!("{name}_l");
        for t in index.iter().filter(|t| t.name.eq_ignore_ascii_case(&low)) {
            let count = groups.len();
            if let Some(group) = groups
                .iter_mut()
                .find(|g| count == 1 || g.iter().any(|a| a.file == t.file))
            {
                group.push(t.clone());
            }
        }
    }
    groups
}
