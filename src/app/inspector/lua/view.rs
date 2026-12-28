//! The scrolling code list, its selection, copying and symbol menus.
use super::super::decisions::Half;
use super::super::*;
use super::meaning::{Meaning, Spot, Tip};
use super::{CachedRow, Document, build_document};
use gpui::ListHorizontalSizingBehavior;
use gpui::component::ActiveTheme as _;
use gpui::component::menu::PopupMenu;
use gpui::component::scroll::ScrollbarAxis;
use std::ops::Range;
use veyveytool_inspector::fight::chart::Chart;

/// Fixed visual height of one source line inside the virtualized list.
const CODE_LINE_HEIGHT: f32 = 20.;

/// Everything the list needs to render its visible rows.
struct CodeRows {
    document: Document,
    title: Title,
    data: Arc<EnemyData>,
    script: usize,
    /// What the lines do, unless the script is a state machine.
    chart: Option<Arc<Chart>>,
    /// The key of the script for [`Desktop::link_block`].
    source: String,
    /// The function and the instructions that are lit up.
    lit: Option<(usize, Range<usize>)>,
    desktop: Entity<Desktop>,
    font: SharedString,
    font_size: Pixels,
    gutter: Pixels,
    accent: u32,
}

/// Room for the line numbers, at least three digits wide.
fn gutter_width(lines: usize) -> f32 {
    let digits = lines.max(1).ilog10() as usize + 1;
    (digits.max(3) as f32) * 8.5 + 16.
}

fn overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

impl CodeRows {
    /// The block of the chart that a line is from.
    fn block(&self, index: usize) -> Option<(usize, usize)> {
        let line = self.document.lines.get(index)?;
        let page = self.chart.as_ref()?.pages.get(line.function)?;
        let mut blocks = page.blocks.iter();
        let (id, _) = blocks.find(|(_, block)| overlap(&line.code, &(block.start..block.end)))?;
        Some((line.function, *id))
    }

    fn row(&self, index: usize, selected: bool) -> AnyElement {
        let cached = self.document.cached_row(
            index,
            ScriptRef {
                title: self.title,
                data: &self.data,
                index: self.script,
            },
        );
        let left = self.document.clone();
        let right = self.document.clone();
        let menu = self.document.clone();
        let click_desktop = self.desktop.clone();
        let menu_desktop = self.desktop.clone();
        let accent = self.accent;
        let block = self.block(index);
        let source = self.source.clone();
        let is_lit = self.document.lines.get(index).is_some_and(|line| {
            let lit = self.lit.as_ref();
            lit.is_some_and(|(page, code)| *page == line.function && overlap(code, &line.code))
        });
        div()
            .id(("lua-row", index))
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(dp(CODE_LINE_HEIGHT))
            .font_family(self.font.clone())
            .text_size(self.font_size)
            .line_height(dp(CODE_LINE_HEIGHT))
            .when(is_lit, |d| d.bg(rgba((accent << 8) | 0x1c)))
            .when(selected, |d| d.bg(rgba((accent << 8) | 0x2a)))
            .hover(|d| d.bg(HOVER.rgb()))
            .on_mouse_down(MouseButton::Left, move |e, window, cx| {
                window.focus(&left.focus, cx);
                left.select(index, e.modifiers.shift);
                left.activate_hovered_symbol();
                click_desktop.update(cx, |desktop, cx| match block {
                    Some(block) => desktop.link_block(source.clone(), block, Half::Chart, cx),
                    None => cx.notify(),
                });
            })
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                window.focus(&right.focus, cx);
                right.activate_hovered_symbol();
            })
            .context_menu(move |popup, _, _| code_menu(popup, &menu, index, &menu_desktop))
            .child(
                div()
                    .w(self.gutter)
                    .flex_shrink_0()
                    .pr_3()
                    .text_right()
                    .text_color(MUTED.rgb())
                    .child(format!("{}", index + 1)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .pr_4()
                    .whitespace_nowrap()
                    .text_color(TEXT.rgb())
                    .child(self.code(index, cached)),
            )
            .into_any_element()
    }

    /// One line's text; its symbols show their raw name on hover.
    fn code(&self, index: usize, row: CachedRow) -> AnyElement {
        if row.text.is_empty() {
            return div().into_any_element();
        }
        let hovered = self.document.hovered_symbol.clone();
        let hover_symbols = row.symbols.clone();
        let symbols = row.symbols;
        let (title, data, desktop) = (self.title, self.data.clone(), self.desktop.clone());
        let chart = self.chart.clone();
        let document = self.document.clone();
        let line = row.text.clone();
        InteractiveText::new(
            ("lua-code", index),
            StyledText::new(row.text).with_highlights(row.highlights),
        )
        .on_hover(move |offset, _, _, _| {
            *hovered.borrow_mut() = offset.and_then(|offset| {
                hover_symbols
                    .iter()
                    .find(|s| s.span.contains(&offset))
                    .map(|s| s.key.clone())
            });
        })
        .tooltip(move |offset, window, cx| {
            let source = document.lines.get(index)?;
            let page = (chart.as_ref()).and_then(|chart| chart.pages.get(source.function));
            let spot = Spot {
                line: &line,
                offset,
                mark: (document.mark_at(index, offset, &symbols)).map(|mark| &mark.kind),
                code: &source.code,
            };
            let meaning = Meaning::of(&spot, page, chart.as_deref(), &data);
            if let Some(meaning) = meaning {
                return Some(Tip::show(meaning, title, &data, &desktop, cx));
            }
            let symbol = symbols.iter().find(|s| s.span.contains(&offset))?;
            Some(crate::app::widgets::tip(
                format!("{:?} · {}", symbol.key.kind, symbol.key.raw),
                window,
                cx,
            ))
        })
        .into_any_element()
    }
}

