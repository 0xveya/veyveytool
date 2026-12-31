//! Passing on a look with the pages it's on, as a code or a file.
use super::*;
use veyveytool_core::{
    controls,
    custom::GAMES,
    looks::{Added, Shared},
    presets::Page,
    share::{MAX_DECODED, size_note},
    workspace::Feature,
};

/// "1 layout", "2 layouts".
fn layouts(count: usize) -> String {
    format!("{count} layout{}", if count == 1 { "" } else { "s" })
}

/// Where the pages are, with each game once.
fn places(pages: &[FeatureContext]) -> String {
    let games = GAMES.into_iter().filter_map(|game| {
        let of_game = pages.iter().filter(|page| page.game == game);
        let names: Vec<_> = of_game.map(|page| page.section.label()).collect();
        (!names.is_empty()).then(|| format!("{game}: {}", names.join(", ")))
    });
    games.collect::<Vec<_>>().join(" · ")
}

/// The text of a file with a look. A long one isn't one.
fn read(path: &std::path::Path) -> anyhow::Result<String> {
    use std::io::Read as _;
    let mut text = String::new();
    let file = std::fs::File::open(path)?;
    file.take(MAX_DECODED + 1).read_to_string(&mut text)?;
    anyhow::ensure!(text.len() as u64 <= MAX_DECODED, "it is too long");
    Ok(text)
}

/// A name for a file with a look.
fn file_name(name: &str) -> String {
    let letters = name.chars().map(|letter| match letter {
        letter if letter.is_alphanumeric() => letter.to_ascii_lowercase(),
        _ => '-',
    });
    let name: String = letters.collect();
    let words: Vec<_> = name.split('-').filter(|word| !word.is_empty()).collect();
    match words.join("-") {
        name if name.is_empty() => "look.json".to_owned(),
        name => format!("look-{name}.json"),
    }
}

pub(super) fn share_menu(cx: &Context<Desktop>) -> impl IntoElement + use<> {
    let desktop = cx.entity();
    Button::new("look-share")
        .ghost()
        .small()
        .icon(icon("more"))
        .tooltip("Import and export")
        .accessibility_label("Import and export")
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let item = |name: &'static str, edit| {
                Desktop::menu_action(&desktop, name, Action::Looks(edit))
            };
            menu.item(item("Import from file", Edit::ImportFile))
                .item(item("Paste from clipboard", Edit::PasteText))
                .separator()
                .item(item("Export to file", Edit::ExportFile))
                .item(item("Copy share code", Edit::CopyText))
        })
}

impl Desktop {
    /// How a page is arranged, also if nobody opened it yet.
    fn arrangement_of(&self, context: FeatureContext) -> Page {
        let page = self.panes.pages.page(context);
        let is_whole = !(self.panes.detached.iter()).any(|other| other.context == context);
        let opened = (self.workspace.features.iter()).find(|feature| feature.context == context);
        let layout = match opened {
            Some(feature) => feature.layout.clone(),
            None => {
                let mut feature = Feature::new(context);
                feature.load_layout(&self.panes.layouts, page.hidden_panes());
                feature.layout
            }
        };
        // Popped-out panes are missing in it.
        let layout = layout.filter(|_| is_whole);
        let layout = layout.or_else(|| Feature::new(context).default_without(page.hidden_panes()));
        match layout {
            Some(layout) => (layout, page),
            None => presets::usual(context),
        }
    }

    /// A look with the pages it's on, as far as somebody arranged them, and
    /// the layouts that came with it.
    fn shared_look(&self, name: &str) -> Shared {
        let looks = &self.panes.looks;
        let contexts = GAMES
            .into_iter()
            .flat_map(|game| controls::PAGES.map(|section| FeatureContext { game, section }));
        let pages = contexts.filter_map(|context| {
            if looks.name_of(Some(&presets::key(context))) == name {
                let page = self.arrangement_of(context);
                if page != presets::usual(context) {
                    return Some((context, page));
                }
            }
            let mut saved = self.presets.store.for_context(context);
            let preset = saved.find(|preset| preset.name == name)?;
            Some((context, (preset.layout.clone(), preset.page.clone())))
        });
        Shared {
            name: name.to_owned(),
            look: looks.get(name).unwrap_or_default(),
            pages: pages.collect(),
        }
    }

    pub(super) fn copy_look(&mut self, name: &str, cx: &mut Context<Self>) {
        let shared = self.shared_look(name);
        match shared.code() {
            Ok(code) => {
                let with = match shared.pages.len() {
                    0 => String::new(),
                    count => format!(" with {}", layouts(count)),
                };
                let note = size_note(&code);
                cx.write_to_clipboard(ClipboardItem::new_string(code));
                self.set_status(format!("Copied {name}{with} · {note}"), false);
            }
            Err(error) => self.set_status(format!("Share the look: {error:#}"), true),
        }
    }

    /// Adds a look from a code or the text of a file.
    pub(in crate::app) fn add_look(&mut self, text: &str, cx: &mut Context<Self>) {
        let added = looks::import(&mut self.panes.looks, &mut self.presets.store, text);
        let Added { name, pages } = match added {
            Ok(added) => added,
            Err(error) => return self.set_status(format!("Import a look: {error:#}"), true),
        };
        let with = match pages.len() {
            0 => String::new(),
            count => {
                self.schedule_save(saver::SaveTarget::Presets, cx);
                format!(" with {}", layouts(count))
            }
        };
        self.set_status(format!("Added look “{name}”{with}"), false);
        self.ui.looks.open = Some(name);
        self.looks_changed(cx);
    }

