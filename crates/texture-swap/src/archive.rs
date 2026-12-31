use crate::{GameFiles, Target, override_path, relative, sibling};
use anyhow::{Context, Result, ensure};
use image::{ImageFormat, RgbaImage, imageops};
use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use veyveytool_formats::{bnd, dcx};
use veyveytool_textures::{
    TpfTexture, dds_info, decode_dds, encode_like, read_tpf_full, write_tpf,
};
use veyveytool_unpacker::repack::read_entry_chain;

pub fn picture(bytes: &[u8], extension: &str) -> Result<RgbaImage> {
    if bytes.starts_with(b"DDS ") {
        return decode(bytes, u32::MAX);
    }
    let format = ImageFormat::from_extension(extension).context("Unknown picture format")?;
    Ok(image::load_from_memory_with_format(bytes, format)?.into_rgba8())
}

fn decode(dds: &[u8], side: u32) -> Result<RgbaImage> {
    let tex = decode_dds("", dds, side)?;
    RgbaImage::from_raw(tex.width, tex.height, tex.rgba).context("Invalid texture size")
}

pub fn png(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

/// A file as the first of `mods` that has it or the game does.
pub(crate) fn read(game: &GameFiles, mods: &[PathBuf], file: &str) -> Result<Vec<u8>> {
    match override_path(mods, file) {
        Some(path) => Ok(fs::read(path)?),
        None => game.read(file),
    }
}

/// The second file `file` keeps its data in, if any.
pub(crate) fn beside(game: &GameFiles, mods: &[PathBuf], file: &str) -> Option<String> {
    sibling(file, |p| override_path(mods, p).is_some() || game.exists(p))
}

pub fn original(
    game: &GameFiles,
    mods: &[PathBuf],
    target: &Target,
    side: u32,
) -> Result<RgbaImage> {
    let mut picture = Err(anyhow::anyhow!("Texture missing"));
    originals(game, mods, &[target], side, |_, result| picture = result);
    picture
}

/// Several textures at once, as `mods` have them. A file with more than one of
/// them is read once.
pub fn originals<'a>(
    game: &GameFiles,
    mods: &[PathBuf],
    targets: &[&'a Target],
    side: u32,
    mut each: impl FnMut(&'a Target, Result<RgbaImage>),
) {
    let mut files = BTreeMap::<_, Vec<_>>::new();
    for target in targets {
        files.entry(&target.file).or_default().push(*target);
    }
    for (file, targets) in files {
        let both = || -> Result<_> {
            relative(file)?;
            let body = beside(game, mods, file)
                .map(|p| read(game, mods, &p))
                .transpose()?;
            Ok((read(game, mods, file)?, body))
        };
        let read = both();
        for target in targets {
            each(
                target,
                match &read {
                    Ok((data, body)) => {
                        read_entry_chain(file, data, body.as_deref(), &target.chain)
                            .and_then(|(_, dds)| decode(&dcx::decompress_cow(&dds)?, side))
                    }
                    Err(e) => Err(anyhow::anyhow!("{e:#}")),
                },
            );
        }
    }
}

fn encode(dds: &[u8], image: &RgbaImage) -> Result<Vec<u8>> {
    let info = dds_info(dds)?;
    let size = (info.width, info.height);
    ensure!(
        size.0 > 0 && size.1 > 0 && u64::from(size.0) * u64::from(size.1) <= 8192 * 8192,
        "Unsupported texture size"
    );
    if image.dimensions() == size {
        encode_like(dds, size.0, size.1, image)
    } else {
        let resized = imageops::resize(image, size.0, size.1, imageops::FilterType::Lanczos3);
        encode_like(dds, size.0, size.1, &resized)
    }
}

pub(crate) type Edit<'a> = (&'a Target, &'a RgbaImage);

pub(crate) fn build(
    game: &GameFiles,
    mods: &[PathBuf],
    file: &str,
    edits: &[Edit<'_>],
    output: &Path,
) -> Result<()> {
    let path = output.join(relative(file)?);
    let data = read(game, mods, file)?;
    let beside = beside(game, mods, file);
    let body = (beside.as_deref())
        .map(|p| read(game, mods, p))
        .transpose()?;
    let (header, _, body) = patch(&data, body.as_deref(), edits, 0)?;
    fs::create_dir_all(path.parent().context("Missing folder")?)?;
    fs::write(path, header)?;
    if let Some(bytes) = body {
        fs::write(output.join(beside.context("Missing binder name")?), bytes)?;
    }
    Ok(())
}

type Packed = (Vec<u8>, u64, Option<Vec<u8>>);

fn patch(data: &[u8], body: Option<&[u8]>, edits: &[Edit<'_>], depth: usize) -> Result<Packed> {
    let raw = dcx::decompress_cow(data)?;
    let mut split = None;
    let bytes = if raw.starts_with(b"DDS ") {
        ensure!(
            edits.len() == 1 && edits[0].0.chain.len() == depth,
            "Texture changed"
        );
        encode(&raw, edits[0].1)?
    } else if raw.starts_with(b"TPF\0") {
        let mut tpf = read_tpf_full(&raw)?;
        for (target, image) in edits {
            ensure!(target.chain.len() == depth + 1, "Texture path changed");
            // A mod may have added textures before it.
            let named =
                |t: &TpfTexture| crate::texture_name(&t.name).eq_ignore_ascii_case(&target.name);
            let index = target.chain[depth];
            let texture = match tpf.textures.get(index) {
                Some(t) if named(t) => tpf.textures.get_mut(index),
                _ => tpf.textures.iter_mut().find(|t| named(t)),
            }
            .with_context(|| format!("No texture {}", target.name))?;
            texture.data = encode(&texture.data, image)?;
        }
        write_tpf(&tpf)?
    } else {
        let divided = raw.starts_with(b"BHF");
        let mut binder = if divided {
            bnd::read_split_full(&raw, body.context("Missing binder data")?)?
        } else {
            bnd::read_full(&raw)?
        };
        let mut children = BTreeMap::<usize, Vec<Edit>>::new();
        for edit in edits {
            children
                .entry(*edit.0.chain.get(depth).context("Binder changed")?)
                .or_default()
                .push(*edit);
        }
        for (index, entries) in children {
            let entry = binder
                .entries
                .get_mut(index)
                .context("Binder entry missing")?;
            let inner = if divided { None } else { body };
            let (bytes, len, data) = patch(&entry.data, inner, &entries, depth + 1)?;
            entry.data = bytes;
            split = split.or(data);
            if entry.uncompressed_size.is_some() {
                entry.uncompressed_size = Some(if entry.flags & 1 != 0 {
                    len
                } else {
                    entry.data.len() as u64
                });
            }
        }
        if divided {
            let (head, body) = bnd::write_split_full(&binder)?;
            split = Some(body);
            head
        } else {
            bnd::write_full(&binder)?
        }
    };
    let len = bytes.len() as u64;
    Ok((dcx::compress_like(data, &raw, &bytes)?, len, split))
}
