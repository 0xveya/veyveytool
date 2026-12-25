//! The picker behind every "Change icon…". Its one field searches the built-in
//! icons, the emotes used before and 7TV, and takes links, ids and paths.
use super::*;
use veyveytool_fuzzy::distance;
use veyveytool_icons::PictureId;

/// What a row of the picker gives a thing.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum Choice {
    BuiltIn(&'static str),
    /// One that's in use already, with its name.
    #[cfg_attr(not(feature = "emotes"), expect(dead_code, reason = "can't be shown"))]
    Used(PictureId, String),
    /// One that was found on 7TV.
    #[cfg(feature = "emotes")]
    Found(Rc<veyveytool_emotes::Emote>),
    /// A file of one's own, asked for if there's no path yet.
    #[cfg(feature = "emotes")]
    File(Option<std::path::PathBuf>),
    Nothing,
}

#[derive(Default)]
pub(super) struct Picking {
    /// What the open picker is for.
    things: Rc<[Thing]>,
    #[cfg(feature = "emotes")]
    pub(super) seventv: seventv::Search,
}

impl Desktop {
    pub(in crate::app) fn pick_icon(
        &mut self,
        things: Rc<[Thing]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if things.is_empty() {
            return;
        }
        self.close_icon_picker(cx);
        self.icons.picking.things = things;
        let placeholder = if cfg!(feature = "emotes") {
            "Search 7TV, or paste a link, an ID or a path…"
        } else {
            "Search icons…"
        };
        let rows = self.icon_rows("");
        self.open_picker(rows, placeholder, window, cx);
        if let Some(palette) = &mut self.ui.palette {
            palette.icons = true;
        }
    }

    /// Forget what only the picker needed.
    pub(in crate::app) fn close_icon_picker(&mut self, cx: &mut App) {
        #[cfg(feature = "emotes")]
        self.close_7tv(cx);
        #[cfg(not(feature = "emotes"))]
        let _ = cx;
    }

    /// Something was typed into the picker.
    pub(in crate::app) fn search_icons(&mut self, text: String, cx: &mut Context<Self>) {
        self.icons.wake();
        #[cfg(feature = "emotes")]
        self.search_7tv(&text, cx);
        let rows = self.icon_rows(&text);
        if let Some(palette) = &mut self.ui.palette {
            palette.query = text;
            palette.show_items(rows);
        }
        cx.notify();
    }

    /// The rows for what was typed, the closest first.
    pub(super) fn icon_rows(&self, typed: &str) -> Vec<PickItem> {
        let things = &self.icons.picking.things;
        let mut choices: Vec<(String, String, Choice)> = Vec::new();
        let built_in = BUILT_IN
            .iter()
            .map(|(name, label)| ((*label).to_owned(), String::new(), Choice::BuiltIn(name)));
        #[cfg(feature = "emotes")]
        {
            if let Some(path) = seventv::path(typed) {
                let name = path.display().to_string();
                return vec![row(things, name, String::new(), Choice::File(Some(path)))];
            }
            choices.extend(self.icons.all.pictures().into_iter().map(|(id, name)| {
                let used = Choice::Used(id.clone(), name.to_owned());
                (name.to_owned(), "Used before".to_owned(), used)
            }));
            let file = ("Choose an AVIF file…".to_owned(), String::new());
            choices.push((file.0, file.1, Choice::File(None)));
        }
        choices.extend(built_in);
        if things.iter().any(|thing| self.has_icon(thing)) {
            choices.push(("None".into(), String::new(), Choice::Nothing));
        }
        let rows = |choices: Vec<(String, String, Choice)>| {
            (choices.into_iter())
                .map(|(title, detail, choice)| row(things, title, detail, choice))
                .collect()
        };
        if typed.trim().is_empty() {
            return rows(choices);
        }
        let mut ranked: Vec<_> = (choices.into_iter())
            .filter_map(|choice| Some((distance(typed, &choice.0)?, choice)))
            .collect();
        #[cfg(feature = "emotes")]
        {
            let used: Vec<_> = self.icons.all.pictures();
            let found = (self.icons.picking.seventv.found.iter())
                .filter(|emote| !used.iter().any(|(id, _)| **id == emote.id));
            ranked.extend(found.map(|emote| {
                // 7TV knows them by more than their name.
                let far = distance(typed, &emote.name).unwrap_or(u32::MAX);
                let found = Choice::Found(emote.clone());
                (far, (emote.name.clone(), emote.owner.clone(), found))
            }));
        }
        ranked.sort_by_key(|(far, _)| *far);
        rows(ranked.into_iter().map(|(_, choice)| choice).collect())
    }

    /// The icon of a row in the picker.
    pub(in crate::app) fn choice_icon(
        &mut self,
        action: &Action,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let Action::SetIcon(_, choice) = action else {
            return None;
        };
        match choice {
            Choice::BuiltIn(name) => built_in(name, 22.),
            #[cfg(feature = "emotes")]
            Choice::Used(..) | Choice::Found(_) | Choice::File(_) => {
                self.picture_of(choice, selected, cx)
            }
            #[cfg(not(feature = "emotes"))]
            Choice::Used(..) => {
                let _ = (selected, cx);
                None
            }
            Choice::Nothing => Some(icon("close").size(dp(18.)).into_any_element()),
        }
    }

    /// What the picker has to say, and whether it's an error.
    pub(in crate::app) fn icon_notice(&self) -> Option<(String, bool)> {
        #[cfg(feature = "emotes")]
        return self.icons.picking.seventv.notice();
        #[cfg(not(feature = "emotes"))]
        None
    }

    pub(in crate::app) fn choose_icon(
        &mut self,
        things: &Rc<[Thing]>,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match choice {
            Choice::Nothing => self.icon_set(things, None, cx),
            Choice::BuiltIn(name) => self.icon_set(things, Some(Icon::BuiltIn(name.into())), cx),
            #[cfg(feature = "emotes")]
            Choice::Used(..) | Choice::Found(_) | Choice::File(_) => {
                self.choose_picture(things, choice, window, cx);
            }
            #[cfg(not(feature = "emotes"))]
            Choice::Used(..) => {
                let _ = window;
            }
        }
        self.close_icon_picker(cx);
    }
}

fn row(things: &Rc<[Thing]>, title: String, detail: String, choice: Choice) -> PickItem {
    PickItem {
        title,
        detail,
        action: Action::SetIcon(things.clone(), choice),
        game: None,
    }
}

#[cfg(feature = "emotes")]
mod seventv;
