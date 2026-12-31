use crate::{
    Run, Split, rows,
    share::{KIND, LONGEST_NAME, MOST_SPLITS},
};
use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node, ParsingOptions};
use std::{io::Read, path::Path};

/// LiveSplit keeps its icons in the file, so it may be large.
const LARGEST: u64 = 32 << 20;
/// Of all runs in one file together.
const MOST_IN_A_FILE: usize = 50_000;

/// The runs in a file of splits; see the crate's description for the formats.
pub fn import(path: &Path) -> Result<Vec<Run>> {
    let read = || {
        let mut bytes = Vec::new();
        let mut file = std::fs::File::open(path)?.take(LARGEST + 1);
        file.read_to_end(&mut bytes)?;
        std::io::Result::Ok(bytes)
    };
    let bytes = read().with_context(|| format!("couldn't read {}", path.display()))?;
    ensure!(
        bytes.len() as u64 <= LARGEST,
        "{} is too large for a list of splits",
        path.display()
    );
    let text = decode(&bytes);
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    parse(&text, &name).with_context(|| format!("couldn't use {}", path.display()))
}

/// The text in a file. Programs for Windows may write UTF-16.
pub fn decode(bytes: &[u8]) -> String {
    let wide = |unit: fn([u8; 2]) -> u16| {
        let (pairs, _) = bytes.as_chunks::<2>();
        String::from_utf16_lossy(&pairs.iter().copied().map(unit).collect::<Vec<_>>())
    };
    let text = match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    };
    text.trim_start_matches('\u{feff}').to_owned()
}

fn parse(text: &str, name: &str) -> Result<Vec<Run>> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let runs = if veyveytool_workspaces::share::kind(text).as_deref() == Some(KIND) {
        vec![Run::from_code(text)?]
    } else if text.starts_with('<') {
        let options = ParsingOptions {
            allow_dtd: false,
            ..ParsingOptions::default()
        };
        let document = Document::parse_with_options(text, options)?;
        let root = document.root_element();
        match root.tag_name().name() {
            "Run" => vec![livesplit(root, name)?],
            "SettingsRoot" => hit_counter_manager(root)?,
            other => anyhow::bail!("<{other}> isn't from LiveSplit or HitCounterManager"),
        }
    } else {
        ensure!(!text.contains('\0'), "it isn't text");
        // Every split has a copy of its heading, so before there are any.
        let lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let mut count = 0;
        for line in lines {
            check(line)?;
            count += 1;
            // As many headings as splits.
            ensure!(count <= 2 * MOST_SPLITS, "it has too many splits");
        }
        let splits = (rows(text).into_iter())
            .map(|row| Split {
                group: row.group,
                ..Split::new(row.name)
            })
            .collect();
        vec![Run::with(name, splits)]
    };
    let runs: Vec<_> = (runs.into_iter())
        .filter(|run| !run.splits.is_empty())
        .collect();
    ensure!(!runs.is_empty(), "it has no splits");
    Ok(runs)
}

fn check(name: &str) -> Result<()> {
    let is_short = name.len() <= LONGEST_NAME || name.chars().count() <= LONGEST_NAME;
    ensure!(is_short, "a split's name in it is too long");
    Ok(())
}

fn child<'a>(node: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    node.children().find(|child| child.has_tag_name(name))
}

fn children<'a>(node: Option<Node<'a, 'a>>, name: &str) -> impl Iterator<Item = Node<'a, 'a>> {
    node.into_iter()
        .flat_map(|node| node.children())
        .filter(move |child| child.has_tag_name(name))
}

fn text<'a>(node: Node<'a, 'a>, name: &str) -> Option<&'a str> {
    Some(child(node, name)?.text()?.trim()).filter(|text| !text.is_empty())
}

fn livesplit(root: Node, file: &str) -> Result<Run> {
    let name: Vec<_> = [text(root, "GameName"), text(root, "CategoryName")]
        .into_iter()
        .flatten()
        .collect();
    let name = if name.is_empty() {
        file.to_owned()
    } else {
        name.join(" ")
    };
    let mut splits: Vec<Split> = Vec::new();
    // Where the group that hasn't ended yet starts.
    let mut group = None;
    for segment in children(child(root, "Segments"), "Segment") {
        let Some(name) = text(segment, "Name") else {
            continue;
        };
        check(name)?;
        ensure!(splits.len() < MOST_SPLITS, "it has too many splits");
        // `-name` is a subsplit, and `{group}name` the last one of a group.
        // Without `{group}` the last one's name is the group's.
        let (name, end) = match name.strip_prefix('{').and_then(|rest| rest.split_once('}')) {
            Some((heading, "")) => (heading, Some(heading)),
            Some((heading, name)) => (name, Some(heading)),
            None => match name.strip_prefix('-') {
                Some(name) => (name, None),
                None => (name, Some(name)),
            },
        };
        let name = name.trim();
        if !name.is_empty() {
            splits.push(Split::new(name));
        }
        match end {
            None => {
                group.get_or_insert(splits.len().saturating_sub(1));
            }
            Some(heading) => {
                for split in group
                    .take()
                    .and_then(|from| splits.get_mut(from..))
                    .into_iter()
                    .flatten()
                {
                    split.group = heading.trim().to_owned();
                }
            }
        }
    }
    Ok(Run::with(name, splits))
}

