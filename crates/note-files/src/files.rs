//! A vault and a zip have the same namespace. Never extract a supplied path
//! or resolve a Markdown link against the host filesystem.
use super::*;
use anyhow::bail;
use base64::Engine;
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};
use veyveytool_notes::{Bundle, MAX_IMAGE, Media, image_extension, missing_image, resolve_in};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const MAX_FILES: usize = 2048;
const MAX_BYTES: usize = 64 * 1024 * 1024;
type Files = BTreeMap<String, Vec<u8>>;

fn safe(name: &str) -> bool {
    name.len() <= 1024
        && !name.contains(['\\', ':', '\0'])
        && name.split('/').all(|s| !matches!(s, "" | "." | ".."))
}

fn bounded(reader: impl Read, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(max as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= max, "File exceeds the size limit");
    Ok(bytes)
}

pub(super) fn file(path: &Path, max: usize) -> Result<Vec<u8>> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= max as u64,
        "Not a regular file or too large: {}",
        path.display()
    );
    bounded(fs::File::open(path)?, max)
}

fn vault(root: &Path) -> Result<Files> {
    let mut pending = vec![root.to_owned()];
    let mut files = Files::new();
    let mut left = MAX_BYTES;
    let mut count = 0;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            count += 1;
            ensure!(count <= MAX_FILES, "Too many files in folder");
            let path = entry?.path();
            let name = path
                .strip_prefix(root)?
                .to_str()
                .context("Non-UTF-8 file name")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            ensure!(
                safe(&name) && name.split('/').count() <= 32,
                "Unsafe path {name}"
            );
            let meta = path.symlink_metadata()?;
            ensure!(!meta.is_symlink(), "Symlink in folder: {name}");
            if meta.is_dir() {
                pending.push(path);
                continue;
            }
            ensure!(meta.is_file(), "Not a file: {name}");
            if name.starts_with(".obsidian/") {
                continue;
            }
            let bytes = file(&path, left.min(MAX_TEXT))?;
            left -= bytes.len();
            files.insert(name, bytes);
        }
    }
    Ok(files)
}

fn archive(bytes: Vec<u8>) -> Result<Files> {
    let mut zip = ZipArchive::new(Cursor::new(bytes))?;
    ensure!(zip.len() <= MAX_FILES, "Too many files in archive");
    let mut files = Files::new();
    let mut left = MAX_BYTES;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.name().to_owned();
        ensure!(
            !entry.is_symlink()
                && safe(name.trim_end_matches('/'))
                && entry.enclosed_name().is_some(),
            "Unsafe archive entry {name}"
        );
        if entry.is_dir() {
            continue;
        }
        let size = entry.size();
        ensure!(size <= left.min(MAX_TEXT) as u64, "Archive is too large");
        let data = bounded(&mut entry, size as usize)?;
        ensure!(data.len() as u64 == size, "Truncated entry {name}");
        left -= data.len();
        ensure!(
            files.insert(name, data).is_none(),
            "Duplicate archive entry"
        );
    }
    Ok(files)
}

fn image_name(path: &str, bytes: &[u8]) -> Result<String> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_IMAGE,
        "Empty or oversized image"
    );
    let ext = image_extension(Path::new(path)).context("Unknown image type")?;
    Ok(format!("img-{:016x}.{ext}", content_hash(bytes)))
}

fn put(images: &mut Files, name: String, bytes: Vec<u8>) -> Result<()> {
    if let Some(old) = images.get(&name) {
        ensure!(*old == bytes, "Two images share the name {name}");
    } else {
        ensure!(
            images.len() < MAX_FILES - 1
                && images.values().map(Vec::len).sum::<usize>() + bytes.len() <= MAX_BYTES,
            "Too many images or over 64 MiB"
        );
        images.insert(name, bytes);
    }
    Ok(())
}

pub(super) fn leaf(path: &str) -> &str {
    path.rsplit(['/', '\\', ':']).next().unwrap_or_default()
}

fn video(media: &mut Media, warnings: &mut Vec<String>) {
    if !media.is_online()
        && let Media::Video { source, .. } = media
    {
        *source = format!("missing:{}", leaf(source));
        warnings.push(format!("Local video omitted: {}", leaf(source)));
    }
}

