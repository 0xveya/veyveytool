//! The settings page itself: the list of pages, and what a search finds in all
//! of them.
use super::*;
use widgets::Named;

const PAGE_WIDTH: f32 = 760.;
const NAV_WIDTH: f32 = 190.;

/// How wide the settings are when there's this much room beside the sidebar.
pub(in crate::app) fn settings_width(room: f32) -> f32 {
    let list = if room > PAGE_WIDTH { NAV_WIDTH } else { 0. };
    (room - list - 48.).min(PAGE_WIDTH)
}

/// Whether a name has every word of `query` in it or in what it's part of.
fn containing(query: &str) -> impl FnMut(&str, &str) -> bool + use<> {
    let words: Vec<_> = (query.split_whitespace()).map(str::to_lowercase).collect();
    move |within, name| {
        let text = format!("{within} {name}").to_lowercase();
        words.iter().all(|word| text.contains(word))
    }
}

/// What matches in the pages: the words as typed, or names close to them if
/// they're nowhere.
fn found(
    pages: Vec<(SettingsPage, Vec<SettingsSection>)>,
    query: &str,
) -> Vec<(SettingsPage, Vec<SettingsSection>)> {
    fn only(
        pages: Vec<(SettingsPage, Vec<SettingsSection>)>,
        matches: &mut impl FnMut(&str, &str) -> bool,
    ) -> Vec<(SettingsPage, Vec<SettingsSection>)> {
        (pages.into_iter())
            .map(|(page, sections)| {
                let sections = (sections.into_iter())
                    .filter_map(|section| section.matching(page.label(), matches))
                    .collect::<Vec<_>>();
                (page, sections)
            })
            .filter(|(_, sections)| !sections.is_empty())
            .collect()
    }
    let mut exact = containing(query);
    let has = (pages.iter())
        .any(|(page, sections)| (sections.iter()).any(|s| s.has(page.label(), &mut exact)));
    if has {
        only(pages, &mut exact)
    } else {
        let mut is_close = veyveytool_core::search::label_filter(query);
        only(pages, &mut |_: &str, name: &str| is_close(name))
    }
}

