//! Headings and prose are editable. A comment before each heading carries
//! identities and structured fields that ordinary Markdown cannot express.
use super::*;
use anyhow::bail;
use std::fmt::Write;
use veyveytool_notes::{Media, Target, timestamp};
use veyveytool_runs::Split;

const START: &str = "<!-- vey:";
const BODY: &str = "<!-- text -->\n\n";
const HEADER: &str = "veyveytool-notes: 1";
pub(super) const TEMPLATE: &str =
    "---\nveyveytool-run: 1\ngame: \n---\n\n# Run\n\n## Group\n\n### Split\n\n";

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Block {
    Note { base: u64, record: Record },
    Split { split: Split },
}

fn one_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
        .replace("<!-- vey", "<!-- vey!")
}

fn marker(out: &mut String, block: Block) -> Result<()> {
    let json = serde_json::to_string(&block)?
        .replace('<', "\\u003c")
        .replace('>', "\\u003e");
    writeln!(out, "{START}{json} -->")?;
    Ok(())
}

fn body(out: &mut String, text: &str) {
    out.push_str(BODY);
    // Reserve only our delimiter. Escape the escape too.
    out.push_str(&text.replace("<!-- vey", "<!-- vey!"));
    out.push_str("\n\n");
}

fn references(record: &Record) -> String {
    let mut out = String::new();
    if let Record::Strategy { note } = record {
        for target in &note.targets {
            let link = match target {
                Target::Boss { chr } | Target::Encounter { chr, .. } => format!("boss:c{chr:04}"),
                Target::Attack { chr, animation } => format!("attack:c{chr:04}:{animation}"),
                Target::Act { battle_id, act } => format!("act:{battle_id}:{act}"),
            };
            out.push_str(&format!("- [[{link}]]\n"));
        }
        for media in &note.media {
            let caption = one_line(media.caption()).replace(']', "\\]");
            match media {
                Media::Image { path, .. } => {
                    out.push_str(&format!("![{caption}](<images/{path}>)\n"))
                }
                Media::Video { start, .. } => {
                    let url = media.video_url(None).unwrap_or_default();
                    let url = one_line(&url).replace('>', "%3E");
                    out.push_str(&format!("- [{caption} {}](<{url}>)\n", timestamp(*start)));
                }
            }
        }
        for tag in &note.tags {
            out.push_str(&format!("#{} ", one_line(tag)));
        }
        if !note.tags.is_empty() {
            out.push('\n');
        }
    }
    out
}

fn links(split: &Split) -> String {
    split
        .links
        .iter()
        .map(|l| {
            format!(
                "- [[{}:{}|{}]]\n",
                one_line(&l.kind),
                one_line(&l.id),
                one_line(&l.name)
            )
        })
        .collect()
}

pub(super) fn encode(records: &[Record]) -> Result<String> {
    ensure!(records.len() <= MAX_NOTES, "Too many notes");
    let Some(first) = records.first() else {
        return Ok(TEMPLATE.into());
    };
    let game = if records
        .iter()
        .all(|r| game_id(r.game()) == game_id(first.game()))
    {
        first.game()
    } else {
        "multiple"
    };
    let run = if let [Record::Run { run }] = records {
        run.name.as_str()
    } else {
        ""
    };
    let mut out = format!(
        "---\n{HEADER}\ngame: {}\nrun: {}\n---\n\n",
        serde_json::to_string(game)?,
        serde_json::to_string(run)?
    );
    for record in records {
        record.validate()?;
        let mut meta = record.clone();
        let text = meta.body().map(std::mem::take);
        if let Record::Run { run } = &mut meta {
            run.splits.clear();
        }
        marker(
            &mut out,
            Block::Note {
                base: record.fingerprint()?,
                record: meta,
            },
        )?;
        writeln!(out, "# {}\n", one_line(record.title()))?;
        out.push_str(&references(record));
        if let Some(text) = text {
            body(&mut out, &text);
        }
        if let Record::Run { run } = record {
            let mut last = "";
            for split in &run.splits {
                let mut meta = split.clone();
                let text = std::mem::take(&mut meta.note);
                marker(&mut out, Block::Split { split: meta })?;
                if last != split.group {
                    writeln!(out, "## {}\n", one_line(&split.group))?;
                    last = &split.group;
                }
                writeln!(out, "### {}\n", one_line(&split.name))?;
                out.push_str(&links(split));
                body(&mut out, &text);
            }
        }
        ensure!(out.len() <= MAX_TEXT, "Markdown exceeds 8 MiB");
    }
    Ok(out)
}

