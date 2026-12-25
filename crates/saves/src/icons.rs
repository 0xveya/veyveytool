//! What icons of saves, folders and profiles are kept under. The library says
//! nothing about them, so other apps never see them.
use crate::view::View;
use bawa_core::{EntryId, ProfileId, StoredEntryId};
use std::collections::{HashMap, HashSet};
use veyveytool_icons::{Icons, Thing};

/// Saves and folders have one kind, as they share their ids.
const ENTRY: &str = "save";
const PROFILE: &str = "profile";
/// A stored id is a UUID, so it never starts like this.
const PLACE: &str = "at:";

fn stored(id: StoredEntryId) -> Thing {
    Thing::new(ENTRY, id)
}

/// What an entry another app added is known by. It gets an id the first time
/// an app changes something in its profile.
fn place(view: &View, id: EntryId) -> Option<Thing> {
    let path = view.path(view.position(id)?);
    let (game, profile) = view.places.get(&view.profile?)?;
    Some(Thing::new(
        ENTRY,
        format_args!("{PLACE}{game}/{profile}/{path}"),
    ))
}

/// A save or folder of any profile. The ones without an id are only known in
/// the open one.
pub fn entry(view: &View, id: EntryId) -> Option<Thing> {
    match view.stored.get(&id) {
        Some(id) => Some(stored(*id)),
        None => place(view, id),
    }
}

/// bawa has no id for profiles, so they go by their names.
pub fn profile(view: &View, id: ProfileId) -> Option<Thing> {
    let (game, profile) = view.places.get(&id)?;
    Some(Thing::new(PROFILE, format_args!("{game}/{profile}")))
}

/// Keeps icons with what they belong to now that the library is another, and
/// removes those of what was deleted. Whether that changed anything.
pub fn follow(icons: &mut Icons, old: &View, new: &View) -> bool {
    let is_ours = |thing: &Thing| thing.id(ENTRY).is_some() || thing.id(PROFILE).is_some();
    if !icons.things().any(is_ours) {
        return false;
    }
    let mut renamed = HashMap::new();
    let mut gone = Vec::new();
    // What can't be read may still be there.
    let is_gone =
        |profile: ProfileId| !new.places.contains_key(&profile) && new.problems.is_empty();
    for id in old.places.keys() {
        let Some(was) = profile(old, *id) else {
            continue;
        };
        match profile(new, *id) {
            Some(now) if now != was => {
                renamed.insert(was, now);
            }
            None if is_gone(*id) => gone.push(was),
            _ => {}
        }
    }
    let left: HashSet<_> = new.stored.values().collect();
    for (id, stored_id) in &old.stored {
        let profile = id.profile();
        if !left.contains(stored_id) && (new.places.contains_key(&profile) || is_gone(profile)) {
            gone.push(stored(*stored_id));
        }
    }
    if icons.things().any(has_no_id) {
        for node in &new.nodes {
            // It may have got its id while it wasn't in sight.
            let was = match old.node(node.id) {
                Some(old_node) if old_node.stored_id.is_none() => place(old, node.id),
                _ => place(new, node.id),
            };
            if let (Some(was), Some(now)) = (was, entry(new, node.id))
                && was != now
            {
                renamed.insert(was, now);
            }
        }
    }
    gone.retain(|thing| icons.has(thing));
    let removed = icons.remove(&gone);
    icons.rename(&renamed) || removed
}