fn legacy(text: &str) -> Result<Document> {
    let bundle = Bundle::from_json(text)?;
    ensure!(
        bundle.files.len() <= MAX_FILES && bundle.notes.len() <= MAX_NOTES,
        "Too many images or notes"
    );
    let mut doc = Document {
        labels: bundle.labels,
        ..Document::default()
    };
    let mut names = BTreeMap::new();
    for f in bundle.files {
        let data = base64::engine::general_purpose::STANDARD.decode(f.data)?;
        let name = image_name(&f.path, &data)?;
        put(&mut doc.images, name.clone(), data)?;
        ensure!(names.insert(f.path, name).is_none(), "Duplicate image");
    }
    for mut note in bundle.notes {
        for media in &mut note.media {
            if let Media::Image { path, .. } = media {
                *path = names.get(path).cloned().unwrap_or_else(|| {
                    doc.warnings.push(format!("Missing image: {}", leaf(path)));
                    format!("missing:{}", leaf(path))
                });
            } else {
                video(media, &mut doc.warnings);
            }
        }
        doc.records.push(Record::Strategy {
            note: Box::new(note),
        });
    }
    Ok(doc)
}

pub fn clipboard(text: &str) -> Result<Document> {
    ensure!(text.len() <= MAX_BYTES, "Clipboard exceeds 64 MiB");
    legacy(text)
}

// Resolve Obsidian embeds and ordinary inline images only from files
// already read. The destination is always a content name we make ourselves.
fn inline(
    text: &mut String,
    mut resolve: impl FnMut(&str) -> Result<Option<String>>,
) -> Result<()> {
    let mut out = String::new();
    let mut rest = text.as_str();
    let mut count = 0;
    while let Some((before, after)) = rest.split_once("![") {
        out.push_str(before);
        count += 1;
        ensure!(count <= MAX_FILES, "Too many inline images");
        let found = if let Some(inner) = after.strip_prefix('[') {
            inner.split_once("]]").map(|(link, tail)| {
                let (path, alt) = link.split_once('|').unwrap_or((link, link));
                (path, alt, tail)
            })
        } else {
            after.split_once("](").and_then(|(alt, s)| {
                s.split_once(')')
                    .map(|(path, tail)| (path.trim_matches(['<', '>']), alt, tail))
            })
        };
        if let Some((path, alt, tail)) = found
            && !path.contains('\n')
            && let Some(name) = resolve(path)?
        {
            out.push_str(&format!("![{alt}](images/{name})"));
            rest = tail;
        } else {
            out.push_str("![");
            rest = after;
        }
    }
    out.push_str(rest);
    *text = out;
    Ok(())
}

pub(super) fn bodies(
    record: &mut Record,
    mut visit: impl FnMut(&mut String) -> Result<()>,
) -> Result<()> {
    if let Record::Run { run } = record {
        for split in &mut run.splits {
            visit(&mut split.note)?;
        }
    } else if let Some(body) = record.body() {
        visit(body)?;
    }
    Ok(())
}

fn folder(mut files: Files, game: Option<&str>, as_run: bool) -> Result<Document> {
    let mut doc = Document::default();
    let mut images = BTreeMap::new();
    files.retain(|name, data| {
        if image_extension(Path::new(name)).is_some() {
            images.insert(name.clone(), std::mem::take(data));
            false
        } else {
            true
        }
    });
    let mut names = BTreeMap::new();
    let mut used = std::collections::BTreeSet::new();
    for (name, data) in &images {
        names.insert(name.clone(), image_name(name, data)?);
    }
    for (path, data) in files {
        if !path.to_ascii_lowercase().ends_with(".md") {
            doc.warnings.push(format!("Skipped {path}"));
            continue;
        }
        let start = doc.records.len();
        markdown::parse(&mut doc, &path, std::str::from_utf8(&data)?, game, as_run)
            .with_context(|| format!("Read {path}"))?;
        let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
        for record in &mut doc.records[start..] {
            let mut resolve = |link: &str| -> Result<Option<String>> {
                if !safe(link) {
                    return Ok(None);
                }
                let local = format!("{dir}/{link}");
                let mut matching = names.iter().filter(|(p, _)| leaf(p) == link);
                let found = names
                    .get_key_value(&local)
                    .or_else(|| names.get_key_value(link))
                    .or_else(|| {
                        let first = matching.next()?;
                        matching.next().is_none().then_some(first)
                    });
                if let Some((key, name)) = found {
                    used.insert(key.clone());
                    Ok(Some(name.clone()))
                } else {
                    Ok(None)
                }
            };
            if let Record::Strategy { note } = record {
                for media in &mut note.media {
                    if let Media::Image { path, .. } = media {
                        ensure!(leaf(path) == path && safe(path), "Invalid image path");
                        *path = resolve(&format!("images/{path}"))?.unwrap_or_else(|| {
                            doc.warnings.push(format!("Missing image: {path}"));
                            format!("missing:{path}")
                        });
                    } else {
                        video(media, &mut doc.warnings);
                    }
                }
            }
            bodies(record, |body| {
                inline(body, |link| {
                    let name = resolve(link)?;
                    if name.is_none() {
                        doc.warnings.push(format!("Image left as text: {link}"));
                        if let Some(name) = link.strip_prefix("images/img-") {
                            return Ok(Some(format!("missing-{name}")));
                        }
                    }
                    Ok(name)
                })
            })?;
        }
    }
    for (path, data) in images {
        if used.contains(&path) {
            put(&mut doc.images, names[&path].clone(), data)?;
        } else {
            doc.warnings.push(format!("Unused image: {path}"));
        }
    }
    ensure!(!doc.records.is_empty(), "No Markdown notes found");
    Ok(doc)
}

