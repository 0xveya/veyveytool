//! The games below "Unpack" in the sidebar.
use super::*;
use veyveytool_core::sidebar::Group;
use views::{Entry, below};

impl Desktop {
    /// Unpack with the installed games below it, and the replaced textures.
    pub(in crate::app) fn unpack_group(&self, active: bool, cx: &Context<Self>) -> AnyElement {
        let folded = self.ui.pins.is_rail() || self.ui.pins.is_collapsed(Group::Unpack);
        let rows = if folded {
            Vec::new()
        } else {
            self.sidebar_sources(cx)
        };
        let here = active && !rows.iter().any(|(_, open, _)| *open);
        let unpack = Action::Go(Destination::Tab(Tab::Unpack));
        let nav = self.nav("nav-Unpack", "Unpack", "folder", unpack, here, cx);
        let heading = self.foldable(Group::Unpack, "games", nav, cx);
        let rows = rows.into_iter().map(|(name, open, show)| {
            let entry = Entry {
                id: name.clone(),
                name: &name,
                nested: false,
                here: active && open,
                thing: None,
            };
            self.sidebar_entry(Tab::Unpack, entry, Action::Unpack(show), cx)
        });
        column()
            .gap_0p5()
            .child(heading)
            .when(!folded, |group| group.child(below(false).children(rows)))
            .into_any_element()
    }

    /// What the sidebar lists, whether it's open, and how to open it.
    fn sidebar_sources(&self, cx: &Context<Self>) -> Vec<(String, bool, UnpackAction)> {
        let page = &self.unpack;
        #[cfg(feature = "launch")]
        let textures = page.swaps.is_shown();
        #[cfg(not(feature = "launch"))]
        let textures = false;
        let source = (page.inputs.as_ref()).map(|fields| fields[0].read(cx).value());
        let installs = self.unpack_installs().unwrap_or_default();
        #[allow(unused_mut, reason = "Textures are only replaced with `launch`")]
        let mut rows: Vec<_> = (installs.into_iter())
            .map(|(name, path)| {
                let open = !textures && source.as_ref().is_some_and(|source| source.trim() == path);
                (name, open, UnpackAction::OpenSource(path.into()))
            })
            .collect();
        #[cfg(feature = "launch")]
        rows.push(("My textures".into(), textures, UnpackAction::MyTextures));
        rows
    }
}