fn heading<'a>(s: &'a str, prefix: &str) -> Result<(&'a str, &'a str)> {
    s.strip_prefix(prefix)
        .and_then(|s| s.split_once("\n\n"))
        .context("Missing note or split heading")
}

fn read_body(s: &str, generated: &str, warnings: &mut Vec<String>) -> Result<String> {
    let (refs, text) = s
        .split_once(BODY)
        .context("Missing <!-- text --> before note")?;
    if refs != generated {
        warnings.push("Edited attachment list kept as text. Original attachments retained.".into());
    }
    let text = text
        .strip_suffix("\n\n")
        .unwrap_or(text)
        .replace("<!-- vey!", "<!-- vey");
    Ok(if refs == generated {
        text
    } else {
        format!("{refs}{text}")
    })
}

fn decode(doc: &mut Document, text: &str) -> Result<()> {
    let mut parts = text.split(START);
    let header = parts.next().unwrap_or_default();
    ensure!(
        header.ends_with("---\n\n") && header.lines().nth(1) == Some(HEADER),
        "Unsupported notes header"
    );
    let start = doc.records.len();
    let mut group = String::new();
    let mut parts = parts.peekable();
    while let Some(part) = parts.next() {
        // Many editors remove the empty lines at the end of a file.
        let ending;
        let part = if parts.peek().is_none() && !part.ends_with("\n\n") {
            ending = format!("{}\n\n", part.trim_end_matches('\n'));
            &ending
        } else {
            part
        };
        let (json, s) = part.split_once(" -->\n").context("Damaged note comment")?;
        match serde_json::from_str(json).context("Read note metadata")? {
            Block::Note { base, mut record } => {
                let (title, s) = heading(s, "# ")?;
                if title != one_line(record.title()) {
                    let title = title.replace("<!-- vey!", "<!-- vey");
                    match &mut record {
                        Record::Strategy { note } => note.title = title,
                        Record::Map { label, .. } => *label = title,
                        Record::Workspace { name, .. } => *name = title,
                        Record::Run { run } => run.name = title,
                    }
                }
                let generated = references(&record);
                if let Some(body) = record.body() {
                    ensure!(body.is_empty(), "Unexpected second note body");
                    *body = read_body(s, &generated, &mut doc.warnings)?;
                } else {
                    ensure!(
                        s.trim().is_empty()
                            && matches!(&record,Record::Run{run} if run.splits.is_empty()),
                        "Unexpected text before first split"
                    );
                    group.clear();
                }
                doc.originals.insert(record.key(), base);
                doc.records.push(record);
                ensure!(doc.records.len() <= MAX_NOTES, "Too many notes");
            }
            Block::Split { mut split } => {
                let Some(Record::Run { run }) = doc.records[start..].last_mut() else {
                    bail!("Split outside a run")
                };
                ensure!(
                    run.splits.len() < MAX_SPLITS && split.note.is_empty(),
                    "Too many splits or duplicate text"
                );
                let s = if s.starts_with("## ") {
                    let (name, s) = heading(s, "## ")?;
                    group = if name == one_line(&split.group) {
                        split.group.clone()
                    } else {
                        name.replace("<!-- vey!", "<!-- vey")
                    };
                    s
                } else {
                    s
                };
                split.group.clone_from(&group);
                let (name, s) = heading(s, "### ")?;
                if name != one_line(&split.name) {
                    split.name = name.replace("<!-- vey!", "<!-- vey");
                }
                split.note = read_body(s, &links(&split), &mut doc.warnings)?;
                run.splits.push(split);
            }
        }
    }
    ensure!(doc.records.len() > start, "No notes in file");
    Ok(())
}

