//! Editing a page itself: every control on it can be taken, moved, hidden and
//! drawn in another way, and what isn't on it can be put there.
use super::{
    arrange::{GroupKey, REACH, distance},
    controls::{ShownGroup, ShownItem},
    *,
};
use std::{cell::RefCell, collections::HashMap, sync::Arc};
use veyveytool_core::{
    arrangement::Arrangement,
    controls::{self, Beside, Group, Known, PAGES, Placed},
    presets::Page,
};
use veyveytool_placing::{History, Item, Own, Placing};

mod drawer;
mod options;

/// Something in a group of the open page: the key of the group, and its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct Spot {
    group: Arc<str>,
    at: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum Edit {
    Undo,
    Redo,
    /// Changes a control, by its id on the page.
    Own(String, Own),
    /// Takes something off the page.
    Hide(Spot),
    NewGroup(ControlPane),
    /// Everything of a group goes into another one.
    Merge(Arc<str>, Arc<str>),
    /// Shows the groups it can go into.
    PickMerge,
    RemoveGroup(Arc<str>),
    /// A hotkey for a command, with this value.
    Hotkey(String, Option<String>),
}

/// What is being changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum Picked {
    Item(Spot),
    Group(Arc<str>),
}

/// Where what's dragged is from.
#[derive(Clone)]
enum From {
    Page(Spot),
    /// What wasn't on the page.
    Drawer(Item),
}

/// Something of a page being moved. The rest makes room as it goes.
struct ItemDrag {
    context: FeatureContext,
    beside: Beside,
    from: From,
    /// Where it is now, if it's on the page.
    at: Option<Spot>,
    name: SharedString,
    origin: Point<Pixels>,
    position: Point<Pixels>,
    /// From its corner to where it was taken.
    grab: Point<Pixels>,
    width: Pixels,
    is_active: bool,
    /// How the page was before, to go back to.
    before: Arrangement,
    /// Where the pointer was when it went somewhere else last, and what was
    /// drawn by then.
    turned: Option<(Point<Pixels>, u64)>,
}

/// The groups of a page as they were worked out last.
type Worked = HashMap<(FeatureContext, Beside, bool), (Arrangement, Rc<[Group]>)>;

/// What goes on while a page is edited.
#[derive(Default)]
pub(in crate::app) struct Editing {
    drag: Option<ItemDrag>,
    picked: Option<Picked>,
    /// What was let go of by the click that is going on.
    let_go: Option<Picked>,
    /// The groups that one can go into are shown.
    is_merging: bool,
    /// A name that's being typed.
    name: Option<String>,
    /// What the list of what isn't on the page is searched for.
    query: String,
    history: History<Page>,
    /// How the page was after the last change.
    last: Option<(FeatureContext, Page)>,
    /// The last change was typing.
    is_typing: bool,
    groups: RefCell<Worked>,
    focus: RefCell<HashMap<SharedString, FocusHandle>>,
    /// How often groups were drawn.
    drawn: Rc<Cell<u64>>,
    /// Where the list of what isn't on the page is.
    drawer: Rc<Cell<Bounds<Pixels>>>,
}

impl Editing {
    pub(in crate::app) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Whether something follows the pointer.
    pub(in crate::app) fn is_moving(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.is_active)
    }

    pub(super) fn can_step(&self) -> (bool, bool) {
        (self.history.can_undo(), self.history.can_redo())
    }

    pub(super) fn drawn(&self) -> Rc<Cell<u64>> {
        self.drawn.clone()
    }

    pub(super) fn is_picked_group(&self, key: &str) -> bool {
        matches!(&self.picked, Some(Picked::Group(group)) if **group == *key)
    }
}