impl Desktop {
    fn settings_sections(
        &mut self,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<SettingsSection> {
        match page {
            SettingsPage::General => {
                #[cfg(feature = "inspector")]
                self.ensure_labels(cx);
                vec![
                    self.home_settings(cx),
                    #[cfg(feature = "inspector")]
                    self.fight_settings(cx),
                    self.notes_settings(cx),
                    self.setup_settings(cx),
                ]
            }
            SettingsPage::Appearance => vec![
                self.themes_view(cx),
                self.theme_colors_view(window, cx),
                self.size_settings(window, cx),
            ],
            SettingsPage::Controls => self.looks_settings(window, cx),
            SettingsPage::Saves => self.saves_settings(cx),
            SettingsPage::SaveKeys => vec![self.save_keys_settings(cx)],
            SettingsPage::Hits => self.hits_settings(cx),
            SettingsPage::Panel => self.panel_settings(cx),
            SettingsPage::Games => vec![
                #[cfg(feature = "inspector")]
                self.game_folders_view(cx),
                self.startup_spawn_view(cx),
                self.ds1_shortcuts_view(window, cx),
            ],
            SettingsPage::Hotkeys => vec![self.hotkeys_view(window, cx)],
            SettingsPage::Shortcuts => self.shortcuts_view(),
            SettingsPage::Updates => vec![self.updates_view(window, cx)],
        }
    }

    /// Every setting with the page it's on.
    pub(in crate::app) fn named_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(SettingsPage, Named)> {
        (SettingsPage::ALL.into_iter())
            .flat_map(|page| {
                let sections = self.settings_sections(page, window, cx);
                let names = sections.iter().flat_map(SettingsSection::names);
                names.map(|name| (page, name)).collect::<Vec<_>>()
            })
            .collect()
    }

    pub(in crate::app) fn settings_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = self.settings.page;
        let is_searched = self.settings.is_searched();
        let key = if is_searched {
            "settings-search".to_owned()
        } else {
            format!("settings-{page:?}")
        };
        let scroll = self.ui.scrolls.entry(key).or_default().clone();
        let content = if is_searched {
            self.found_settings(window, cx)
        } else {
            self.settings_page(page, &scroll, window, cx)
        };
        let room = scale::units(window.viewport_size().width) - self.sidebar_width(window);
        let beside = room > PAGE_WIDTH;
        let search = self
            .input(
                self.context(),
                Field::Settings,
                self.settings.query.clone(),
                "Search",
                window,
                cx,
            )
            .small()
            .prefix(icon("search").size(dp(16.)).text_color(MUTED.rgb()))
            .cleanable(true);
        let nav = SettingsPage::ALL.map(|other| {
            let is_open = other == page && !is_searched;
            let updates = other == SettingsPage::Updates && self.updates.available();
            Button::new(SharedString::from(format!("settings-page-{other:?}")))
                .ghost()
                .selected(is_open)
                .when(beside, |button| button.w_full())
                .accessibility_label(other.label())
                .child(
                    row()
                        .w_full()
                        .gap_3()
                        .when(is_open, |line| line.text_color(ACCENT.rgb()))
                        .child(icon(other.icon()))
                        .child(label(other.label()))
                        .when(updates, |line| {
                            line.child(div().flex_1())
                                .child(div().size(dp(7.)).rounded_full().bg(ACCENT.rgb()))
                        }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::SettingsPage(other), window, cx)
                }))
        });
        let nav = if beside {
            column()
                .w(dp(NAV_WIDTH))
                .flex_shrink_0()
                .gap_1()
                .p_3()
                .border_r_1()
                .border_color(BORDER.rgb())
                .child(div().w_full().pb_2().child(search))
                .children(nav)
        } else {
            row()
                .flex_shrink_0()
                .flex_wrap()
                .gap_1()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(BORDER.rgb())
                .child(div().w(dp(NAV_WIDTH - 24.)).child(search))
                .children(nav)
        };
        column()
            .flex_1()
            .child(page_header().child(page_title("Settings")))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(!beside, |line| line.flex_col())
                    .child(nav)
                    .child(
                        div()
                            .id("settings-page")
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .vertical_scrollbar(&scroll)
                            .child(
                                column().items_center().px_6().py_6().child(
                                    column()
                                        .w_full()
                                        .max_w(dp(PAGE_WIDTH))
                                        .gap_8()
                                        .children(content),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn settings_page(
        &mut self,
        page: SettingsPage,
        scroll: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut target = self.settings.target.take();
        (self.settings_sections(page, window, cx).into_iter())
            .map(|section| {
                let is_target = target.as_ref().is_some_and(|name| section.is_called(name));
                let view = section.view();
                if !is_target {
                    return view.into_any_element();
                }
                target = None;
                view.on_prepaint(Self::scroll_to(scroll.clone(), cx))
                    .into_any_element()
            })
            .collect()
    }

    /// What the search finds, under the page it's from.
    fn found_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let pages = SettingsPage::ALL.map(|page| (page, self.settings_sections(page, window, cx)));
        let found = found(pages.into(), &self.settings.query);
        if found.is_empty() {
            return vec![muted("No matches").into_any_element()];
        }
        (found.into_iter())
            .map(|(page, sections)| {
                let open = Button::new("open")
                    .small()
                    .ghost()
                    .px_1()
                    .accessibility_label(format!("Open {}", page.label()))
                    .child(
                        row()
                            .gap_2()
                            .text_color(ACCENT.rgb())
                            .child(icon(page.icon()).size(dp(16.)))
                            .child(label(page.label())),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(Action::SettingsPage(page), window, cx)
                    }));
                // The same hotkeys are on more than one page.
                column()
                    .id(SharedString::from(format!("found-{page:?}")))
                    .gap_4()
                    .child(row().child(open))
                    .children(sections.into_iter().map(SettingsSection::view))
                    .into_any_element()
            })
            .collect()
    }

    /// Brings what it's on to the top.
    fn scroll_to(
        scroll: ScrollHandle,
        cx: &Context<Self>,
    ) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
        let desktop = cx.weak_entity();
        move |bounds, _, cx| {
            let offset = scroll.offset();
            let y = offset.y + scroll.bounds().origin.y - bounds.origin.y;
            scroll.set_offset(point(px(0.), y.min(px(0.))));
            let _ = desktop.update(cx, |_, cx| cx.notify());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SettingsPage, SettingsSection, found};

    fn found_names(query: &str) -> Vec<String> {
        let section = |title: &'static str, names: &[&'static str]| {
            (names.iter()).fold(SettingsSection::new(title), |section, name| {
                section.named(*name, gpui_kit::Empty)
            })
        };
        let pages = vec![
            (
                SettingsPage::General,
                vec![section("Notes", &["Vim's keys", "Your own keys"])],
            ),
            (
                SettingsPage::Appearance,
                vec![
                    section("Colors", &["Accent", "Attacks"]),
                    section("App", &["Size"]),
                ],
            ),
        ];
        (found(pages, query).iter())
            .flat_map(|(page, sections)| {
                let names = sections.iter().flat_map(SettingsSection::names);
                names.map(|named| format!("{} / {}", page.label(), named.name))
            })
            .collect()
    }

    #[test]
    fn words_are_found_on_every_page_in_any_order() {
        assert_eq!(found_names("KEYS vim"), ["General / Vim's keys"]);
        assert_eq!(found_names("colors att"), ["Appearance / Attacks"]);
        assert_eq!(
            found_names("a"),
            [
                "General / Vim's keys",
                "General / Your own keys",
                "Appearance / Accent",
                "Appearance / Attacks",
                "Appearance / Size"
            ]
        );
    }

    #[test]
    fn something_close_is_found_if_nothing_has_the_words() {
        assert_eq!(found_names("atcks"), ["Appearance / Attacks"]);
        assert!(found_names("xyzzy").is_empty());
    }
}