fn hit_counter_manager(root: Node) -> Result<Vec<Run>> {
    let mut count = 0;
    let list = child(root, "Profiles").and_then(|profiles| child(profiles, "ProfileList"));
    children(list, "Profile")
        .map(|profile| {
            let mut splits: Vec<Split> = Vec::new();
            for row in children(child(profile, "Rows"), "ProfileRow") {
                // The counts of the others belong to their places in the list.
                let mut split = Split::new(
                    text(row, "Title")
                        .map_or_else(|| format!("Split {}", splits.len() + 1), str::to_owned),
                );
                check(&split.name)?;
                count += 1;
                ensure!(
                    splits.len() < MOST_SPLITS && count <= MOST_IN_A_FILE,
                    "it has too many splits"
                );
                // A subsplit belongs to the split before it.
                if text(row, "SubSplit") == Some("true")
                    && let Some(before) = splits.last_mut()
                {
                    if before.group.is_empty() {
                        before.group.clone_from(&before.name);
                    }
                    split.group.clone_from(&before.group);
                }
                splits.push(split);
            }
            let name = text(profile, "Name").unwrap_or("Unnamed");
            Ok(Run::with(name, splits))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(run: &Run) -> Vec<&str> {
        run.splits.iter().map(|split| split.name.as_str()).collect()
    }

    #[test]
    fn wide_text_is_read_too() {
        let wide: Vec<_> = "\u{feff}Ogre ♻\nBull".encode_utf16().collect();
        let little: Vec<_> = wide.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        let big: Vec<_> = wide.iter().flat_map(|unit| unit.to_be_bytes()).collect();
        for bytes in [&little[..], &big, "\u{feff}Ogre ♻\nBull".as_bytes()] {
            assert_eq!(super::decode(bytes), "Ogre ♻\nBull");
        }
    }

    #[test]
    fn livesplit_names_lose_their_subsplit_markers() {
        let text = r#"<?xml version="1.0" encoding="UTF-8"?>
<Run version="1.7.0"><GameIcon /><GameName>Dark Souls</GameName>
<CategoryName>All Bosses</CategoryName><AttemptCount>3</AttemptCount>
<Segments>
<Segment><Name>Asylum Demon</Name><Icon /></Segment>
<Segment><Name>-Lower Burg</Name></Segment>
<Segment><Name>{Parish}Bell Gargoyles</Name></Segment>
<Segment><Name>Ornstein &amp; Smough</Name></Segment>
<Segment><Name /></Segment>
</Segments></Run>"#;
        let runs = parse(text, "file").unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].name, "Dark Souls All Bosses");
        assert_eq!(
            names(&runs[0]),
            [
                "Asylum Demon",
                "Lower Burg",
                "Bell Gargoyles",
                "Ornstein & Smough"
            ]
        );
        let groups: Vec<_> = runs[0].splits.iter().map(|split| &split.group).collect();
        assert_eq!(groups, ["", "Parish", "Parish", ""]);
    }

    #[test]
    fn hit_counter_manager_has_a_run_per_profile() {
        let text = "\u{feff}<?xml version=\"1.0\"?>
<!-- comment --><SettingsRoot><Version>11</Version><Profiles><ProfileList>
<Profile><Name>DS1 Hitless</Name><Rows>
<ProfileRow><Title>Taurus</Title><Hits>2</Hits></ProfileRow>
<ProfileRow><Title>Sif</Title><SubSplit>false</SubSplit></ProfileRow>
<ProfileRow><Title>Cat</Title><SubSplit>true</SubSplit></ProfileRow>
<ProfileRow><Title /></ProfileRow>
</Rows></Profile>
<Profile><Name>Empty</Name><Rows /></Profile>
</ProfileList></Profiles></SettingsRoot>";
        let runs = parse(text, "file").unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(
            (runs[0].name.as_str(), names(&runs[0])),
            ("DS1 Hitless", vec!["Taurus", "Sif", "Cat", "Split 4"])
        );
        let groups: Vec<_> = runs[0].splits.iter().map(|split| &split.group).collect();
        assert_eq!(groups, ["", "Sif", "Sif", ""]);
    }

    #[test]
    fn text_is_one_split_per_line() {
        let runs = parse("Asylum\r\n\r\n* Taurus \n", "Any%").unwrap();
        assert_eq!(
            (runs[0].name.as_str(), names(&runs[0])),
            ("Any%", vec!["Asylum", "Taurus"])
        );
        assert!(parse("\n \n", "x").is_err());
        assert!(parse("<Layout></Layout>", "x").is_err());
        assert!(parse("a\0b", "x").is_err());
    }

    #[test]
    fn a_file_cant_ask_for_more_than_a_run_can_have() {
        let error = |text: &str| parse(text, "x").unwrap_err().to_string();
        let many = MOST_SPLITS + 1;
        // A heading that every split would have a copy of.
        let long = "x".repeat(LONGEST_NAME + 1);
        assert!(error(&format!("# {long}\na\nb")).contains("too long"));
        let rows = |row: &str| row.repeat(many);
        assert!(error(&rows("a\n\n").repeat(2)).contains("too many"));
        for (start, row, end) in [
            (
                "<Run><Segments>",
                "<Segment><Name>-a</Name></Segment>",
                "</Segments></Run>",
            ),
            (
                "<SettingsRoot><Profiles><ProfileList><Profile><Rows>",
                "<ProfileRow><Title>a</Title><SubSplit>true</SubSplit></ProfileRow>",
                "</Rows></Profile></ProfileList></Profiles></SettingsRoot>",
            ),
        ] {
            assert!(error(&format!("{start}{}{end}", rows(row))).contains("too many"));
            let row = row.replace("a</", &format!("{long}</"));
            assert!(error(&format!("{start}{row}{end}")).contains("too long"));
        }
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("splits.txt");
        let large = std::fs::File::create(&file).unwrap();
        large.set_len(LARGEST + 1).unwrap();
        assert!(import(&file).unwrap_err().to_string().contains("too large"));
    }
}
