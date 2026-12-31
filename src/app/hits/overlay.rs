//! The page that shows the run on stream: its address, the designs and how the
//! chosen one looks. Open pages follow every change at once.
use super::{wheel::Swatch, *};
use crate::import::hits::library;
use anyhow::Context as _;
use gpui::{
    ExternalDragPayload, ExternalPaths, FileDragPaths,
    component::{
        input::{Textarea, TextareaState},
        menu::ContextMenuExt as _,
    },
};
use panes::Tile;
use serde_json::Value;
use std::path::{Path, PathBuf};
use veyveytool_core::hits as core;
use veyveytool_hits::Color;
use veyveytool_stream::{Design, FIRST, Feed, Library, Local, PORT, Scene, Stream};
use widgets::card_title;

/// Two designs or tiles fit beside each other.
const TILE: f32 = (view::DETAILS - 41.) / 2.;
/// A design is written this long after its first change at the latest, so that
/// open pages can follow a color that is being chosen.
const WRITE: Duration = Duration::from_millis(60);
/// Tried when the usual port is taken.
const MORE_PORTS: std::ops::Range<u16> = PORT + 1..PORT + 20;
const FONT: &str = "Fontdiner Swanky";
/// Where a design keeps the user's own rules.
const CSS: &str = "css";

/// What a design's colors are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Ink {
    Accent,
    Back,
    Hit,
    Clean,
}