    /// Whether a text is a look, for places where something else is pasted.
    pub(in crate::app) fn is_look(text: &str) -> bool {
        veyveytool_core::share::kind(text).as_deref() == Some(looks::KIND)
    }

    pub(super) fn pick_look_file(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import a look".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = picker.await;
            let _ = this.update(cx, |this, cx| {
                match picked {
                    Ok(Ok(Some(paths))) => match paths.first().map(|path| read(path)) {
                        Some(Ok(text)) => this.add_look(&text, cx),
                        Some(Err(error)) => {
                            this.set_status(format!("Import a look: {error:#}"), true)
                        }
                        None => {}
                    },
                    Ok(Ok(None)) => {}
                    _ => this.set_status(
                        "File dialog unavailable; paste a share code instead".into(),
                        true,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn export_look(&mut self, name: &str, cx: &mut Context<Self>) {
        let text = match self.shared_look(name).file() {
            Ok(text) => text,
            Err(error) => return self.set_status(format!("Share the look: {error:#}"), true),
        };
        let dir = veyveytool_storage::data_dir()
            .map(|dir| dir.join("exports"))
            .ok()
            .filter(|dir| std::fs::create_dir_all(dir).is_ok())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let picker = cx.prompt_for_new_path(&dir, Some(&file_name(name)));
        cx.spawn(async move |this, cx| {
            let picked = picker.await;
            let _ = this.update(cx, |this, cx| {
                match picked {
                    Ok(Ok(Some(file))) => match std::fs::write(&file, &text) {
                        Ok(()) => this.set_status(format!("Exported to {}", file.display()), false),
                        Err(error) => {
                            this.set_status(format!("Write {}: {error}", file.display()), true)
                        }
                    },
                    Ok(Ok(None)) => {}
                    _ => this.set_status(
                        "File dialog unavailable; copy the share code instead".into(),
                        true,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The pages that came with a look, and what arranges them like that.
    pub(super) fn look_layouts(&self, name: &str, cx: &Context<Self>) -> Option<Div> {
        let pages = self.presets.store.pages_named(name);
        if pages.is_empty() {
            return None;
        }
        let action = Action::Looks(Edit::UsePages);
        let line = row().gap_3().child(muted(places(&pages))).child(
            self.button("look-use-pages", "Use", action, true, cx)
                .small(),
        );
        Some(line)
    }

    /// Arranges the pages like those that came with a look. How they were is
    /// kept as a layout of theirs.
    pub(super) fn use_look_pages(&mut self, name: &str, cx: &mut Context<Self>) {
        let pages = self.presets.store.pages_named(name);
        let mut used = Vec::new();
        let mut failed = None;
        for context in pages {
            match self.use_look_page(name, context) {
                Ok(()) => used.push(context),
                Err(error) => {
                    let page = context.section.label();
                    failed = Some(format!("{} · {page}: {error:#}", context.game));
                }
            }
        }
        let is_failed = failed.is_some();
        let done = || format!("Using {}", layouts(used.len()));
        self.set_status(failed.unwrap_or_else(done), is_failed);
        // After the status, so a blocked save's error stays visible.
        for context in used {
            self.store_layout(context, cx);
        }
        for target in [saver::SaveTarget::Presets, saver::SaveTarget::Pages] {
            self.save_now(target, cx);
        }
        self.looks_changed(cx);
    }

    fn use_look_page(&mut self, name: &str, context: FeatureContext) -> anyhow::Result<()> {
        let is_whole = !(self.panes.detached.iter()).any(|other| other.context == context);
        anyhow::ensure!(is_whole, "Dock popped-out panes first");
        let current = self.arrangement_of(context);
        let (layout, page) = self.presets.store.resolve(context, name, &current)?;
        (self.presets.store).keep(context, &format!("Before {name}"), current)?;
        self.load_feature(context);
        self.workspace.ensure(context).layout = Some(layout);
        self.panes.pages.set(context, page);
        let key = presets::key(context);
        if self.panes.looks.name_of(Some(&key)) != name {
            self.panes.looks.choose(Some(&key), Some(name));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    // All of it would bring another `#[test]` with it.
    use super::{FeatureContext, Game, Section, file_name, layouts, places};

    #[test]
    fn files_have_plain_names() {
        assert_eq!(file_name("My  Cards 2"), "look-my-cards-2.json");
        assert_eq!(file_name("../../etc/ä"), "look-etc-ä.json");
        assert_eq!(file_name("//"), "look.json");
    }

    #[test]
    fn every_game_is_named_once() {
        let page = |game, section| FeatureContext { game, section };
        let pages = [
            page(Game::EldenRing, Section::Player),
            page(Game::DarkSouls1, Section::Events),
            page(Game::EldenRing, Section::Events),
        ];
        let text = places(&pages);
        assert_eq!(text.matches(&Game::EldenRing.to_string()).count(), 1);
        assert!(text.ends_with(": Player, Events"));
        assert_eq!(
            (layouts(1), layouts(2)),
            ("1 layout".into(), "2 layouts".into())
        );
    }
}