fn handwritten(text: &str, name: &str, game: &str) -> Result<Run> {
    let mut run = Run::new(name, []);
    run.game = game_id(game);
    let grouped = text.lines().any(|line| line.starts_with("### "));
    let mut group = "";
    let mut fence = None;
    let mut title = false;
    for line in text.lines() {
        let trim = line.trim_start();
        if let Some(mark) = fence {
            if trim.starts_with(mark) {
                fence = None;
            }
        } else if trim.starts_with("```") || trim.starts_with("~~~") {
            fence = Some(&trim[..3]);
        } else if let Some(name) = line.strip_prefix("# ") {
            ensure!(!title && run.splits.is_empty(), "More than one run heading");
            name.trim().clone_into(&mut run.name);
            title = true;
            continue;
        } else if grouped && let Some(name) = line.strip_prefix("## ") {
            group = name.trim();
            ensure!(group.len() <= 4096, "Group name too long");
            continue;
        } else if let Some(name) = line.strip_prefix(if grouped { "### " } else { "## " }) {
            ensure!(
                run.splits.len() < MAX_SPLITS && !name.trim().is_empty(),
                "Too many splits or empty split name"
            );
            let mut split = Split::new(name.trim());
            split.group = group.into();
            split.key = format!(
                "{:016x}",
                content_hash(format!("{}:{}:{}", run.name, run.splits.len(), name).as_bytes())
            );
            run.splits.push(split);
            continue;
        }
        if let Some(split) = run.splits.last_mut() {
            writeln!(split.note, "{line}")?;
        } else {
            ensure!(line.trim().is_empty(), "Text before the first split")
        }
    }
    ensure!(!run.splits.is_empty(), "No split headings");
    for split in &mut run.splits {
        split.note = split.note.trim_matches('\n').to_owned();
    }
    run.key = format!(
        "{:016x}",
        content_hash(format!("{}:{}", run.game, run.name).as_bytes())
    );
    Ok(run)
}

pub(super) fn parse(
    doc: &mut Document,
    path: &str,
    text: &str,
    game: Option<&str>,
    as_run: bool,
) -> Result<()> {
    ensure!(
        text.len() <= MAX_TEXT && !text.contains('\0'),
        "Not a Markdown file or over 8 MiB"
    );
    let text = text.trim_start_matches('\u{feff}');
    let normalized;
    let text = if text.starts_with("---\r\n") {
        normalized = text.replace("\r\n", "\n");
        &normalized
    } else {
        text
    };
    if text.starts_with("---\nveyveytool-notes:") {
        return decode(doc, text);
    }
    let name = path.strip_suffix(".md").unwrap_or(path);
    let template = text.starts_with("---\nveyveytool-run:");
    if as_run || template {
        let mut game = game.unwrap_or_default();
        let mut source = text;
        if template {
            let (header, rest) = text
                .split_once("\n---\n")
                .context("Missing end of run header")?;
            ensure!(
                header.lines().nth(1) == Some("veyveytool-run: 1"),
                "Unsupported run version"
            );
            if let Some(id) = header
                .lines()
                .find_map(|s| s.strip_prefix("game:"))
                .map(str::trim)
                .filter(|id| !id.is_empty())
            {
                game = id;
            }
            source = rest;
        }
        doc.records.push(Record::Run {
            run: handwritten(source, name, game)?,
        });
    } else {
        doc.records.push(Record::plain(
            path,
            name,
            game.map(game_id),
            text.to_owned(),
        ));
    }
    Ok(())
}