/// Where something dropped at `position` goes: which of `groups`, and before
/// what of it that stays there. Each has its bounds and those of its items.
/// `dragged` is what's moved, if it's in one of them.
fn landing_place(
    position: Point<Pixels>,
    groups: &[(Bounds<Pixels>, Vec<Bounds<Pixels>>)],
    dragged: Option<(usize, usize)>,
    reach: f32,
) -> Option<(usize, usize)> {
    let near = |bounds: &Bounds<Pixels>| distance(position, *bounds);
    let (group, (bounds, items)) = (groups.iter().enumerate())
        .filter(|(_, (bounds, _))| near(bounds) <= reach)
        .min_by(|(_, (a, _)), (_, (b, _))| near(a).total_cmp(&near(b)))?;
    // One in the same line first, also if that ends far away.
    let near = |item: &Bounds<Pixels>| {
        let away = |at: Pixels, low, high| f32::from(low - at).max(f32::from(at - high)).max(0.);
        away(position.x, item.left(), item.right())
            + away(position.y, item.top(), item.bottom()) * 8.
    };
    let others = (items.iter().enumerate()).filter(|(at, _)| dragged != Some((group, *at)));
    let Some((at, item)) = others.min_by(|(_, a), (_, b)| near(a).total_cmp(&near(b))) else {
        return Some((group, 0));
    };
    // In a list it's above or below, and otherwise beside.
    let is_line = item.size.width > bounds.size.width * 0.6;
    let is_after = match () {
        () if position.y < item.top() => false,
        () if position.y > item.bottom() => true,
        () if is_line => position.y > item.center().y,
        () => position.x > item.center().x,
    };
    let is_below = dragged.is_some_and(|(from, place)| from == group && place < at);
    Some((group, at - usize::from(is_below) + usize::from(is_after)))
}

/// The id of a control on a page, or what stands for anything else there.
fn identity(context: FeatureContext, spot: &Spot, item: &controls::Shown) -> SharedString {
    match item {
        controls::Shown::Control(placed) => placed.known.id_on(context.section).to_owned().into(),
        _ => format!("{}#{}", spot.group, spot.at).into(),
    }
}

/// What to call something of a page.
fn name_of(item: &controls::Shown) -> SharedString {
    match item {
        controls::Shown::Control(placed) => placed.name.clone().into(),
        controls::Shown::Heading(text) if !text.is_empty() => text.clone().into(),
        controls::Shown::Heading(_) => "Heading".into(),
        controls::Shown::Space => "Space".into(),
    }
}

/// Puts what's dragged somewhere on a page that is as it was before.
fn put(
    (context, beside): (FeatureContext, Beside),
    before: &Arrangement,
    from: &From,
    to: Option<&Spot>,
) -> Arrangement {
    let mut page = before.clone();
    controls::edit(context, &mut page, beside, |placing, groups| {
        match (from, to) {
            (From::Page(spot), Some(to)) => {
                placing.move_item(groups, (&spot.group, spot.at), (&to.group, to.at))
            }
            (From::Page(spot), None) => remove(placing, groups, context, spot),
            (From::Drawer(Item::Control(id)), Some(to)) => {
                placing.put(groups, id, &to.group, to.at)
            }
            (From::Drawer(item), Some(to)) => {
                placing.insert(groups, item.clone(), &to.group, to.at)
            }
            (From::Drawer(_), None) => false,
        }
    });
    page
}

fn remove(
    placing: &mut Placing,
    groups: &[veyveytool_placing::Group],
    context: FeatureContext,
    spot: &Spot,
) -> bool {
    let group = groups.iter().find(|group| *group.key == *spot.group);
    let id = group.and_then(|group| group.items.get(spot.at)?.control());
    let known = id.and_then(|id| controls::find(context, id));
    let is_of_page = known.is_some_and(|known| known.section == context.section);
    placing.remove(groups, (&spot.group, spot.at), is_of_page)
}

impl Desktop {
    /// The groups of a page with what's in them. With `everything`, controls
    /// that were taken off it are where they were.
    pub(super) fn page_groups(
        &self,
        context: FeatureContext,
        beside: Beside,
        everything: bool,
    ) -> Rc<[Group]> {
        let page = self.panes.pages.get(context);
        let mut known = self.panes.edit.groups.borrow_mut();
        let key = (context, beside, everything);
        if let Some((was, groups)) = known.get(&key) {
            let is_same = page.map_or_else(|| *was == Arrangement::default(), |page| page == was);
            if is_same {
                return groups.clone();
            }
        }
        let page = page.cloned().unwrap_or_default();
        let mut shown = page.clone();
        if everything {
            shown.controls = page.controls.with_everything();
        }
        let groups: Rc<[Group]> = controls::groups(context, &shown, beside).into();
        known.insert(key, (page, groups.clone()));
        groups
    }

    /// Whether there are controls on a page that can be moved one by one.
    pub(in crate::app) fn has_drawer(&self, context: FeatureContext) -> bool {
        PAGES.contains(&context.section)
    }

