//! Everything the texture replacement shows, in one panel.
use super::*;
use gpui::component::tooltip::Tooltip;
use veyveytool_core::textures::Replacement;

const TILE: (f32, f32) = (120., 78.);
const LARGE: (f32, f32) = (480., 270.);

/// A page of it: what's in the header row after the title, and below that.
struct Shown {
    title: String,
    middle: Div,
    end: Div,
    body: Div,
}

impl Desktop {
    /// The open choice, what was just replaced, or the list. `None` while
    /// there is nothing to show, so it can stand in for any other view.
    pub(in crate::app::unpack) fn render_textures(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.unpack.swaps;
        let width = window.viewport_size().width;
        let small = width < dp(860.);
        let shown = if let Some(choices) = &state.choices {
            self.texture_choice(choices, small, cx)
        } else if let Some(name) = &state.waiting {
            Shown {
                title: name.clone(),
                middle: row(),
                end: row(),
                body: column(),
            }
        } else {
            match (state.view?, state.library.items.last()) {
                (View::Result, Some(item)) => self.texture_result(item, small, cx),
                _ => self.texture_list(small, cx),
            }
        };
        let accent = ACCENT.get();
        let narrow = width < dp(1200.);
        let progress = match state.progress {
            Some((done, total)) => Some(format!("Indexing · {done}/{total}")),
            None => (state.busy || state.looking).then(|| "Working…".to_owned()),
        };
        // It would push the button to a second line and back.
        let progress = progress.filter(|_| !small || state.choices.is_none());
        let back = Button::new("textures-back")
            .ghost()
            .icon(icon("back"))
            .tooltip("Back")
            .accessibility_label("Back")
            .on_click(cx.listener(|this, _, _, cx| this.unpack.swaps.close(cx)));
        let header = page_header()
            .when(narrow, |header| {
                header.h_auto().min_h(dp(52.)).py_2().flex_wrap()
            })
            .child(back)
            .child(page_title(shown.title).flex_shrink_1().min_w_0().truncate())
            .child(shown.middle)
            .child(div().flex_1())
            .children(progress.map(muted))
            .child(shown.end);
        let body = column()
            .gap_4()
            .px_4()
            .pb_4()
            .when(!state.message.is_empty(), |body| {
                let color = if state.error { &BAD } else { &MUTED };
                body.child(label(state.message.clone()).text_color(color.rgb()))
            })
            .child(shown.body);
        Some(
            column()
                .id("textures-panel")
                .size_full()
                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(landing(accent)))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                    this.drop_pictures(paths, None, window, cx);
                    cx.stop_propagation();
                }))
                .child(header)
                .children(self.launch_feedback(cx).map(|it| div().pb_3().child(it)))
                .child(div().flex_1().min_h_0().overflow_y_scrollbar().child(body))
                .into_any_element(),
        )
    }

    /// For a texture's details: edit it or put a picture in its place.
    pub(in crate::app::unpack) fn texture_controls(
        &self,
        key: ContainerKey,
        cx: &Context<Self>,
    ) -> [Button; 2] {
        let edit = key.clone();
        [
            Button::new("texture-edit-original")
                .small()
                .label("Edit as PNG")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.unpack.swaps.send(Job::EditOriginal(edit.clone()), cx)
                })),
            Button::new("texture-replace-original")
                .small()
                .label("Replace…")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_picture(Some(key.clone()), window, cx)
                })),
        ]
    }

    /// Why the last of these didn't work.
    pub(in crate::app::unpack) fn texture_error(&self) -> Option<Div> {
        let state = &self.unpack.swaps;
        (state.error).then(|| {
            label(state.message.clone())
                .text_size(dp(12.))
                .text_color(BAD.rgb())
        })
    }

    fn texture_choice(&self, choices: &Choices, small: bool, cx: &Context<Self>) -> Shown {
        let state = &self.unpack.swaps;
        let selected = choices.targets();
        let first = selected.first();
        let count = super::file_count(&selected);
        let (replace, name) = (selected.clone(), file_name(&choices.picture));
        let main = Button::new("texture-choose")
            .primary()
            .label(if count > 1 {
                format!("Replace in {count} files")
            } else {
                "Replace".into()
            })
            .disabled(selected.is_empty())
            .on_click(cx.listener(move |this, _, _, cx| {
                let state = &mut this.unpack.swaps;
                state.waiting = Some(name.clone());
                state.send(Job::Choose(Some(replace.clone())), cx)
            }));
        let mut tiles = row().gap_2().flex_wrap().items_start();
        for (i, group) in choices.groups.iter().enumerate() {
            let target = &group[0];
            let picked = choices.selected.contains(&i);
            tiles = tiles.child(
                column()
                    .id(("texture-tile", i))
                    .p_1()
                    .gap_1()
                    .w(dp(TILE.0 + 10.))
                    .rounded_md()
                    .border_1()
                    .border_color(if picked { ACCENT.rgb() } else { BORDER.rgb() })
                    .cursor_pointer()
                    .hover(|s| s.bg(HOVER.rgb()))
                    .tooltip({
                        let text = format!("{}\n{}", target.name, target.file);
                        move |window, cx| Tooltip::new(text.clone()).build(window, cx)
                    })
                    .child(state.picture(&target.content, TILE))
                    .child(
                        label(target.name.clone())
                            .text_size(dp(12.))
                            .truncate()
                            .when(picked, |l| l.text_color(ACCENT.rgb())),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if let Some(choices) = &mut this.unpack.swaps.choices {
                            choices.select(i, event.modifiers().secondary(cx));
                            cx.notify();
                        }
                    })),
            );
        }
        let mut pages = row().gap_2();
        let previous =
            (choices.offset > 0).then(|| ("Previous", choices.offset.saturating_sub(PAGE)));
        let next = choices.more.then_some(("More", choices.offset + PAGE));
        for (title, offset) in previous.into_iter().chain(next) {
            pages = pages.child(Button::new(title).small().ghost().label(title).on_click(
                cx.listener(move |this, _, _, cx| {
                    let state = &mut this.unpack.swaps;
                    let query = (state.search.as_ref())
                        .map(|input| input.read(cx).value().to_string())
                        .unwrap_or_default();
                    state.send(Job::Search(query, offset), cx);
                }),
            ));
        }
        let none = choices.groups.is_empty();
        let mut search = Some(
            row()
                .w(dp(SEARCH_WIDTH))
                .flex_shrink_1()
                .min_w(dp(140.))
                .children(state.search.as_ref().map(|input| {
                    Input::new(input)
                        .prefix(icon("search").text_color(MUTED.rgb()))
                        .cleanable(true)
                })),
        );
        Shown {
            title: file_name(&choices.picture),
            // Beside the title there's only room for the button.
            middle: search.take_if(|_| !small).unwrap_or_else(row),
            end: row().child(main),
            body: column()
                .gap_4()
                .child(self.texture_pair(
                    first.map(|t| t.content.as_str()),
                    &super::picture_key(&choices.picture),
                    first.map(|t| facts(t, count)),
                    small,
                ))
                .children(search)
                .when(none, |d| d.child(muted("No matching textures")))
                .child(tiles)
                .child(pages),
        }
    }

    fn texture_result(&self, item: &Replacement, small: bool, cx: &Context<Self>) -> Shown {
        let state = &self.unpack.swaps;
        let undo = Button::new("texture-undo")
            .ghost()
            .label("Undo")
            .on_click(cx.listener(|this, _, _, cx| this.unpack.swaps.send(Job::Undo, cx)));
        let first = item.targets.first();
        Shown {
            title: item.name.clone(),
            middle: row(),
            end: row()
                .gap_2()
                .when(state.undo && !state.busy, |line| line.child(undo))
                .child(self.texture_start(cx)),
            body: self.texture_pair(
                first.map(|t| t.content.as_str()),
                &item.picture,
                first.map(|t| facts(t, item.file_count())),
                small,
            ),
        }
    }

    /// Start with the textures, or export them for a game that can't load them.
    fn texture_start(&self, cx: &Context<Self>) -> Button {
        let state = &self.unpack.swaps;
        let game = state.game.unwrap_or(self.game_launch.selected);
        let ready = state.library.active() && !state.busy;
        let (title, action, ready) = if mods::support(game) == mods::Support::Full {
            let start = game_launch::LaunchAction::Start {
                game,
                ignore_missing: false,
            };
            let ready = ready && self.can_launch(game);
            ("Start game", Action::Launch(start), ready)
        } else {
            let export = Action::Unpack(UnpackAction::ExportTextures);
            ("Export as mod folder", export, ready)
        };
        self.button("texture-start", title, action, ready, cx)
            .primary()
    }

    /// The game's picture and the one that takes its place.
    fn texture_pair(
        &self,
        from: Option<&str>,
        to: &str,
        facts: Option<String>,
        small: bool,
    ) -> Div {
        let state = &self.unpack.swaps;
        let large = |id: &str| {
            let (w, h) = LARGE;
            let h = if small { h / 2. } else { h };
            let picture = state.picture(id, LARGE);
            picture.w_auto().flex_1().max_w(dp(w)).h(dp(h))
        };
        column()
            .gap_2()
            .child(
                row()
                    .gap_3()
                    .child(large(from.unwrap_or_default()))
                    .child(icon("chevron").size(dp(16.)).text_color(MUTED.rgb()))
                    .child(large(to)),
            )
            .children(facts.map(|facts| muted(facts).truncate()))
    }

    fn texture_list(&self, small: bool, cx: &Context<Self>) -> Shown {
        let state = &self.unpack.swaps;
        let items = &state.library.items;
        let mut list = column().gap_2();
        if items.is_empty() && state.mods.textures.is_empty() && !state.looking {
            list = list.child(muted("No replaced textures"));
        }
        for (i, item) in items.iter().enumerate() {
            list = list.child(self.texture_row(i, item, small, cx));
        }
        for of in 0..state.mods.names.len() {
            list = list.children(self.textures_of_mod(of, small, cx));
        }
        let item = |text: &str, action| Choice::new(text, Action::Unpack(action));
        let choices = vec![
            item("Replace textures…", UnpackAction::ReplaceTexture),
            item("Export as mod folder…", UnpackAction::ExportTextures)
                .disabled(state.busy || !items.iter().any(|r| r.enabled)),
        ];
        let more = Button::new("textures-more")
            .ghost()
            .icon(icon("more"))
            .accessibility_label("More");
        let main = if items.is_empty() {
            let pick = Action::Unpack(UnpackAction::ReplaceTexture);
            self.button("textures-add", "Replace textures…", pick, true, cx)
                .primary()
        } else {
            self.texture_start(cx)
        };
        Shown {
            title: "My textures".into(),
            middle: row(),
            end: row()
                .gap_2()
                .when(!items.is_empty(), |line| {
                    line.child(Self::menu_with(more, Anchor::TopRight, choices, cx))
                })
                .child(main),
            body: list,
        }
    }

    /// What a mod replaces, under its name.
    fn textures_of_mod(&self, of: usize, small: bool, cx: &Context<Self>) -> Option<Div> {
        let state = &self.unpack.swaps;
        let count = super::of_mod(&state.mods, of).count();
        if count == 0 {
            return None;
        }
        let shown = state.unfolded.contains(&of);
        let heading = row()
            .id(("textures-of-mod", of))
            .gap_2()
            .py_1()
            .cursor_pointer()
            .rounded_md()
            .hover(|row| row.bg(HOVER.rgb()))
            .child(icon(if shown { "expand" } else { "chevron" }).size(dp(16.)))
            .child(label(state.mods.names[of].clone()).truncate())
            .child(muted(count.to_string()).text_size(dp(12.)))
            .on_click(cx.listener(move |this, _, _, cx| {
                let unfolded = &mut this.unpack.swaps.unfolded;
                if !unfolded.remove(&of) {
                    unfolded.insert(of);
                }
                cx.notify();
            }));
        let mut group = column().gap_2().child(heading);
        if shown {
            for (i, texture) in super::of_mod(&state.mods, of).enumerate() {
                group = group.child(self.modded_row((of, i), texture, small, cx));
            }
        }
        Some(group)
    }

    fn modded_row(
        &self,
        (of, i): (usize, usize),
        texture: &Modded,
        small: bool,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.unpack.swaps;
        let after = &texture.after[0];
        let before = texture.before.as_ref().map_or("", |t| &t.content);
        let edit = texture.clone();
        row()
            .gap_3()
            .py_1()
            .when(!small, |line| {
                line.child(state.picture(before, TILE))
                    .child(icon("chevron").size(dp(12.)).text_color(MUTED.rgb()))
            })
            .child(state.picture(&after.content, TILE))
            .child(described(
                after.name.clone(),
                facts(after, super::file_count(&texture.after)),
            ))
            .child(
                Button::new(SharedString::from(format!("modded-edit-{of}-{i}")))
                    .small()
                    .ghost()
                    .icon(icon("edit"))
                    .tooltip("Edit")
                    .accessibility_label("Edit")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.unpack.swaps.send(Job::EditModded(edit.clone()), cx)
                    })),
            )
    }

    fn texture_row(&self, i: usize, item: &Replacement, small: bool, cx: &Context<Self>) -> Div {
        let state = &self.unpack.swaps;
        let Some(first) = item.targets.first() else {
            return row();
        };
        let (toggle, remove, edit) = (item.id.clone(), item.id.clone(), item.clone());
        row()
            .gap_3()
            .py_1()
            .when(!small, |line| {
                line.child(state.picture(&first.content, TILE))
                    .child(icon("chevron").size(dp(12.)).text_color(MUTED.rgb()))
            })
            .child(state.picture(&item.picture, TILE))
            .child(described(
                item.name.clone(),
                facts(first, item.file_count()),
            ))
            .child(
                Switch::new(("texture-toggle", i))
                    .small()
                    .checked(item.enabled)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let change = Change::Toggle(toggle.clone());
                        this.unpack.swaps.send(Job::Change(change), cx)
                    })),
            )
            .child(
                Button::new(("texture-edit", i))
                    .small()
                    .ghost()
                    .icon(icon("edit"))
                    .tooltip("Edit")
                    .accessibility_label("Edit")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.unpack.swaps.send(Job::Edit(edit.clone()), cx)
                    })),
            )
            .child(
                Button::new(("texture-remove", i))
                    .small()
                    .ghost()
                    .icon(icon("delete"))
                    .tooltip("Remove")
                    .accessibility_label("Remove")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let change = Change::Remove(remove.clone());
                        this.unpack.swaps.send(Job::Change(change), cx)
                    })),
            )
    }
}

impl Swaps {
    fn picture(&self, id: &str, (w, h): (f32, f32)) -> Div {
        div()
            .relative()
            .w(dp(w))
            .h(dp(h))
            .flex_shrink_0()
            .overflow_hidden()
            .bg(SURFACE.rgb())
            .rounded_md()
            .when_some(self.images.get(id), |d, image| {
                d.child(
                    img(image.clone())
                        .absolute()
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                )
            })
    }
}

fn described(name: String, facts: String) -> Div {
    column()
        .flex_1()
        .min_w_0()
        .child(label(name).truncate())
        .child(muted(facts).text_size(dp(12.)).truncate())
}

fn facts(target: &Target, count: usize) -> String {
    let (w, h, file) = (target.width, target.height, &target.file);
    format!("{} · {w}×{h} · {file}", files(count))
}
