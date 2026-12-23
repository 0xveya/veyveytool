use crate::{Run, lines};
use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node, ParsingOptions};
use std::path::Path;

// Planned once hit counting exists: extend setup/import to bring in full run
// and hit-counter state from AutoHitCounter (borgCode/AutoHitCounter),
// HitCounterManager (topeterk/HitCounterManager), and peeporun
// (cometpuppy/peeporun).

/// The runs in a file of splits; see the crate's description for the formats.
pub fn import(path: &Path) -> Result<Vec<Run>> {
    let bytes = std::fs::read(path).with_context(|| format!("couldn't read {}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    parse(&text, &name).with_context(|| format!("couldn't use {}", path.display()))
}

fn parse(text: &str, name: &str) -> Result<Vec<Run>> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let runs = if text.starts_with('<') {
        let options = ParsingOptions {
            allow_dtd: false,
            ..ParsingOptions::default()
        };
        let document = Document::parse_with_options(text, options)?;
        let root = document.root_element();
        match root.tag_name().name() {
            "Run" => vec![livesplit(root, name)],
            "SettingsRoot" => hit_counter_manager(root),
            other => anyhow::bail!("<{other}> isn't from LiveSplit or HitCounterManager"),
        }
    } else {
        ensure!(!text.contains('\0'), "it isn't text");
        vec![Run::new(name, lines(text))]
    };
    let runs: Vec<_> = (runs.into_iter())
        .filter(|run| !run.splits.is_empty())
        .collect();
    ensure!(!runs.is_empty(), "it has no splits");
    Ok(runs)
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

fn livesplit(root: Node, file: &str) -> Run {
    let name: Vec<_> = [text(root, "GameName"), text(root, "CategoryName")]
        .into_iter()
        .flatten()
        .collect();
    let name = if name.is_empty() {
        file.to_owned()
    } else {
        name.join(" ")
    };
    let splits = children(child(root, "Segments"), "Segment").filter_map(|segment| {
        let name = text(segment, "Name")?;
        // `-name` is a subsplit, and `{group}name` the last one of a group.
        let name = match name.strip_prefix('{').and_then(|rest| rest.split_once('}')) {
            Some((group, "")) => group,
            Some((_, name)) => name,
            None => name.strip_prefix('-').unwrap_or(name),
        };
        Some(name.trim().to_owned()).filter(|name| !name.is_empty())
    });
    Run::new(name, splits)
}

fn hit_counter_manager(root: Node) -> Vec<Run> {
    let list = child(root, "Profiles").and_then(|profiles| child(profiles, "ProfileList"));
    children(list, "Profile")
        .map(|profile| {
            let splits = children(child(profile, "Rows"), "ProfileRow")
                .filter_map(|split| Some(text(split, "Title")?.to_owned()));
            Run::new(text(profile, "Name").unwrap_or("Unnamed"), splits)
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
    }

    #[test]
    fn hit_counter_manager_has_a_run_per_profile() {
        let text = "\u{feff}<?xml version=\"1.0\"?>
<!-- comment --><SettingsRoot><Version>11</Version><Profiles><ProfileList>
<Profile><Name>DS1 Hitless</Name><Rows>
<ProfileRow><Title>Taurus</Title><Hits>2</Hits></ProfileRow>
<ProfileRow><Title>Sif</Title><SubSplit>false</SubSplit></ProfileRow>
</Rows></Profile>
<Profile><Name>Empty</Name><Rows /></Profile>
</ProfileList></Profiles></SettingsRoot>";
        let runs = parse(text, "file").unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(
            (runs[0].name.as_str(), names(&runs[0])),
            ("DS1 Hitless", vec!["Taurus", "Sif"])
        );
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
}
