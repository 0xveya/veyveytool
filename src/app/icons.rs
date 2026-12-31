//! Icons of anything in the app: which one a thing has, and how it's drawn.
//!
//! Something gets icons with a [`Thing`] for it, [`Desktop::chosen_icon`] where
//! it's drawn, [`change_icon`] in its menu and [`Desktop::forget_icon`] where
//! it's deleted.
use super::*;
use gpui::component::menu::PopupMenuItem;
use std::rc::Rc;
use veyveytool_icons::{Icon, Icons, Thing};

mod picker;
#[cfg(feature = "emotes")]
mod pictures;

pub(super) use picker::Choice;

/// The icons that come with the app and stand for something, with their names.
const BUILT_IN: [(&str, &str); 18] = [
    ("dashboard", "Dashboard"),
    ("target", "Target"),
    ("travel", "Travel"),
    ("items", "Items"),
    ("person", "Player"),
    ("events", "Events"),
    ("tools", "Tools"),
    ("saves", "Saves"),
    ("pin", "Pin"),
    ("folder", "Folder"),
    ("star", "Star"),
    ("hits", "Hits"),
    ("map", "Map"),
    ("gamepad", "Gamepad"),
    ("flow", "Flowchart"),
    ("videocam", "Camera"),
    ("home", "Home"),
    ("sun", "Sun"),
];

#[derive(Default)]
pub(super) struct IconState {
    pub(super) all: Icons,
    picking: picker::Picking,
    #[cfg(feature = "emotes")]
    pub(super) pictures: pictures::Pictures,
}

impl IconState {
    /// The window is in use, so emotes move.
    pub(super) fn wake(&self) {
        #[cfg(feature = "emotes")]
        self.pictures.wake();
    }
}

pub(super) fn workspace(id: u64) -> Thing {
    Thing::new("workspace", id)
}

/// The workspace this is, if it's one. A built-in icon is part of the
/// workspace itself, so that it's shared with it.
fn workspace_id(thing: &Thing) -> Option<u64> {
    thing.id("workspace")?.parse().ok()
}

/// A run saves and hits are for.
pub(super) fn run(key: &str) -> Thing {
    Thing::new("run", key)
}

/// The row of a button's menu that changes an icon.
pub(super) fn change(thing: Thing) -> super::choices::Choice {
    let action = Action::ChangeIcon(Rc::new([thing]));
    super::choices::Choice::new("Change icon…", action)
}

/// [`change`] for the menu of a right click.
pub(super) fn change_icon(desktop: &Entity<Desktop>, thing: Thing) -> PopupMenuItem {
    Desktop::menu_action(
        desktop,
        "Change icon…",
        Action::ChangeIcon(Rc::new([thing])),
    )
}

/// A button that says the name of a thing, with its icon in front.
pub(super) fn named(button: Button, icon: Option<AnyElement>, name: &str) -> Button {
    let name = name.to_owned();
    match icon {
        Some(icon) => button.child(row().gap_2().child(icon).child(label(name))),
        None => button.label(name),
    }
}

fn built_in(name: &str, side: f32) -> Option<AnyElement> {
    let (name, _) = BUILT_IN.iter().find(|(known, _)| *known == name)?;
    let icon = icon(name).size(dp(side)).flex_shrink_0();
    Some(icon.into_any_element())
}

impl Desktop {
    /// The icon someone chose for a thing, `side` wide and high. There's none
    /// if this build can't show it or its file is gone, so that the usual one
    /// is drawn.
    pub(super) fn chosen_icon(&self, thing: &Thing, side: f32) -> Option<AnyElement> {
        match self.icons.all.get(thing)? {
            // They have a margin that pictures don't.
            Icon::BuiltIn(name) => built_in(name, side),
            #[cfg(feature = "emotes")]
            Icon::Picture { id, .. } => {
                let key = pictures::Key::Kept(id.clone());
                let pictures = &self.icons.pictures;
                (!pictures.has_failed(&key))
                    .then(|| pictures.draw(key, dp(side)).into_any_element())
            }
            #[cfg(not(feature = "emotes"))]
            Icon::Picture { .. } => None,
        }
    }

    /// These things have this icon from now on.
    fn icon_set(&mut self, things: &[Thing], icon: Option<Icon>, cx: &mut Context<Self>) {
        let mut in_store = things.to_vec();
        let ids: Vec<_> = things.iter().filter_map(workspace_id).collect();
        for id in &ids {
            let Some(workspace) = self.workspaces.store.get_mut(*id) else {
                continue;
            };
            match &icon {
                Some(Icon::Picture { .. }) => continue,
                Some(Icon::BuiltIn(name)) => workspace.glyph = Some(name.clone()),
                None => workspace.glyph = None,
            }
            workspace.image = None;
            let thing = self::workspace(*id);
            in_store.retain(|other| *other != thing);
            self.forget_icon(&thing, cx);
        }
        if !ids.is_empty() {
            self.save_now(saver::SaveTarget::Workspaces, cx);
        }
        if self.icons.all.set(&in_store, icon.as_ref()) {
            self.save_now(saver::SaveTarget::Icons, cx);
        }
        // What went wrong with the one before doesn't matter anymore.
        if self.feedback.status.starts_with("Icon: ") {
            self.set_status(String::new(), false);
        }
        cx.notify();
    }

    /// A thing is gone, or has an icon of another kind.
    pub(super) fn forget_icon(&mut self, thing: &Thing, cx: &mut Context<Self>) {
        if self.icons.all.remove(std::slice::from_ref(thing)) {
            self.save_now(saver::SaveTarget::Icons, cx);
        }
    }

    fn has_icon(&self, thing: &Thing) -> bool {
        self.icons.all.has(thing)
            || (workspace_id(thing).and_then(|id| self.workspaces.store.get(id)))
                .is_some_and(|workspace| workspace.glyph.is_some() || workspace.image.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::{BUILT_IN, workspace, workspace_id};
    use crate::app::assets::Assets;
    use gpui_kit::AssetSource as _;

    #[test]
    fn every_built_in_icon_is_there() {
        for (name, label) in BUILT_IN {
            let file = Assets.load(&format!("material/{name}")).unwrap();
            assert!(file.is_some(), "{label}");
        }
    }

    #[test]
    fn a_workspace_is_known_by_its_thing() {
        assert_eq!(workspace_id(&workspace(7)), Some(7));
        assert_eq!(workspace_id(&super::run("7")), None);
    }
}
