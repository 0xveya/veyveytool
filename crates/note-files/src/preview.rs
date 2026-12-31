//! Present wiki links to a Markdown renderer without changing the saved note.
use markdown::{ParseOptions, mdast::Node};
use std::ops::Range;
use veyveytool_core::maps::links;

#[derive(Debug, PartialEq)]
pub enum Object {
    Chip(String),
    Cards(Vec<String>),
}

/// The locations of the temporary Markdown links in the preview.
#[derive(Default)]
pub struct Preview {
    pub markdown: String,
    objects: Vec<(usize, Object)>,
    // Matching positions after each replacement (preview byte, original byte).
    resumes: Vec<(usize, usize)>,
}

impl Preview {
    pub fn object(&self, at: usize) -> Option<&Object> {
        let i = self.objects.binary_search_by_key(&at, |o| o.0).ok()?;
        Some(&self.objects[i].1)
    }

    /// Map a Markdown task marker back through shorter links and extra blank lines.
    pub fn task(&self, source: &str, marker: Range<usize>, checked: bool) -> Option<usize> {
        if marker.len() != 3 {
            return None;
        }
        let i = self.resumes.partition_point(|(at, _)| *at <= marker.start);
        let (at, original) = self.resumes[..i].last().copied().unwrap_or_default();
        let start = original.checked_add(marker.start - at)?;
        match (source.get(start..start.checked_add(3)?)?, checked) {
            ("[ ]", true) | ("[x]" | "[X]", false) => Some(start + 1),
            _ => None,
        }
    }

    fn push(&mut self, object: Object) {
        self.objects.push((self.markdown.len(), object));
        self.markdown.push_str("[](#note)");
    }
}

/// Avoid interpreting examples in code, escaped brackets and image descriptions.
fn prose(node: &Node, ranges: &mut Vec<Range<usize>>) {
    match node {
        Node::Text(text) => {
            if let Some(p) = &text.position {
                ranges.push(p.start.offset..p.end.offset);
            }
        }
        Node::Link(_) | Node::LinkReference(_) => {}
        _ => {
            for child in node.children().into_iter().flatten() {
                prose(child, ranges);
            }
        }
    }
}

pub fn prepare(source: &str) -> Preview {
    let mut out = Preview::default();
    let mut links = links::parse(source);
    if !links.is_empty() {
        let mut ranges = Vec::new();
        if let Ok(root) = markdown::to_mdast(source, &ParseOptions::gfm()) {
            prose(&root, &mut ranges);
        }
        links.retain(|(range, _)| {
            let i = ranges.partition_point(|r| r.end <= range.start);
            ranges
                .get(i)
                .is_some_and(|r| r.start <= range.start && range.end <= r.end)
                && !source[..range.start].ends_with('\\')
        });
    }
    let mut rest = 0;
    let mut links = links.as_slice();
    while let Some((first, _)) = links.first() {
        let start = source[..first.start].rfind('\n').map_or(0, |i| i + 1);
        let end = source[first.end..]
            .find('\n')
            .map_or(source.len(), |i| first.end + i);
        let (line, next) = links.split_at(links.partition_point(|(range, _)| range.end <= end));
        let mut last = start;
        let alone = line.iter().all(|(range, _)| {
            let space = source[last..range.start].trim().is_empty();
            last = range.end;
            space
        }) && source[last..end].trim().is_empty();
        if alone {
            out.markdown.push_str(&source[rest..start]);
            out.markdown.push('\n');
            out.push(Object::Cards(
                line.iter().map(|(_, link)| (*link).into()).collect(),
            ));
            out.markdown.push('\n');
            rest = end;
            out.resumes.push((out.markdown.len(), rest));
        } else {
            for (range, link) in line {
                out.markdown.push_str(&source[rest..range.start]);
                out.push(Object::Chip((*link).into()));
                rest = range.end;
                out.resumes.push((out.markdown.len(), rest));
            }
        }
        links = next;
    }
    out.markdown.push_str(&source[rest..]);
    out
}

/// Only the flat, content-addressed namespace written by store_media.
pub fn image_name(url: &str) -> Option<&str> {
    let name = url.strip_prefix("images/")?;
    let (hash, ext) = name.strip_prefix("img-")?.split_once('.')?;
    let (hash, suffix) = hash
        .split_once('-')
        .map_or((hash, None), |(h, n)| (h, Some(n)));
    (!hash.is_empty()
        && hash.len() <= 16
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && suffix.is_none_or(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        && veyveytool_notes::IMAGE_EXTENSIONS.contains(&ext))
    .then_some(name)
}

/// Read only a managed file, never a symlink or an arbitrary Markdown path.
pub fn image_bytes(dir: &std::path::Path, name: &str) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        image_name(&format!("images/{name}")).is_some() && dir.symlink_metadata()?.is_dir(),
        "Invalid note image"
    );
    super::files::file(&dir.join(name), veyveytool_notes::MAX_IMAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_line_of_links_gets_cards() {
        let p = prepare(
            "Hit **[[attack:3]]**.\n[[DS2: Majula]] [[run:Any%]]\n`[[code]]`\n\n```\n[[code]]\n```",
        );
        assert_eq!(
            p.markdown,
            "Hit **[](#note)**.\n\n[](#note)\n\n`[[code]]`\n\n```\n[[code]]\n```"
        );
        assert_eq!(p.object(6), Some(&Object::Chip("attack:3".into())));
        assert_eq!(
            p.objects[1].1,
            Object::Cards(vec!["DS2: Majula".into(), "run:Any%".into()])
        );
    }

    #[cfg(unix)]
    #[test]
    fn pictures_cannot_follow_a_symlink_outside_media() {
        let root = tempfile::tempdir().unwrap();
        let outside = root.path().join("outside");
        std::fs::write(&outside, b"secret").unwrap();
        let media = root.path().join("media");
        std::fs::create_dir(&media).unwrap();
        std::os::unix::fs::symlink(outside, media.join("img-a.png")).unwrap();
        assert!(image_bytes(&media, "img-a.png").is_err());
    }

    #[test]
    fn task_offsets_survive_cards_unicode_and_duplicate_items() {
        let text = "[[DS2: Majula]] [[run:Any%]]\n- [ ] é [[run:Any%]]\n- [ ] é [[run:Any%]]\n  - [X] Done";
        let p = prepare(text);
        let checked = p.markdown.rfind("[X]").unwrap();
        let blank = p.markdown.rfind("[ ]").unwrap();
        assert_eq!(
            p.task(text, blank..blank + 3, true),
            Some(text.rfind("[ ]").unwrap() + 1)
        );
        assert_eq!(
            p.task(text, checked..checked + 3, false),
            Some(text.rfind("[X]").unwrap() + 1)
        );
        assert!(p.task(text, checked..checked + 3, true).is_none());
        assert!(p.task("changed", blank..blank + 3, true).is_none());
    }

    #[test]
    fn accepts_only_managed_image_names() {
        assert_eq!(
            image_name("images/img-123abcd-2.png"),
            Some("img-123abcd-2.png")
        );
        for bad in [
            "img-1.png",
            "images/../img-1.png",
            "images/img-../x.png",
            "images/img-1.svg",
            "images/img-1\\x.png",
            "images/img-1.png?x",
            "https://a/images/img-1.png",
            "file:///images/img-1.png",
        ] {
            assert_eq!(image_name(bad), None);
        }
    }
}