fn code_menu(
    menu: PopupMenu,
    document: &Document,
    index: usize,
    desktop: &Entity<Desktop>,
) -> PopupMenu {
    let symbol = document.pointed_symbol();
    let (copy, line, all) = (document.clone(), document.clone(), document.clone());
    let (copy_desktop, line_desktop, all_desktop) =
        (desktop.clone(), desktop.clone(), desktop.clone());
    let menu = menu
        .item(PopupMenuItem::new("Copy").on_click(move |_, _, cx| {
            let text = copy.selected_text();
            copy_text(text, "Copied Lua", &copy_desktop, cx);
        }))
        .item(PopupMenuItem::new("Copy line").on_click(move |_, _, cx| {
            let text = line.line_text(index).to_owned();
            copy_text(text, "Copied line", &line_desktop, cx);
        }))
        .item(PopupMenuItem::new("Select all").on_click(move |_, _, cx| {
            if all.select_all() {
                all_desktop.update(cx, |_, cx| cx.notify());
            }
        }))
        .separator();
    let Some(key) = symbol else {
        return menu
            .item(PopupMenuItem::new("Rename").disabled(true))
            .item(PopupMenuItem::new("Reset name").disabled(true));
    };
    menu.item(Desktop::menu_action(
        desktop,
        "Rename",
        Action::Inspector(InspectorAction::Label(labels::Edit::Rename(key.clone()))),
    ))
    .item(Desktop::menu_action(
        desktop,
        "Reset name",
        Action::Inspector(InspectorAction::Label(labels::Edit::Reset(key))),
    ))
}

fn copy_text(text: String, status: &str, desktop: &Entity<Desktop>, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    desktop.update(cx, |this, cx| {
        this.set_status(status.into(), false);
        cx.notify();
    });
}