impl Ink {
    const ALL: [(Self, &str); 4] = [
        (Self::Accent, "Main"),
        (Self::Back, "Background"),
        (Self::Hit, "Hit"),
        (Self::Clean, "No hit"),
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Accent => "accent",
            Self::Back => "back",
            Self::Hit => "hit",
            Self::Clean => "clean",
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::app) enum OverlayEdit {
    On(bool),
    /// Take a port that's free.
    OtherPort,
    File(bool),
    Copy(Source),
    Look(Source),
    Choose(String),
    Add,
    Remove(String),
    ShowFiles(String),
    Toggle(&'static str),
    Step(&'static str, i64),
    Areas(&'static str),
    /// Where it is in its source, or as wide as that.
    Side(&'static str),
    AskFont,
    Font(String),
    /// The chosen design as it was at first.
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Source {
    File,
    Server,
}

#[derive(Default)]
pub(in crate::app) struct Overlay {
    pub(in crate::app) settings: core::Overlay,
    stream: Option<Stream>,
    local: Option<Local>,
    file_problem: Option<String>,
    /// Why there's no page.
    problem: Option<String>,
    designs: Vec<Design>,
    /// The chosen design is going to be written.
    is_changed: bool,
    css: Option<Css>,
}

/// The field for the user's own CSS of a design.
struct Css {
    design: String,
    text: String,
    state: Entity<TextareaState>,
    _changed: Subscription,
}

impl Overlay {
    pub(super) fn settings(&self) -> &core::Overlay {
        &self.settings
    }

    fn file_problem(&self) -> Option<String> {
        let written = || {
            let problem = self.local.as_ref()?.problem()?;
            Some(format!("Update overlay.html: {problem}"))
        };
        self.file_problem.clone().or_else(written)
    }

    fn chosen(&self) -> Option<&Design> {
        let by = |id: &str| self.designs.iter().find(|design| design.id == id);
        by(&self.settings.design).or_else(|| by(FIRST))
    }

    fn chosen_mut(&mut self) -> Option<&mut Design> {
        let id = self.chosen()?.id.clone();
        self.designs.iter_mut().find(|design| design.id == id)
    }
}

/// A color of one of ours, and whether it was chosen.
fn color(design: &Design, ink: Ink) -> (Color, bool) {
    let chosen = design.style[ink.key()].as_str().and_then(Color::parse);
    let first = design.first_colors().map(|first| match ink {
        Ink::Accent => first.accent,
        Ink::Back => first.back,
        Ink::Hit => first.hit,
        Ink::Clean => first.clean,
    });
    let first = first.and_then(Color::parse).unwrap_or(Color(MUTED.get()));
    // The page does it the same way.
    let first = match (tint(design), ink) {
        (Some(tint), Ink::Back) => mix(tint, 0, 0.88),
        (Some(tint), Ink::Clean) if design.id == "pink" => mix(tint, WHITE, 0.5),
        _ => first,
    };
    (chosen.unwrap_or(first), chosen.is_some())
}

const WHITE: u32 = 0xff_ffff;

/// The chosen main color, if everything else takes it on.
fn tint(design: &Design) -> Option<Color> {
    let accent = design.style[Ink::Accent.key()].as_str();
    accent
        .and_then(Color::parse)
        .filter(|_| ["pink", "classic"].contains(&design.id.as_str()))
}

fn mix(Color(from): Color, to: u32, much: f32) -> Color {
    let (from, to) = (from.to_be_bytes(), to.to_be_bytes());
    Color(u32::from_be_bytes(std::array::from_fn(|at| {
        let (from, to) = (f32::from(from[at]), f32::from(to[at]));
        (from + (to - from) * much).round() as u8
    })))
}

/// Copies a page that was made for another hit counter, or for ours, with the
/// files it uses.
fn add_page(library: &Library, page: &Path) -> anyhow::Result<Design> {
    let text = std::fs::read(page).with_context(|| format!("Read {}", page.display()))?;
    let feed = Feed::guess(&String::from_utf8_lossy(&text)).with_context(|| {
        let name = page.file_name().unwrap_or_default().to_string_lossy();
        format!("{name} isn't a page for AutoHitCounter, HitCounterManager or veyveytool")
    })?;
    let named = |path: Option<&Path>| {
        let name = path.and_then(Path::file_name);
        name.map(|name| name.to_string_lossy().into_owned())
    };
    let mut folder = page.parent().context("The page is in no folder")?;
    // HitCounterManager's lie in a folder of their own, beside what they use.
    let is_inner = named(Some(folder)).is_some_and(|name| name.eq_ignore_ascii_case("designs"));
    if let Some(outer) = folder.parent().filter(|_| is_inner) {
        folder = outer;
    }
    let stem = named(page.file_stem().map(Path::new)).unwrap_or_default();
    let is_plain = ["index", "overlay", "hitcounter"]
        .iter()
        .any(|plain| stem.eq_ignore_ascii_case(plain));
    let name = named(page.parent().filter(|_| is_plain)).unwrap_or(stem);
    library.add(&name, feed, folder, page.strip_prefix(folder)?, Value::Null)
}

impl Desktop {
    pub(in crate::app) fn read_overlay(&mut self) {
        match core::Overlay::load() {
            Ok(settings) => self.hits.overlay.settings = settings,
            Err(error) => self.set_status(format!("Read the overlay: {error:#}"), true),
        }
        self.open_overlay();
    }

    /// Starts and stops what the settings say.
    pub(in crate::app) fn open_overlay(&mut self) {
        self.hits.overlay.local = None;
        self.hits.overlay.stream = None;
        if self.hits.overlay.settings.local {
            self.read_designs();
            self.start_file();
        }
        if self.hits.overlay.settings.on {
            self.start_overlay();
        }
    }

    pub(super) fn read_designs(&mut self) {
        match library() {
            Ok(library) => self.hits.overlay.designs = library.list(),
            Err(error) => self.set_status(format!("Read the designs: {error:#}"), true),
        }
    }

    /// After an import, which may have chosen a design.
    pub(super) fn set_overlay(&mut self, settings: core::Overlay) {
        self.read_designs();
        if self.hits.overlay.settings != settings {
            let design = settings.design.clone();
            self.hits.overlay.settings = settings;
            self.choose_design(&design);
        }
    }

    fn start_file(&mut self) {
        let overlay = &mut self.hits.overlay;
        overlay.file_problem = None;
        let Some(design) = overlay.chosen().filter(|design| design.is_own()) else {
            return;
        };
        let local = veyveytool_storage::data_dir()
            .and_then(|folder| Local::new(folder.join("obs"), design));
        match local {
            Ok(local) => overlay.local = Some(local),
            Err(error) => overlay.file_problem = Some(format!("Write overlay.html: {error:#}")),
        }
    }

    fn start_overlay(&mut self) {
        let overlay = &mut self.hits.overlay;
        let port = overlay.settings.port.unwrap_or(PORT);
        match library().and_then(|library| Stream::start(library, port)) {
            Ok(stream) => {
                stream.choose(&overlay.settings.design);
                overlay.stream = Some(stream);
                overlay.problem = None;
            }
            Err(error) => {
                overlay.problem = Some(format!("{error:#}"));
                if self.hits.side != Some(Side::Overlay) {
                    self.set_status(format!("Overlay: {error:#}"), true);
                }
            }
        }
        self.feed_overlay();
    }

    fn save_overlay(&mut self) {
        if let Err(error) = self.hits.overlay.settings.save() {
            self.set_status(format!("Save the overlay: {error:#}"), true);
        }
    }

    /// Show open pages how it's going. What they show already isn't sent
    /// again.
    pub(in crate::app) fn feed_overlay(&mut self) {
        // Before that there's no run, and the file still shows the last one.
        if !self.persistence.stores_loaded {
            return;
        }
        let overlay = &self.hits.overlay;
        if overlay.stream.is_none() && overlay.local.is_none() {
            return;
        }
        let scene = self.hit_run().map(|run| {
            let tally = self.hits.board.get(&run.key);
            let at = tally.position(run).min(run.splits.len().saturating_sub(1));
            let name = picker::game_name(match run.splits.len() {
                0 => self.hits_game(),
                _ => run.game_of(at),
            });
            let is_playing = self.snapshot.player_loaded && self.has_game_time(run);
            let is_running = !tally.now.is_done
                && ((is_playing && !self.hits.preferences.paused) || self.is_timing(&run.key));
            let mut scene = Scene::of(&name, run, tally, is_running, picker::game_name);
            // They show no more than seconds.
            let whole = |ms: &mut u64| *ms -= *ms % 1000;
            whole(&mut scene.time_ms);
            for row in &mut scene.splits {
                whole(&mut row.ms);
            }
            scene
        });
        let scene = scene.unwrap_or_default();
        if let Some(stream) = &overlay.stream {
            if overlay.local.is_none() {
                stream.show(scene);
                return;
            }
            stream.show(scene.clone());
        }
        let overlay = &mut self.hits.overlay;
        if let Some(design) = overlay.chosen().cloned()
            && let Some(local) = &mut overlay.local
        {
            local.show(scene, &design);
        }
    }

    pub(super) fn overlay_color(&self, ink: Ink) -> (Color, bool) {
        let chosen = self.hits.overlay.chosen();
        chosen.map_or((Color(MUTED.get()), false), |design| color(design, ink))
    }

    pub(super) fn set_ink(&mut self, ink: Ink, color: Option<Color>, cx: &mut Context<Self>) {
        let color = color.map_or(Value::Null, |color| color.to_string().into());
        self.set_style(ink.key(), color, cx);
    }

    /// Change how the chosen design looks. What is as it was at first isn't
    /// kept.
    fn set_style(&mut self, key: &str, value: Value, cx: &mut Context<Self>) {
        let Some(design) = self.hits.overlay.chosen_mut() else {
            return;
        };
        let is_first = value.is_null() || design.first_style()[key] == value;
        if !design.style.is_object() {
            design.style = Value::Object(serde_json::Map::new());
        }
        if let Some(style) = design.style.as_object_mut() {
            if is_first {
                style.remove(key);
            } else {
                style.insert(key.to_owned(), value);
            }
        }
        if !std::mem::replace(&mut self.hits.overlay.is_changed, true) {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(WRITE).await;
                let _ = this.update(cx, |this, cx| {
                    this.write_design();
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Before another design is chosen, too.
    fn write_design(&mut self) {
        let overlay = &mut self.hits.overlay;
        if !std::mem::take(&mut overlay.is_changed) {
            return;
        }
        let Some(design) = overlay.chosen() else {
            return;
        };
        let result = library().and_then(|library| library.save(design));
        if let Some(stream) = &overlay.stream {
            stream.refresh();
        }
        if let Err(error) = result {
            self.set_status(format!("Save the design: {error:#}"), true);
        }
        self.feed_overlay();
    }

    fn choose_design(&mut self, id: &str) {
        self.write_design();
        self.hits.wheel = None;
        let overlay = &mut self.hits.overlay;
        id.clone_into(&mut overlay.settings.design);
        if let Some(stream) = &overlay.stream {
            stream.choose(id);
        }
        if overlay.settings.local {
            if !overlay.chosen().is_some_and(Design::is_own) {
                overlay.local = None;
            } else if overlay.local.is_none() {
                self.start_file();
            }
        }
        self.save_overlay();
        self.feed_overlay();
    }

    pub(in crate::app) fn add_designs(&mut self, pages: Vec<PathBuf>, cx: &mut Context<Self>) {
        let add = cx.background_spawn(async move {
            pages
                .iter()
                .map(|page| add_page(&library()?, page))
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let added = add.await;
            let _ = this.update(cx, |this, cx| {
                this.read_designs();
                for design in added {
                    match design {
                        Ok(design) => {
                            this.choose_design(&design.id);
                            this.set_status(format!("Added {}", design.name), false);
                        }
                        Err(error) => this.set_status(format!("{error:#}"), true),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn use_source(&mut self, source: Source, preview: bool, cx: &mut Context<Self>) {
        let overlay = &mut self.hits.overlay;
        let text = match source {
            Source::File => {
                if overlay.local.is_none() {
                    overlay.settings.local = true;
                    self.start_file();
                    self.save_overlay();
                    self.feed_overlay();
                }
                let Some(local) = &self.hits.overlay.local else {
                    return;
                };
                if preview {
                    cx.open_with_system(&local.path());
                    return;
                }
                local.path().display().to_string()
            }
            Source::Server => {
                if overlay.stream.is_none() {
                    overlay.settings.on = true;
                    self.start_overlay();
                    self.save_overlay();
                }
                let Some(stream) = &self.hits.overlay.stream else {
                    return;
                };
                if preview {
                    cx.open_url(&stream.address());
                    return;
                }
                stream.address()
            }
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        self.set_status(format!("Copied {text}"), false);
    }

    pub(super) fn edit_overlay(
        &mut self,
        edit: OverlayEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let overlay = &mut self.hits.overlay;
        let style = |key: &str| {
            overlay
                .chosen()
                .map_or(Value::Null, |design| design.whole_style()[key].clone())
        };
        match edit {
            OverlayEdit::On(is_on) => {
                overlay.settings.on = is_on;
                overlay.stream = None;
                overlay.problem = None;
                if is_on {
                    self.start_overlay();
                }
                self.save_overlay();
            }
            OverlayEdit::OtherPort => {
                let is_free =
                    |port: &u16| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok();
                overlay.settings.port = MORE_PORTS.into_iter().find(is_free);
                overlay.settings.on = true;
                self.start_overlay();
                self.save_overlay();
            }
            OverlayEdit::File(on) => {
                overlay.settings.local = on;
                overlay.local = None;
                overlay.file_problem = None;
                if on {
                    self.start_file();
                }
                self.save_overlay();
            }
            OverlayEdit::Copy(source) | OverlayEdit::Look(source) => {
                self.use_source(source, matches!(edit, OverlayEdit::Look(_)), cx);
            }
            OverlayEdit::Choose(id) => self.choose_design(&id),
            OverlayEdit::Add => self.ask_for_page(cx),
            OverlayEdit::Remove(id) => {
                let removed = library().and_then(|library| library.remove(&id));
                if overlay.settings.design == id {
                    self.choose_design(FIRST);
                }
                self.read_designs();
                if let Err(error) = removed {
                    self.set_status(format!("Remove the design: {error:#}"), true);
                }
            }
            OverlayEdit::ShowFiles(id) => {
                let design = overlay.designs.iter().find(|design| design.id == id);
                let files = library().ok().zip(design);
                if let Some(files) = files.and_then(|(library, design)| library.files(design)) {
                    cx.reveal_path(&files);
                }
            }
            OverlayEdit::Toggle(key) => {
                let is_on = style(key) == Value::Bool(true);
                self.set_style(key, (!is_on).into(), cx);
            }
            OverlayEdit::Step(key, by) => {
                let value = style(key).as_i64().unwrap_or(0) + by;
                self.set_style(key, value.into(), cx);
            }
            OverlayEdit::Areas(areas) => self.set_style("areas", areas.into(), cx),
            OverlayEdit::Side(side) => self.set_style("side", side.into(), cx),
            OverlayEdit::AskFont => self.ask_for_font(window, cx),
            OverlayEdit::Font(font) => self.set_style("font", font.into(), cx),
            OverlayEdit::Reset => {
                if let Some(design) = overlay.chosen_mut() {
                    design.style = Value::Null;
                    overlay.is_changed = true;
                    self.hits.wheel = None;
                    self.write_design();
                }
            }
        }
    }

    fn ask_for_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let item = |title: &str, font: &str| palette::PickItem {
            title: title.into(),
            detail: String::new(),
            action: Action::Hits(HitsAction::Overlay(OverlayEdit::Font(font.into()))),
            game: None,
        };
        let mut fonts = cx.text_system().all_font_names();
        fonts.retain(|font| font != FONT && !font.starts_with('.'));
        fonts.sort_by_key(|font| font.to_lowercase());
        fonts.dedup();
        let items = [item("The design's", ""), item(FONT, FONT)];
        let items = (items.into_iter())
            .chain(fonts.iter().map(|font| item(font, font)))
            .collect();
        self.open_picker(items, "Font…", window, cx);
    }

    /// Close what's beside the splits, or first the wheel.
    pub(in crate::app) fn close_hits_side(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.let_go_of_wheel(window, cx) {
            return true;
        }
        let is_open = self.hits.wheel.take().is_some()
            || self.hits.side.take().is_some()
            || self.hits.selected.take().is_some();
        if is_open {
            cx.notify();
        }
        is_open
    }

    fn obs_sources(&self, cx: &Context<Self>) -> Div {
        let overlay = &self.hits.overlay;
        let act = |edit| Action::Hits(HitsAction::Overlay(edit));
        let source = |kind, name: &'static str, on, change, enabled| {
            row()
                .gap_1()
                .child(label(name).flex_1())
                .child(
                    self.icon_button(
                        format!("copy-{name}"),
                        "copy",
                        if kind == Source::File {
                            "Copy the local file path"
                        } else {
                            "Copy the server URL"
                        },
                        act(OverlayEdit::Copy(kind)),
                        enabled,
                        cx,
                    )
                    .small(),
                )
                .child(
                    self.icon_button(
                        format!("preview-{name}"),
                        "open",
                        "Preview in browser",
                        act(OverlayEdit::Look(kind)),
                        enabled,
                        cx,
                    )
                    .small(),
                )
                .when(enabled, |row| {
                    row.child(self.setting_switch(name, name, on, act(change), cx))
                })
        };
        let settings = &overlay.settings;
        let own = overlay.chosen().is_some_and(Design::is_own);
        let file = source(
            Source::File,
            "Local file",
            settings.local,
            OverlayEdit::File(!settings.local),
            own,
        );
        let file = column()
            .gap_1()
            .child(file)
            .when(!own, |file| {
                file.child(muted("Server only for imported designs"))
            })
            .when_some(overlay.local.as_ref(), |file, local| {
                file.child(
                    div()
                        .id("drag-html")
                        .cursor_grab()
                        .child(muted("overlay.html"))
                        .on_drag(local.path(), |path, _, _, cx| {
                            cx.new(|_| ExternalPaths([path.clone()].into_iter().collect()))
                        })
                        .external_drag_payload(|path: &PathBuf, _, _| {
                            Some(ExternalDragPayload::Files(FileDragPaths::new([(
                                path.clone(),
                                false,
                            )])))
                        }),
                )
            })
            .when_some(overlay.file_problem(), |file, error| {
                file.child(label(error).text_color(BAD.rgb()))
            });
        let server = source(
            Source::Server,
            "Local server",
            settings.on,
            OverlayEdit::On(!settings.on),
            true,
        );
        let mut server = column().gap_1().child(server);
        if let Some(problem) = &overlay.problem {
            server = server
                .child(label(problem.clone()).text_color(BAD.rgb()))
                .child(self.button(
                    "overlay-port",
                    "Use another port",
                    act(OverlayEdit::OtherPort),
                    true,
                    cx,
                ));
        } else if let Some(stream) = &overlay.stream {
            let open = stream.connected();
            server = server.child(
                row()
                    .gap_2()
                    .child(muted(stream.address()))
                    .child(muted(format!("{open} open"))),
            );
        }
        column().gap_2().child(file).child(server)
    }

    fn design_tile(&self, design: &Design, is_chosen: bool, cx: &Context<Self>) -> AnyElement {
        let accent = ACCENT.get();
        let id = design.id.clone();
        let tile = Button::new(SharedString::from(format!("design-{id}")))
            .ghost()
            .w(dp(TILE))
            .h(dp(104.))
            .p(dp(6.))
            .rounded(dp(8.))
            .toggled(is_chosen)
            .selected(is_chosen)
            .accessibility_label(design.name.clone())
            .bg(if is_chosen {
                rgba((accent << 8) | 0x2b)
            } else {
                SURFACE.rgb()
            })
            .child(
                column()
                    .w(dp(TILE - 12.))
                    .gap(dp(5.))
                    .child(small_design(design))
                    .child(
                        label(design.name.clone())
                            .text_size(dp(12.))
                            .text_center()
                            .truncate(),
                    ),
            )
            .on_click(cx.listener({
                let id = id.clone();
                move |this, _, window, cx| {
                    let choose = OverlayEdit::Choose(id.clone());
                    this.hits_action(HitsAction::Overlay(choose), window, cx);
                }
            }));
        if design.is_own() {
            return tile.into_any_element();
        }
        let desktop = cx.entity();
        div()
            .id(SharedString::from(format!("design-menu-{id}")))
            .child(tile)
            .context_menu(move |menu, _, _| {
                let item = |name: &'static str, edit| {
                    let action = Action::Hits(HitsAction::Overlay(edit));
                    Self::menu_action(&desktop, name, action)
                };
                menu.item(item("Show its files", OverlayEdit::ShowFiles(id.clone())))
                    .separator()
                    .item(item("Remove", OverlayEdit::Remove(id.clone())))
            })
            .into_any_element()
    }

    fn design_settings(&self, design: &Design, cx: &mut Context<Self>) -> Vec<Div> {
        let act = |edit| Action::Hits(HitsAction::Overlay(edit));
        let style = design.whole_style();
        let has = |key: &str| !style[key].is_null();
        let line = |name: &'static str| {
            row()
                .min_h(dp(32.))
                .gap_2()
                .child(label(name).flex_1().truncate())
        };
        let shown = [
            ("title", "Name"),
            ("attempts", "Attempt"),
            ("bar", "Progress"),
            ("ahead", "Difference"),
            ("best", "Best run"),
            ("time", "Time"),
            ("finished", "Finish"),
        ];
        let shown = shown.into_iter().filter(|(key, _)| has(key));
        let shown = shown.map(|(key, name)| {
            let look = Tile::Switch(style[key] == Value::Bool(true));
            let id = format!("overlay-{key}");
            div().w(dp(TILE)).child(
                self.tile_button(id, name, look, act(OverlayEdit::Toggle(key)), true, cx)
                    .h(dp(34.)),
            )
        });
        let shown = column()
            .gap_2()
            .child(self.group_title("Shown", 0))
            .child(div().flex().flex_wrap().gap_2().children(shown));

        let steps = [
            ("rows", "Rows", 1, 0..=40),
            ("size", "Text size", 1, 10..=60),
            ("round", "Corners", 2, 0..=40),
            ("plate", "Background %", 5, 0..=100),
        ];
        let steps = steps.into_iter().filter(|(key, ..)| has(key));
        let steps = steps.map(|(key, name, by, range)| {
            let value = style[key].as_i64().unwrap_or(0);
            let button = |glyph, tip, by: i64| {
                let can = range.contains(&(value + by));
                let step = act(OverlayEdit::Step(key, by));
                self.icon_button(format!("overlay-{key}-{glyph}"), glyph, tip, step, can, cx)
                    .small()
            };
            let text = match (key, value) {
                ("rows", 0) => "All".to_owned(),
                _ => value.to_string(),
            };
            line(name)
                .child(button("remove", "Less", -by))
                .child(label(text).w(dp(28.)).text_center())
                .child(button("add", "More", by))
        });
        let areas = has("areas").then(|| {
            let areas = [
                ("Fold", "fold"),
                ("As headings", "headings"),
                ("Off", "off"),
            ]
            .map(|(name, key)| (name, style["areas"] == key, act(OverlayEdit::Areas(key))));
            line("Areas").child(self.setting_choice("overlay-areas", "Areas", areas.into(), cx))
        });
        let sides = [("Left", "left"), ("Right", "right"), ("Full width", "full")]
            .map(|(name, key)| (name, style["side"] == key, act(OverlayEdit::Side(key))));
        let side =
            line("Side").child(self.setting_choice("overlay-side", "Side", sides.into(), cx));
        let font = style["font"].as_str().filter(|font| !font.is_empty());
        let font = line("Font").child(
            self.button(
                "overlay-font",
                font.unwrap_or("The design's").to_owned(),
                act(OverlayEdit::AskFont),
                true,
                cx,
            )
            .small()
            .dropdown_caret(true),
        );
        let looks = column()
            .child(self.group_title("Look", 0))
            .children(areas)
            .child(side)
            .children(steps)
            .child(font);

        let colors =
            Ink::ALL.map(|(ink, name)| self.color_line(Swatch::Overlay(ink), name, None, cx));
        let colors = column()
            .child(self.group_title("Colors", 0))
            .children(colors);
        let css = self.hits.overlay.css.as_ref().map(|css| {
            column()
                .gap_2()
                .child(self.group_title("CSS", 0))
                .child(Textarea::new(&css.state).h(dp(110.)))
        });
        [shown, looks, colors].into_iter().chain(css).collect()
    }

    /// The text field with the chosen design's own rules.
    fn open_css(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let design = self.hits.overlay.chosen().filter(|design| design.is_own());
        let Some(design) = design else {
            self.hits.overlay.css = None;
            return;
        };
        let id = design.id.clone();
        let text = design.style[CSS].as_str().unwrap_or_default().to_owned();
        let open = self.hits.overlay.css.as_ref();
        if open.is_some_and(|open| open.design == id && open.text == text) {
            return;
        }
        let state = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).placeholder(".hits { color: gold }");
            state.set_value(text.clone(), window, cx);
            state
        });
        let changed = cx.subscribe(&state, |this, state, event: &InputEvent, cx| {
            let text = state.read(cx).value().to_string();
            let open = this.hits.overlay.css.as_mut();
            if let Some(open) = open.filter(|open| open.text != text)
                && matches!(event, InputEvent::Change)
            {
                open.text.clone_from(&text);
                this.set_style(CSS, text.into(), cx);
            }
        });
        self.hits.overlay.css = Some(Css {
            design: id,
            text,
            state,
            _changed: changed,
        });
    }

    pub(super) fn overlay_panel(
        &mut self,
        below: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.open_css(window, cx);
        let act = |edit| Action::Hits(HitsAction::Overlay(edit));
        let overlay = &self.hits.overlay;
        let chosen = overlay.chosen().cloned();
        let id = chosen.as_ref().map(|design| design.id.as_str());
        let accent = ACCENT.get();
        let head = row()
            .gap_2()
            .child(card_title("OBS").flex_1())
            .child(muted(source_size(chosen.as_ref())))
            .child(
                self.icon_button(
                    "overlay-close",
                    "close",
                    "Close",
                    Action::Hits(HitsAction::Side(None)),
                    true,
                    cx,
                )
                .small(),
            );
        let is_changed = chosen
            .as_ref()
            .is_some_and(|design| design.is_own() && !design.style.is_null());
        let designs = column()
            .gap_2()
            .child(
                row()
                    .gap_1()
                    .child(self.group_title("Designs", 0).flex_1())
                    .child(
                        self.icon_button(
                            "overlay-reset",
                            "undo",
                            "Reset this design",
                            act(OverlayEdit::Reset),
                            is_changed,
                            cx,
                        )
                        .small(),
                    )
                    .child(
                        self.icon_button(
                            "overlay-add",
                            "add",
                            "Add an HTML design",
                            act(OverlayEdit::Add),
                            true,
                            cx,
                        )
                        .small(),
                    ),
            )
            .child(
                div().flex().flex_wrap().gap_2().children(
                    (overlay.designs.iter())
                        .map(|design| self.design_tile(design, id == Some(&design.id), cx)),
                ),
            );
        let settings = chosen
            .filter(Design::is_own)
            .map(|design| self.design_settings(&design, cx));
        column()
            .id("hits-overlay-panel")
            .flex_shrink_0()
            .overflow_y_scroll()
            .p_4()
            .gap_5()
            .border_color(BORDER.rgb())
            .map(|panel| {
                if below {
                    panel.w_full().max_h(dp(320.)).border_t_1()
                } else {
                    panel.w(dp(view::DETAILS)).h_full().border_l_1()
                }
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(landing(accent)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add_designs(paths.paths().to_vec(), cx);
            }))
            .child(head)
            .child(self.obs_sources(cx).flex_shrink_0())
            .child(designs.flex_shrink_0())
            .children((settings.into_iter().flatten()).map(|part| part.flex_shrink_0()))
            .into_any_element()
    }
}

/// Leave room for the title, totals and finish as well as all requested rows.
fn source_size(design: Option<&Design>) -> String {
    let Some(design) = design else {
        return String::new();
    };
    let style = design.whole_style();
    let size = style["size"].as_u64().unwrap_or(20).clamp(8, 100);
    let (width, height) = if !design.is_own() {
        (
            style["overlayWidth"].as_u64().unwrap_or(480),
            style["overlayHeight"].as_u64().unwrap_or(720),
        )
    } else if design.id == "bar" {
        (size * 36, size * 3)
    } else {
        let rows = style["rows"]
            .as_u64()
            .filter(|n| *n > 0)
            .unwrap_or(16)
            .min(40);
        (size * 26, size * (rows * 2 + 10))
    };
    format!("{width} × {height}")
}

/// A design in small, in its colors.
fn small_design(design: &Design) -> Div {
    let frame = column()
        .w_full()
        .h(dp(68.))
        .rounded(dp(5.))
        .overflow_hidden();
    let Some(first) = design.first_colors() else {
        return frame
            .items_center()
            .justify_center()
            .bg(HOVER.rgb())
            .text_color(MUTED.rgb())
            .child(icon("image").size(dp(22.)));
    };
    let ink = |ink| rgb(color(design, ink).0.0);
    let text = match tint(design) {
        Some(tint) => mix(tint, WHITE, 0.72),
        None => Color::parse(first.text).unwrap_or(Color(TEXT.get())),
    };
    let text = rgb(text.0);
    let bar = |color: Rgba, wide: f32| div().h(dp(4.)).w(dp(wide)).rounded(dp(2.)).bg(color);
    let frame = frame.bg(ink(Ink::Back)).px(dp(7.)).py(dp(7.));
    if design.id == "bar" {
        let part = |color| div().flex_1().h(dp(4.)).rounded(dp(2.)).bg(color);
        let later = text.opacity(0.25);
        return frame
            .justify_center()
            .gap(dp(8.))
            .child(
                row()
                    .justify_between()
                    .child(bar(text, 44.))
                    .child(bar(ink(Ink::Hit), 10.)),
            )
            .child(row().gap(dp(2.)).children([
                part(ink(Ink::Clean)),
                part(ink(Ink::Hit)),
                part(ink(Ink::Clean)),
                part(later),
                part(later),
                part(later),
            ]));
    }
    let split = |wide: f32, color: Rgba, back: Option<Rgba>| {
        let is_dark = back.is_some() && design.id == "peeporun";
        let text = if is_dark { rgb(0) } else { text };
        row()
            .h(dp(11.))
            .mx(dp(-7.))
            .px(dp(7.))
            .justify_between()
            .when_some(back, |line, back| line.bg(back))
            .child(bar(text, wide))
            .child(bar(color, 7.))
    };
    let now = match tint(design) {
        // White has to be read on it.
        Some(tint) => mix(tint, 0, 0.35),
        None => Color::parse(first.now).unwrap_or(Color(HOVER.get())),
    };
    let now = rgb(now.0);
    frame
        .child(
            row()
                .h(dp(12.))
                .justify_center()
                .child(bar(ink(Ink::Accent), 48.)),
        )
        .child(split(46., ink(Ink::Clean), None))
        .child(split(34., ink(Ink::Hit), None))
        .child(split(52., ink(Ink::Hit), Some(now)))
        .child(split(40., text.opacity(0.35), None))
}

#[cfg(test)]
mod tests {
    use super::{Color, Feed, Ink, Library, add_page, color, mix};
    use serde_json::json;
    use std::fs;

    #[test]
    fn source_size_tracks_the_design() {
        let dir = tempfile::tempdir().unwrap();
        let library = Library::new(dir.path());
        let mut pink = library.get("pink").unwrap();
        assert_eq!(super::source_size(Some(&pink)), "520 × 680");
        pink.style = json!({"size": 24, "rows": 20});
        assert_eq!(super::source_size(Some(&pink)), "624 × 1200");
        assert_eq!(
            super::source_size(Some(&library.get("bar").unwrap())),
            "864 × 72"
        );
    }

    #[test]
    fn pages_are_told_apart_and_named() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let library = Library::new(to.path());
        let write = |path: &str, text: &str| {
            let path = from.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        };
        let page = write("Red/overlay.html", "new WebSocket('ws://localhost:16200')");
        let design = add_page(&library, &page).unwrap();
        assert_eq!((&*design.name, design.feed), ("Red", Feed::AutoHitCounter));

        write("tool/icons/skull.png", "");
        let page = write(
            "tool/Designs/Mine.html",
            "<img src='../icons/skull.png'><script>DoVisualUpdate()</script>",
        );
        let design = add_page(&library, &page).unwrap();
        assert_eq!(
            (&*design.name, design.feed),
            ("Mine", Feed::HitCounterManager)
        );
        let files = library.files(&design).unwrap();
        assert!(files.join("icons/skull.png").exists());

        let page = write("letter.html", "Dear diary");
        let error = add_page(&library, &page).unwrap_err().to_string();
        assert!(error.contains("letter.html isn't a page"), "{error}");
        assert_eq!(library.list().iter().filter(|d| !d.is_own()).count(), 2);
    }

    #[test]
    fn a_main_color_tints_the_others() {
        let folder = tempfile::tempdir().unwrap();
        let mut design = Library::new(folder.path()).get("pink").unwrap();
        assert_eq!(color(&design, Ink::Accent), (Color(0xff_0099), false));
        design.style = json!({ "accent": "#0000ff", "hit": "#123456" });
        assert_eq!(color(&design, Ink::Accent), (Color(0xff), true));
        assert_eq!(color(&design, Ink::Back), (Color(0x1f), false));
        assert_eq!(color(&design, Ink::Hit), (Color(0x12_3456), true));
        assert_eq!(mix(Color(0), 0xff_ffff, 0.5), Color(0x80_8080));
    }
}