pub fn read(path: &Path, game: Option<&str>, as_run: bool) -> Result<Document> {
    let meta = path.symlink_metadata()?;
    ensure!(!meta.is_symlink(), "Cannot import a symlink");
    if meta.is_dir() {
        return folder(vault(path)?, game, as_run);
    }
    let name = path
        .file_name()
        .and_then(|p| p.to_str())
        .context("Missing file name")?;
    let data = file(path, MAX_BYTES)?;
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "veynote" => folder(archive(data)?, game, as_run),
        "json" => legacy(std::str::from_utf8(&data)?),
        "md" => folder(BTreeMap::from([(name.into(), data)]), game, as_run),
        _ => bail!("Choose Markdown, .veynote or a JSON bundle"),
    }
}

pub fn write(path: &Path, mut doc: Document, dirs: &[PathBuf]) -> Result<Vec<String>> {
    let zip = path.extension().is_some_and(|ext| ext == "veynote");
    ensure!(
        zip || path.extension().is_some_and(|ext| ext == "md"),
        "Use .md or .veynote"
    );
    let dirs: Vec<_> = dirs.iter().map(PathBuf::as_path).collect();
    for record in &mut doc.records {
        if let Record::Strategy { note } = record {
            for media in &mut note.media {
                if let Media::Image { path, .. } = media {
                    if missing_image(path).is_none()
                        && let Ok(data) = file(&resolve_in(&dirs, path), MAX_IMAGE)
                        && let Ok(name) = image_name(path, &data)
                    {
                        *path = name.clone();
                        if zip {
                            put(&mut doc.images, name, data)?;
                        }
                    } else {
                        *path = leaf(path).to_owned();
                        doc.warnings.push(format!("Missing image: {path}"));
                    }
                    if !zip {
                        doc.warnings.push(format!("Image linked only: {path}"));
                    }
                } else {
                    video(media, &mut doc.warnings);
                }
            }
        }
        bodies(record, |body| {
            inline(body, |link| {
                if let Some(name) = link.strip_prefix("images/")
                    && safe(name)
                    && name.starts_with("img-")
                    && leaf(name) == name
                {
                    if zip
                        && let Ok(bytes) = file(&resolve_in(&dirs, name), MAX_IMAGE)
                        && image_name(name, &bytes).is_ok_and(|hash| hash == name)
                    {
                        put(&mut doc.images, name.into(), bytes)?;
                    } else {
                        doc.warnings.push(format!("Image linked only: {name}"));
                    }
                }
                Ok(None)
            })
        })?;
    }
    doc.records.sort_by_cached_key(Record::key);
    let text = markdown::encode(&doc.records)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    if zip {
        ensure!(
            text.len() + doc.images.values().map(Vec::len).sum::<usize>() <= MAX_BYTES,
            "Notes exceed 64 MiB"
        );
        let mut zip = ZipWriter::new(temp.as_file_mut());
        let options = SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        zip.start_file("Notes.md", options)?;
        zip.write_all(text.as_bytes())?;
        for (name, bytes) in doc.images {
            zip.start_file(format!("images/{name}"), options)?;
            zip.write_all(&bytes)?;
        }
        ensure!(
            zip.finish()?.metadata()?.len() <= MAX_BYTES as u64,
            "Archive exceeds 64 MiB"
        );
    } else {
        temp.write_all(text.as_bytes())?;
    }
    temp.persist_noclobber(path)
        .with_context(|| format!("Save {}", path.display()))?;
    Ok(doc.warnings)
}
