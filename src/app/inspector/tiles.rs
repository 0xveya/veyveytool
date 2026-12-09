//! Compact act previews shared by the tree, follow-ups and act picker.
use super::*;
use gpui::component::menu::ContextMenuExt as _;

pub(super) const SIZE: f32 = 112.;

pub(super) struct Tile {
    pub id: String,
    pub label: String,
    pub probability: Option<String>,
    pub chain: Vec<u64>,
    pub ambiguous: bool,
    pub play: Option<InspectorAction>,
    pub selected: bool,
    pub follows: bool,
    pub select: InspectorAction,
    pub name: Option<(String, u32)>,
    pub scale: f32,
}

impl Desktop {
    pub(super) fn act_tile(
        &self,
        title: Title,
        data: &EnemyData,
        tile: Tile,
        cx: &Context<Self>,
    ) -> AnyElement {
        let scale = tile.scale;
        let animation = tile.chain.first().copied();
        let tooltip = animation
            .map(|animation| {
                format!(
                    "{} · a{animation}",
                    self.attack_label(self.context().game, data, animation)
                )
            })
            .unwrap_or_default();
        let tooltip = match &tile.name {
            Some((key, act)) => format!(
                "{}\n{tooltip}",
                self.act_name(self.context().game, key, *act)
                    .unwrap_or(&tile.label)
            ),
            None => tooltip,
        };
        let select = tile.select;
        let choose = tile
            .ambiguous
            .then(|| {
                tile.name
                    .as_ref()
                    .map(|(_, act)| InspectorAction::ChooseGif(*act))
            })
            .flatten();
        let play = tile.chain.clone();
        let play_action = tile
            .play
            .unwrap_or_else(|| InspectorAction::PlaySequence(play.clone()));
        let menu_chain = tile.chain;
        let desktop = cx.entity();
        let name = tile.name;
        div()
            .id(SharedString::from(tile.id.clone()))
            .group("act-tile")
            .relative()
            .flex_shrink_0()
            .size(px(SIZE * scale))
            .rounded(px(5. * scale))
            .overflow_hidden()
            .bg(rgb(SURFACE))
            .border(px(if tile.selected || tile.follows {
                2. * scale
            } else {
                scale
            }))
            .border_color(rgb(if tile.selected {
                self.appearance.accent()
            } else if tile.follows {
                YES
            } else {
                DIVIDER
            }))
            .cursor_pointer()
            .tooltip(move |window, cx| {
                gpui::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.inspector_action(select.clone(), window, cx)
            }))
            .children({
                #[cfg(feature = "viewer3d")]
                {
                    Some(
                        self.act_thumbnail(title, data, animation, false)
                            .size_full(),
                    )
                }
                #[cfg(not(feature = "viewer3d"))]
                {
                    let _ = title;
                    None::<Div>
                }
            })
            .child(
                row()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .h(px(23. * scale))
                    .px(px(5. * scale))
                    .items_center()
                    .justify_between()
                    .bg(rgba(0x000000d9))
                    .text_size(px(11. * scale))
                    .text_color(rgb(TEXT))
                    .child(div().truncate().child(tile.label))
                    .children(
                        tile.probability
                            .map(|p| div().flex_shrink_0().text_color(rgb(ATTACK)).child(p)),
                    ),
            )
            .when(!play.is_empty(), |d| {
                d.child(
                    self.chip(
                        format!("{}-play", tile.id),
                        "▶",
                        InspectorAction::PlaySequence(play),
                        false,
                        cx,
                    )
                    .xsmall()
                    .absolute()
                    .left(px(39. * scale))
                    .top(px(36. * scale))
                    .size(px(32. * scale))
                    .text_size(px(15. * scale))
                    .opacity(0.)
                    .group_hover("act-tile", |s| s.opacity(1.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.inspector_action(play_action.clone(), window, cx);
                        cx.stop_propagation();
                    })),
                )
            })
            .context_menu(move |mut menu, _, _| {
                #[cfg(feature = "viewer3d")]
                if !menu_chain.is_empty() {
                    menu = menu.item(Self::menu_action(
                        &desktop,
                        if choose.is_some() {
                            "Copy GIF · choose an outcome…"
                        } else {
                            "Copy GIF"
                        },
                        Action::Inspector(
                            choose
                                .clone()
                                .unwrap_or_else(|| InspectorAction::CopyGif(menu_chain.clone())),
                        ),
                    ));
                }
                #[cfg(not(feature = "viewer3d"))]
                let _ = &menu_chain;
                if let Some((key, act)) = &name {
                    menu = menu.item(Self::menu_action(
                        &desktop,
                        "Name…",
                        Action::EditAct(key.clone(), *act),
                    ));
                }
                menu
            })
            .into_any_element()
    }
}