    /// The open page and which of its panes are there.
    fn edited_page(&mut self) -> (FeatureContext, Beside) {
        let context = self.context();
        (context, self.panes_beside(context, Scope::Feature(context)))
    }

    /// The groups of the open page that are shown.
    fn edited_groups(&mut self) -> Rc<[Group]> {
        let (context, beside) = self.edited_page();
        self.page_groups(context, beside, false)
    }

    pub(super) fn start_editing(&mut self) {
        let context = self.context();
        let last = self.arranged_page(context).map(|page| (context, page));
        self.panes.edit = Editing {
            last,
            // Nothing else is known better than before.
            groups: std::mem::take(&mut self.panes.edit.groups),
            ..Editing::default()
        };
    }

    /// Makes what changed since the last time a step to go back.
    pub(in crate::app) fn remember_page(&mut self, is_typing: bool) {
        if !self.panes.arranging {
            return;
        }
        let context = self.context();
        let Some(page) = self.arranged_page(context) else {
            return;
        };
        let edit = &mut self.panes.edit;
        match edit.last.replace((context, page.clone())) {
            Some((of, was)) if of == context && was != page => {
                if !(is_typing && edit.is_typing) {
                    edit.history.push(was);
                }
                edit.is_typing = is_typing;
            }
            _ => {}
        }
    }

    fn step_page(&mut self, back: bool, cx: &mut Context<Self>) {
        let context = self.context();
        let Some(now) = self.arranged_page(context) else {
            return;
        };
        let edit = &mut self.panes.edit;
        let page = if back {
            edit.history.undo(now.clone())
        } else {
            edit.history.redo(now.clone())
        };
        let Some(page) = page else {
            return;
        };
        edit.picked = None;
        edit.is_typing = false;
        // A pane that is in its own window now can't come back this way.
        if !veyveytool_core::presets::same_panes(&page, &now) {
            edit.history = History::default();
            return cx.notify();
        }
        edit.last = Some((context, page.clone()));
        self.workspace.ensure(context).layout = Some(page.0);
        self.panes.pages.set(context, page.1);
        self.ui.measure += 1;
        self.store_layout(context, cx);
        self.save_now(super::super::saver::SaveTarget::Pages, cx);
        cx.notify();
    }