impl Desktop {
    /// The source of one function, or of the whole script without one.
    pub(in crate::app::inspector) fn lua_view(
        &mut self,
        source: ScriptRef<'_>,
        function: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = self.inspector.document_key(source, function);
        let chart = (!source.is_state_machine()).then(|| self.chart_of(source));
        let inspector = &mut self.inspector;
        let document = inspector
            .lua
            .entry(key.clone())
            .or_insert_with(|| build_document(source, function, &inspector.labels.book, cx))
            .clone();
        let line_count = document.lines.len();
        let linked = self.linked_block(source, Half::Lua);
        let lit = linked.and_then(|((page, block), _)| {
            let block = chart.as_ref()?.pages.get(page)?.blocks.get(&block)?;
            Some((page, block.start..block.end))
        });
        if let (Some((_, true)), Some((page, code))) = (linked, &lit) {
            let mut lines = document.lines.iter();
            let first = lines.position(|l| l.function == *page && overlap(&l.code, code));
            if let Some(first) = first {
                document
                    .scroll
                    .scroll_to_item(first, ScrollStrategy::Center);
            }
        }
        let rows = CodeRows {
            title: source.title,
            data: source.data.clone(),
            script: source.index,
            chart,
            source: self.inspector.source_key(source),
            lit,
            desktop: cx.entity(),
            font: cx.theme().mono_font_family.clone(),
            font_size: cx.theme().mono_font_size,
            gutter: dp(gutter_width(line_count)),
            accent: ACCENT.get(),
            document: document.clone(),
        };
        let list = uniform_list(
            SharedString::from(format!("lua-lines-{key}")),
            line_count,
            cx.processor(
                move |_, range: Range<usize>, _: &mut Window, _: &mut Context<Self>| {
                    let selected = rows.document.selected_range();
                    range
                        .map(|index| {
                            rows.row(
                                index,
                                selected.is_some_and(|(lo, hi)| index >= lo && index <= hi),
                            )
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&document.scroll)
        .with_width_from_item(Some(document.longest))
        .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
        .size_full();
        let keys = document.clone();
        let rename = document.clone();
        let reset = document.clone();
        column()
            .size_full()
            .child(
                div()
                    .id("lua-document")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .track_focus(&document.focus)
                    .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                        let cmd = e.keystroke.modifiers.control || e.keystroke.modifiers.platform;
                        if cmd && e.keystroke.key.eq_ignore_ascii_case("c") {
                            cx.write_to_clipboard(ClipboardItem::new_string(keys.selected_text()));
                            this.set_status("Copied Lua".into(), false);
                            cx.stop_propagation();
                        } else if cmd && e.keystroke.key.eq_ignore_ascii_case("a") {
                            if keys.select_all() {
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }
                    }))
                    .on_action(
                        cx.listener(move |this, _: &labels::RenameSelected, window, cx| {
                            if let Some(key) = rename.chosen_symbol() {
                                this.label_edit(labels::Edit::Rename(key), window, cx);
                            }
                        }),
                    )
                    .on_action(
                        cx.listener(move |this, _: &labels::ResetSelected, window, cx| {
                            if let Some(key) = reset.chosen_symbol() {
                                this.label_edit(labels::Edit::Reset(key), window, cx);
                            }
                        }),
                    )
                    .child(list)
                    .scrollbar(&document.scroll, ScrollbarAxis::Both),
            )
            .into_any_element()
    }

    /// All of the script with what can be done with it.
    pub(in crate::app::inspector) fn whole_script(
        &mut self,
        source: ScriptRef<'_>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let text = self.lua_view(source, None, cx);
        column()
            .size_full()
            .child(self.script_tools(source, cx).px_2().py_1())
            .child(div().flex_1().min_h_0().child(text))
            .into_any_element()
    }

    /// Copying and saving all of the script, and its names.
    pub(in crate::app::inspector) fn script_tools(
        &self,
        source: ScriptRef<'_>,
        cx: &Context<Self>,
    ) -> Div {
        let key = self.inspector.document_key(source, None);
        let script = source.get();
        let battle = script.battle_id;
        let desktop = cx.entity();
        row()
            .flex_1()
            .gap_1()
            .child(
                self.chip(
                    "raw-lua-copy",
                    "Copy",
                    InspectorAction::CopyLua(key.clone(), false),
                    false,
                    cx,
                )
                .xsmall(),
            )
            .child(
                self.chip(
                    "raw-lua-save",
                    "Save .lua",
                    InspectorAction::SaveLua(key.clone(), battle, false),
                    false,
                    cx,
                )
                .xsmall()
                .tooltip("Save the reconstructed script to Downloads"),
            )
            .child(
                Button::new("lua-original")
                    .ghost()
                    .xsmall()
                    .label("Original")
                    .dropdown_caret(true)
                    .dropdown_menu(move |menu, _, _| {
                        menu.item(Self::menu_action(
                            &desktop,
                            "Copy original",
                            Action::Inspector(InspectorAction::CopyLua(key.clone(), true)),
                        ))
                        .item(Self::menu_action(
                            &desktop,
                            "Save original .lua",
                            Action::Inspector(InspectorAction::SaveLua(key.clone(), battle, true)),
                        ))
                    }),
            )
            .child(names_menu(source.title, cx))
            .child(div().flex_1())
            .child(muted(script.file.clone()).text_size(dp(11.)))
    }
}

/// The names given to what is in the scripts.
fn names_menu(title: Title, cx: &Context<Desktop>) -> impl IntoElement {
    let desktop = cx.entity();
    Button::new("symbol-names-menu")
        .ghost()
        .xsmall()
        .label("Names")
        .dropdown_caret(true)
        .dropdown_menu(move |menu, _, _| {
            menu.item(Desktop::menu_action(
                &desktop,
                "Export names",
                Action::Inspector(InspectorAction::Label(labels::Edit::Export)),
            ))
            .item(Desktop::menu_action(
                &desktop,
                "Import names",
                Action::Inspector(InspectorAction::Label(labels::Edit::Import)),
            ))
            .separator()
            .item(Desktop::menu_action(
                &desktop,
                "Import special effect names",
                effects::import(title),
            ))
        })
}