fn has_no_id(thing: &Thing) -> bool {
    (thing.id(ENTRY)).is_some_and(|id| id.starts_with(PLACE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Organizer, Parent, Position};
    use std::path::{Path, PathBuf};
    use veyveytool_icons::Icon;

    fn library(dir: &Path) -> Organizer {
        let live = dir.join("DRAKS0005.sl2");
        std::fs::write(&live, "x").unwrap();
        let mut organizer = Organizer::open(&dir.join("bawa")).unwrap();
        organizer.create_game("DSR", &live).unwrap();
        organizer
    }

    fn set(icons: &mut Icons, view: &View, ids: &[EntryId], name: &str) {
        let things: Vec<_> = ids.iter().map(|id| entry(view, *id).unwrap()).collect();
        icons.set(&things, Some(&Icon::BuiltIn(name.into())));
    }

    fn shown(icons: &Icons, view: &View) -> Vec<(String, String)> {
        let mut shown: Vec<_> = (view.nodes.iter())
            .filter_map(|node| match icons.get(&entry(view, node.id)?)? {
                Icon::BuiltIn(name) => Some((node.name.clone(), name.clone())),
                Icon::Picture { .. } => None,
            })
            .collect();
        shown.sort();
        shown
    }

    fn pair(name: &str, icon: &str) -> (String, String) {
        (name.to_owned(), icon.to_owned())
    }

    /// Every file of the library with what's in it.
    fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files.extend(self::files(&path));
            } else {
                files.push((path.clone(), std::fs::read(path).unwrap()));
            }
        }
        files.sort();
        files
    }

    #[test]
    fn icons_stay_with_what_is_renamed_and_moved_until_it_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let mut organizer = library(dir.path());
        let save = (organizer.import(None, Default::default(), false)).unwrap();
        let profile = Parent::Profile(organizer.view().profile.unwrap());
        let folder = organizer.create_folder(profile, "Any%").unwrap();
        let before = files(&dir.path().join("bawa"));
        let mut icons = Icons::default();
        let view = organizer.view();
        set(&mut icons, &view, &[save], "cat");
        set(&mut icons, &view, &[folder], "dog");
        assert_eq!(files(&dir.path().join("bawa")), before);
        organizer.rename(save, "sif.sl2").unwrap();
        organizer.rename(folder, "Bosses").unwrap();
        let to = Position::Last(Parent::Folder(folder));
        organizer.move_entries(vec![save], to).unwrap();
        let new = organizer.view();
        assert!(!follow(&mut icons, &view, &new));
        let both = [pair("Bosses", "dog"), pair("sif.sl2", "cat")];
        assert_eq!(shown(&icons, &new), both);
        // After a restart every entry has another `EntryId`.
        drop(organizer);
        let mut organizer = Organizer::open(&dir.path().join("bawa")).unwrap();
        let again = organizer.view();
        assert!(!follow(&mut icons, &View::default(), &again));
        assert_eq!(shown(&icons, &again), both);
        let folder = (again.nodes.iter()).find(|node| node.is_folder).unwrap();
        organizer.delete(vec![folder.id]).unwrap();
        assert!(follow(&mut icons, &again, &organizer.view()));
        assert!(icons.is_empty());
    }

    #[test]
    fn a_save_from_elsewhere_keeps_its_icon_once_it_has_an_id() {
        let dir = tempfile::tempdir().unwrap();
        let organizer = library(dir.path());
        let view = organizer.view();
        let profile = dir
            .path()
            .join("bawa/DSR")
            .join(&view.profile_row().unwrap().name);
        drop(organizer);
        for name in ["a.sl2", "b.sl2"] {
            std::fs::write(profile.join(name), "x").unwrap();
        }
        let mut organizer = Organizer::open(&dir.path().join("bawa")).unwrap();
        let old = organizer.view();
        let find = |name: &str| old.nodes.iter().find(|node| node.name == name).unwrap();
        assert_eq!(find("a.sl2").stored_id, None);
        let mut icons = Icons::default();
        set(&mut icons, &old, &[find("a.sl2").id], "cat");
        set(&mut icons, &old, &[find("b.sl2").id], "dog");
        // Gives both of them an id.
        organizer.rename(find("a.sl2").id, "c.sl2").unwrap();
        let new = organizer.view();
        assert!(follow(&mut icons, &old, &new));
        let both = [pair("b.sl2", "dog"), pair("c.sl2", "cat")];
        assert_eq!(shown(&icons, &new), both);
        assert!(!follow(&mut icons, &new, &new));
    }

    #[test]
    fn profiles_keep_theirs_when_they_or_their_game_are_renamed() {
        let dir = tempfile::tempdir().unwrap();
        let mut organizer = library(dir.path());
        organizer.create_profile("Any%").unwrap();
        let mut old = organizer.view();
        let id = old.profile.unwrap();
        let icon = Icon::BuiltIn("target".into());
        let mut icons = Icons::default();
        icons.set(&[profile(&old, id).unwrap()], Some(&icon));
        organizer.rename_profile(id, "All bosses").unwrap();
        let new = organizer.view();
        assert!(follow(&mut icons, &old, &new));
        assert_eq!(icons.get(&profile(&new, id).unwrap()), Some(&icon));
        old = new;
        organizer.rename_game(old.game.unwrap(), "DS1").unwrap();
        let new = organizer.view();
        assert!(follow(&mut icons, &old, &new));
        assert_eq!(icons.get(&profile(&new, id).unwrap()), Some(&icon));
        organizer.delete_profile(id).unwrap();
        assert!(follow(&mut icons, &new, &organizer.view()));
        assert!(icons.is_empty());
    }
}