    /// Changes where the controls of the open page are, or what they are like.
    fn change_page<T>(
        &mut self,
        is_typing: bool,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Placing, &[veyveytool_placing::Group]) -> T,
    ) -> T {
        let (context, beside) = self.edited_page();
        let mut page = self.panes.pages.page(context);
        let result = controls::edit(context, &mut page, beside, change);
        self.panes.pages.set(context, page);
        self.ui.measure += 1;
        self.remember_page(is_typing);
        self.schedule_save(super::super::saver::SaveTarget::Pages, cx);
        cx.notify();
        result
    }

    pub(in crate::app) fn edit_page(
        &mut self,
        edit: Edit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match edit {
            Edit::Undo => self.step_page(true, cx),
            Edit::Redo => self.step_page(false, cx),
            Edit::Own(id, own) => {
                self.change_page(false, cx, |placing, _| placing.set_own(&id, own));
            }
            Edit::Hide(spot) => {
                self.panes.edit.picked = None;
                let context = self.context();
                self.change_page(false, cx, |placing, groups| {
                    remove(placing, groups, context, &spot)
                });
                self.focus_item(&spot, window, cx);
            }
            Edit::NewGroup(pane) => {
                let pane = controls::name_of_pane(pane);
                let key = self.change_page(false, cx, |placing, _| placing.add_group(pane, ""));
                self.pick(Picked::Group(key.into()), window, cx);
            }
            Edit::Merge(from, into) => {
                self.panes.edit.picked = None;
                let groups = self.edited_groups();
                // One of one's own is gone afterwards, another would stay empty.
                if groups
                    .iter()
                    .any(|group| group.key == from && !group.is_own)
                {
                    let context = self.context();
                    (self.panes.pages).edit(context, |page| page.show_group(&from, false));
                }
                self.change_page(false, cx, |placing, groups| {
                    placing.merge(groups, &from, &into)
                });
            }
            Edit::PickMerge => {
                self.panes.edit.is_merging = true;
                cx.notify();
            }
            Edit::Hotkey(command, value) => {
                let game = self.context().game;
                self.action(
                    Action::Go(Destination::Settings("Global hotkeys")),
                    window,
                    cx,
                );
                self.action(Action::NewHotkey(game, command, value), window, cx);
            }
            Edit::RemoveGroup(key) => {
                self.panes.edit.picked = None;
                self.change_page(false, cx, |placing, _| placing.remove_group(&key));
            }
        }
    }

    fn pick(&mut self, picked: Picked, window: &mut Window, cx: &mut Context<Self>) {
        let has_name = !matches!(&picked, Picked::Item(spot)
            if matches!(self.item_at(spot), Some(controls::Shown::Space)));
        self.panes.edit.picked = Some(picked);
        self.panes.edit.name = None;
        self.panes.edit.is_merging = false;
        if has_name {
            // It's drawn for the first time with the next frame.
            cx.defer_in(window, |this, window, cx| {
                this.focus_field(Field::PartName, window, cx);
            });
        }
        cx.notify();
    }

    /// Shows what can be changed about a group, or closes that.
    pub(super) fn pick_group(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let picked = Picked::Group(Arc::from(key));
        if self.panes.edit.let_go.take().as_ref() != Some(&picked) {
            self.pick(picked, window, cx);
        }
    }

    /// What's at a place of the open page.
    fn item_at(&mut self, spot: &Spot) -> Option<controls::Shown> {
        let groups = self.edited_groups();
        let group = groups.iter().find(|group| group.key == spot.group)?;
        group.items.get(spot.at).cloned()
    }

    /// Puts something on the page: a control where it was, or to its kind.
    fn add_item(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let (context, beside) = self.edited_page();
        let page = self.panes.pages.page(context);
        let groups = self.edited_groups();
        let known = item.control().and_then(|id| controls::find(context, id));
        let is_shown = |group: &&Group| !page.is_hidden(&group.key);
        let has = |group: &&Group, is_same: &dyn Fn(&Known) -> bool| {
            group.items.iter().any(
                |item| matches!(item, controls::Shown::Control(placed) if is_same(placed.known)),
            )
        };
        // The group that's being changed, else one with the same kind.
        let picked = match &self.panes.edit.picked {
            Some(Picked::Group(key)) => Some(key.clone()),
            Some(Picked::Item(spot)) => Some(spot.group.clone()),
            None => None,
        };
        let picked = picked.and_then(|key| groups.iter().find(|group| group.key == key));
        let home = known.and_then(|known| {
            let key = controls::home_of(context, known, beside)?;
            (groups.iter()).find(|group| *group.key == *key)
        });
        let alike = known.and_then(|known| {
            let is_same = |other: &Known| {
                (other.is_switch(), other.is_press()) == (known.is_switch(), known.is_press())
            };
            groups
                .iter()
                .filter(is_shown)
                .rfind(|group| has(group, &is_same))
        });
        let target = (picked.or(home))
            .or(alike)
            .or_else(|| groups.iter().find(is_shown));
        let Some(target) = target else {
            return;
        };
        let (key, end) = (target.key.clone(), target.items.len());
        let goes_home = picked.is_none() && home.is_some();
        if page.is_hidden(&key) {
            (self.panes.pages).edit(context, |page| page.show_group(&key, true));
        }
        let name = item.clone();
        self.change_page(false, cx, |placing, groups| match item {
            Item::Control(id) => {
                (goes_home && placing.bring_back(&id)) || placing.put(groups, &id, &key, end)
            }
            item => placing.insert(groups, item, &key, end),
        });
        // Where it is now, so that it's clear what happened.
        let groups = self.edited_groups();
        let spot = groups.iter().find_map(|group| {
            let at = group.items.iter().rposition(|item| match (&name, item) {
                (Item::Control(id), controls::Shown::Control(placed)) => {
                    placed.known.id_on(context.section) == id
                }
                (Item::Heading(_), controls::Shown::Heading(_))
                | (Item::Space, controls::Shown::Space) => group.key == key,
                _ => false,
            })?;
            Some(Spot {
                group: group.key.clone(),
                at,
            })
        });
        let Some(spot) = spot else {
            return;
        };
        if matches!(name, Item::Heading(_)) {
            return self.pick(Picked::Item(spot), window, cx);
        }
        self.panes.edit.picked = None;
        if let Some(known) = known {
            let at = FeatureContext {
                section: known.section,
                ..context
            };
            self.feedback.landing = Some((at, Some(known.index), std::time::Instant::now()));
        }
    }

    /// Moves something by one place, also to the group before or after its own.
    fn step_item(&mut self, spot: &Spot, later: bool, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.panes.pages.page(self.context());
        let groups = self.edited_groups();
        let shown: Vec<_> = (groups.iter())
            .filter(|group| !page.is_hidden(&group.key))
            .collect();
        let Some(group) = shown.iter().position(|group| group.key == spot.group) else {
            return;
        };
        let last = shown[group].items.len().saturating_sub(1);
        let to = match later {
            true if spot.at < last => Some((group, spot.at + 1)),
            true => (group + 1 < shown.len()).then_some((group + 1, 0)),
            false if spot.at > 0 => Some((group, spot.at - 1)),
            false => (group.checked_sub(1)).map(|group| (group, shown[group].items.len())),
        };
        let Some((group, at)) = to else {
            return;
        };
        let to = Spot {
            group: shown[group].key.clone(),
            at,
        };
        self.panes.edit.picked = None;
        self.change_page(false, cx, |placing, groups| {
            placing.move_item(groups, (&spot.group, spot.at), (&to.group, to.at))
        });
        self.focus_item(&to, window, cx);
    }

    /// Gives the keys to what's at a place, or before it if that was the last.
    fn focus_item(&mut self, spot: &Spot, window: &mut Window, cx: &mut Context<Self>) {
        let context = self.context();
        let groups = self.edited_groups();
        let Some(group) = groups.iter().find(|group| group.key == spot.group) else {
            return;
        };
        let at = spot.at.min(group.items.len().saturating_sub(1));
        let Some(item) = group.items.get(at) else {
            return;
        };
        let spot = Spot {
            group: spot.group.clone(),
            at,
        };
        let focus = self.item_focus(identity(context, &spot, item), cx);
        window.focus(&focus, cx);
    }

    fn item_focus(&self, id: SharedString, cx: &App) -> FocusHandle {
        let mut handles = self.panes.edit.focus.borrow_mut();
        let handle = handles.entry(id);
        handle.or_insert_with(|| cx.focus_handle()).clone()
    }

    fn item_key(
        &mut self,
        spot: &Spot,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "left" | "up" if held.alt => self.step_item(spot, false, window, cx),
            "right" | "down" if held.alt => self.step_item(spot, true, window, cx),
            "delete" | "backspace" if !held.modified() => {
                self.edit_page(Edit::Hide(spot.clone()), window, cx)
            }
            "enter" | "space" if !held.modified() => {
                self.pick(Picked::Item(spot.clone()), window, cx)
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Something of a page while it's edited: it can be taken and opened, and
    /// does nothing else.
    pub(super) fn editable(
        &self,
        context: FeatureContext,
        shown: &ShownGroup,
        at: usize,
        item: &ShownItem,
        view: Div,
        cx: &Context<Self>,
    ) -> Div {
        let spot = Spot {
            group: shown.group.key.clone(),
            at,
        };
        let Some(known) = shown.group.items.get(at) else {
            return view;
        };
        let edit = &self.panes.edit;
        let id = identity(context, &spot, known);
        let is_dragged = (edit.drag.as_ref())
            .is_some_and(|drag| drag.is_active && drag.at.as_ref() == Some(&spot));
        let is_picked = matches!(&edit.picked, Some(Picked::Item(picked)) if *picked == spot);
        let places = self.group_places(&GroupKey {
            scope: Scope::Feature(context),
            context,
            pane: shown.group.pane,
            key: shown.key(),
        });
        let drawn = edit.drawn.clone();
        let focus = self.item_focus(id.clone(), cx);
        let name = name_of(known);
        let (pressed, typed) = (spot.clone(), spot);
        // A heading has nothing to it that could be hovered.
        let is_part = !matches!(item, ShownItem::Control(_));
        let cover = (self.cover(SharedString::from(format!("item-{id}"))))
            .track_focus(&focus)
            .tab_index(0)
            .cursor_grab()
            .rounded(dp(6.))
            .border_1()
            .border_color(gpui::transparent_black())
            .hover(|cover| cover.border_color(BORDER_STRONG.rgb()))
            .focus_visible(|cover| cover.border_color(ACCENT.rgb()))
            .when(is_picked, |cover| cover.border_color(ACCENT.rgb()))
            .when(is_dragged, |cover| cover.bg(landing(ACCENT.get())))
            .aria_label(name.clone())
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                this.item_key(&typed, event, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let from = From::Page(pressed.clone());
                    this.begin_item_drag(from, name.clone(), event.position, cx);
                    cx.stop_propagation();
                }),
            );
        div()
            .relative()
            .flex_shrink_0()
            .max_w_full()
            .when(is_part, |s| s.w_full())
            .child(view.when(is_dragged, |view| view.opacity(0.)))
            .child(cover)
            .on_prepaint(move |bounds, _, _| {
                if let Some(place) = places.items.borrow_mut().get_mut(at) {
                    *place = bounds;
                }
                drawn.set(drawn.get() + 1);
            })
    }

    fn begin_item_drag(
        &mut self,
        from: From,
        name: SharedString,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let (context, beside) = self.edited_page();
        let at = match &from {
            From::Page(spot) => Some(spot.clone()),
            From::Drawer(_) => None,
        };
        let bounds = at.as_ref().and_then(|spot| self.spot_bounds(spot));
        let bounds = bounds.unwrap_or_else(|| {
            let size = size(dp(180.), dp(32.));
            Bounds::new(position - point(dp(20.), dp(16.)), size)
        });
        self.panes.edit.drag = Some(ItemDrag {
            context,
            beside,
            from,
            at,
            name,
            origin: position,
            position,
            grab: position - bounds.origin,
            width: bounds.size.width,
            is_active: false,
            before: self.panes.pages.page(context),
            turned: None,
        });
        self.scroll_with_drag(cx);
        cx.notify();
    }

    /// The groups of the open page that are drawn, with where they are.
    fn drawn_groups(&mut self) -> Vec<(Arc<str>, Rc<super::arrange::Places>)> {
        let context = self.context();
        let groups = self.edited_groups();
        let page = self.panes.pages.get(context);
        (groups.iter())
            .filter(|group| !page.is_some_and(|page| page.is_hidden(&group.key)))
            .filter(|group| {
                let pane = Pane::Control(group.pane);
                self.is_arranging(Scope::Feature(context), context, pane)
            })
            .map(|group| {
                let places = self.group_places(&GroupKey {
                    scope: Scope::Feature(context),
                    context,
                    pane: group.pane,
                    key: group.key.clone().into(),
                });
                (group.key.clone(), places)
            })
            .collect()
    }

    /// Where something of the page was drawn.
    fn spot_bounds(&mut self, spot: &Spot) -> Option<Bounds<Pixels>> {
        let groups = self.drawn_groups();
        let (_, places) = groups.iter().find(|(key, _)| *key == spot.group)?;
        places.items.borrow().get(spot.at).copied()
    }

    /// Follows the pointer with something of the page; whether the frame needs
    /// redrawing.
    pub(super) fn move_item(&mut self, position: Point<Pixels>) -> bool {
        let Some(drag) = &mut self.panes.edit.drag else {
            return false;
        };
        drag.position = position;
        let far = position - drag.origin;
        if !drag.is_active && f32::from(far.x).abs() + f32::from(far.y).abs() < DRAG_STARTS {
            return false;
        }
        if !drag.is_active {
            drag.is_active = true;
            self.panes.edit.picked = None;
        }
        self.aim_item(false);
        true
    }

    /// Puts what's dragged where it would go now.
    fn aim_item(&mut self, has_scrolled: bool) {
        const STICKY: f32 = 6.;
        let drawn = self.panes.edit.drawn.get();
        let drawer = self.panes.edit.drawer.get();
        let groups = self.drawn_groups();
        let Some(drag) = &self.panes.edit.drag else {
            return;
        };
        let position = drag.position;
        if let Some((from, then)) = drag.turned {
            let far = position - from;
            let is_near = f32::from(far.x).hypot(f32::from(far.y)) < STICKY;
            // What's known is from before it moved.
            if then == drawn || is_near && !has_scrolled {
                return;
            }
        }
        let to = if self.has_drawer(drag.context) && drawer.contains(&position) {
            None
        } else {
            let areas: Vec<_> = (groups.iter())
                .map(|(_, places)| (places.group.get(), places.items.borrow().clone()))
                .collect();
            let dragged = drag.at.as_ref().and_then(|spot| {
                let group = groups.iter().position(|(key, _)| *key == spot.group)?;
                Some((group, spot.at))
            });
            let is_there = dragged
                .and_then(|(group, at)| areas[group].1.get(at))
                .is_some_and(|bounds| bounds.contains(&position));
            let reach = REACH * scale::factor();
            match landing_place(position, &areas, dragged, reach).filter(|_| !is_there) {
                Some((group, at)) => Some(Spot {
                    group: groups[group].0.clone(),
                    at,
                }),
                None => return,
            }
        };
        if to == drag.at {
            return;
        }
        let page = put(
            (drag.context, drag.beside),
            &drag.before,
            &drag.from,
            to.as_ref(),
        );
        let context = drag.context;
        if let Some(drag) = &mut self.panes.edit.drag {
            drag.at = to;
            drag.turned = Some((position, drawn));
        }
        self.panes.pages.set(context, page);
    }

    /// Lets go of what's dragged, which stays where it's shown. Without having
    /// moved, it was a click.
    pub(super) fn drop_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let let_go = self.panes.edit.let_go.take();
        let Some(drag) = self.panes.edit.drag.take() else {
            return;
        };
        cx.notify();
        if drag.is_active {
            self.ui.measure += 1;
            if self.panes.pages.page(drag.context) != drag.before {
                self.remember_page(false);
                self.save_now(super::super::saver::SaveTarget::Pages, cx);
            }
            if let (Some(spot), From::Page(_)) = (&drag.at, &drag.from) {
                self.focus_item(spot, window, cx);
            }
            if let (Some(spot), From::Drawer(Item::Heading(_))) = (drag.at, drag.from) {
                self.pick(Picked::Item(spot), window, cx);
            }
            return;
        }
        match drag.from {
            From::Page(spot) => {
                let picked = Picked::Item(spot);
                if let_go.as_ref() != Some(&picked) {
                    self.pick(picked, window, cx);
                }
            }
            From::Drawer(item) => self.add_item(item, window, cx),
        }
    }

    /// Closes what's open, or puts what's dragged back; whether there was
    /// something.
    pub(in crate::app) fn cancel_edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(drag) = self.panes.edit.drag.take() {
            self.panes.pages.set(drag.context, drag.before);
            return true;
        }
        match self.panes.edit.picked.take() {
            Some(Picked::Item(spot)) => self.focus_item(&spot, window, cx),
            Some(Picked::Group(_)) => window.focus(&self.ui.focus, cx),
            None => return false,
        }
        true
    }

    /// Ctrl+Z and Ctrl+Shift+Z while a page is edited, except in a text field.
    pub(in crate::app) fn edit_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let held = event.keystroke.modifiers;
        if !self.panes.arranging
            || !held.control
            || held.alt
            || self.workspace.location.tab != Tab::Practice
        {
            return false;
        }
        let edit = match (event.keystroke.key.as_str(), held.shift) {
            ("z", false) => Edit::Undo,
            ("z", true) | ("y", false) => Edit::Redo,
            _ => return false,
        };
        let is_typing =
            (self.ui.inputs.values()).any(|input| input.state.focus_handle(cx).is_focused(window));
        if is_typing {
            return false;
        }
        self.edit_page(edit, window, cx);
        true
    }

    /// Scrolls the page while something is dragged close to its end.
    pub(super) fn scroll_with_drag(&self, cx: &mut Context<Self>) {
        const STEP: std::time::Duration = std::time::Duration::from_millis(16);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STEP).await;
                let goes_on = this.update(cx, |this, cx| {
                    let item = this.panes.edit.drag.as_ref();
                    let item = item.map(|drag| (drag.position, drag.is_active));
                    let group = this.panes.group.as_ref();
                    let group = group.map(|drag| (drag.position(), drag.is_active()));
                    let Some((position, is_active)) = item.or(group) else {
                        return false;
                    };
                    if is_active && this.scroll_at(position) {
                        if item.is_some() {
                            this.aim_item(true);
                        } else {
                            this.move_group(position);
                        }
                        cx.notify();
                    }
                    true
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// Scrolls what ends near `position`; whether there was more to see.
    fn scroll_at(&self, position: Point<Pixels>) -> bool {
        /// How close to the end it begins.
        const EDGE: f32 = 36.;
        let context = self.context();
        let scope = Scope::Feature(context);
        let edge = dp(EDGE);
        let page = std::iter::once(format!("page-{scope:?}"));
        let panes = controls::PANES.map(|kind| format!("controls-{context:?}-{kind:?}"));
        for key in page.chain(panes) {
            let Some(scroll) = self.ui.scrolls.get(&key) else {
                continue;
            };
            let bounds = scroll.bounds();
            let is_beside = position.x >= bounds.left() && position.x <= bounds.right();
            // Also a little outside, where the header is.
            let above = bounds.top() + edge - position.y;
            let below = position.y - (bounds.bottom() - edge);
            if !is_beside || above > edge * 3. || below > edge * 3. {
                continue;
            }
            // The closer to the end, the faster.
            let by = if above > px(0.) {
                above / 3.
            } else if below > px(0.) {
                below / -3.
            } else {
                continue;
            };
            let before = scroll.offset();
            let to = (before.y + by).clamp(-scroll.max_offset().y, px(0.));
            if to != before.y {
                scroll.set_offset(point(before.x, to));
                return true;
            }
        }
        false
    }

    /// What follows the pointer.
    fn item_ghost(&self) -> Option<AnyElement> {
        let drag = self
            .panes
            .edit
            .drag
            .as_ref()
            .filter(|drag| drag.is_active)?;
        let width = drag.width.clamp(dp(120.), dp(280.));
        let grab = point(drag.grab.x.min(width - dp(24.)), drag.grab.y.min(dp(18.)));
        let chip = lifted()
            .w(width)
            .h(dp(34.))
            .px_3()
            .flex()
            .items_center()
            .child(
                label(drag.name.clone())
                    .font_weight(FontWeight::MEDIUM)
                    .truncate(),
            );
        let ghost = gpui::anchored().position(drag.position - grab).child(chip);
        Some(gpui::deferred(ghost).with_priority(3).into_any_element())
    }

    pub(super) fn new_group_button(&self, pane: ControlPane, cx: &Context<Self>) -> Div {
        let action = Action::EditPage(Edit::NewGroup(pane));
        let button = self
            .button(format!("new-group-{pane:?}"), "New group", action, true, cx)
            .ghost()
            .small()
            .icon(icon("add").size(dp(16.)));
        row().py_2().child(button)
    }
}

#[cfg(test)]
mod tests {
    use super::{Bounds, Pixels, landing_place, point, px, size};

    fn at(x: f32, y: f32, width: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(30.)),
        }
    }

    #[test]
    fn a_control_goes_beside_the_nearest_one() {
        let mut card = at(0., 0., 320.);
        card.size.height = px(80.);
        let tiles = vec![
            at(10., 10., 90.),
            at(110., 10., 90.),
            at(210., 10., 90.),
            at(10., 45., 90.),
        ];
        let mut empty = at(340., 0., 200.);
        empty.size.height = px(80.);
        let groups = [(card, tiles), (empty, Vec::new())];
        let place = |x, y, dragged| landing_place(point(px(x), px(y)), &groups, dragged, 48.);
        // From elsewhere.
        assert_eq!(place(20., 20., None), Some((0, 0)));
        assert_eq!(place(95., 20., None), Some((0, 1)));
        assert_eq!(place(400., 20., None), Some((1, 0)));
        assert_eq!(place(900., 20., None), None);
        // Its own place doesn't count, and those after it are one less.
        assert_eq!(place(190., 20., Some((0, 0))), Some((0, 1)));
        assert_eq!(place(120., 20., Some((0, 2))), Some((0, 1)));
        assert_eq!(place(200., 60., Some((0, 0))), Some((0, 3)));
    }

    #[test]
    fn a_line_has_above_and_below() {
        let mut list = at(0., 0., 300.);
        list.size.height = px(70.);
        let groups = [(list, vec![at(0., 0., 300.), at(0., 34., 300.)])];
        let place = |y| landing_place(point(px(280.), px(y)), &groups, None, 48.);
        assert_eq!(place(5.), Some((0, 0)));
        assert_eq!(place(25.), Some((0, 1)));
        assert_eq!(place(60.), Some((0, 2)));
    }
}
