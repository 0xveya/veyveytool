use super::*;
use veyveytool_camera::{Button as Pad, Chord, Key, Keymap, Modifiers as Mods};
use widgets::Selection;

#[derive(Clone, Copy, Debug)]
pub(in crate::app) enum Choice {
    Key,
    Button,
    Modifier,
    /// The path shown in the Keyframes pane.
    Path,
}

#[derive(Clone, Copy)]
pub(in crate::app) struct BindingEdit {
    action: A,
    key: Option<Key>,
    mods: Mods,
    button: Option<Pad>,
    modifier: Option<Pad>,
}

impl BindingEdit {
    fn new(action: A, bindings: &CameraBindings) -> Self {
        let mut edit = Self {
            action,
            key: None,
            mods: Mods::default(),
            button: None,
            modifier: None,
        };
        for &(a, c) in &bindings.0 {
            if a != action {
                continue;
            }
            match c {
                Chord::Key(k, m) => {
                    edit.key = Some(k);
                    edit.mods = m;
                }
                Chord::Pad(b, m) => {
                    edit.button = Some(b);
                    edit.modifier = m;
                }
            }
        }
        edit
    }

    pub(super) fn apply(self, mut bindings: CameraBindings) -> CameraBindings {
        bindings.0.retain(|(a, _)| *a != self.action);
        if let Some(key) = self.key {
            bindings.0.push((self.action, Chord::Key(key, self.mods)));
        }
        if let Some(button) = self.button {
            bindings
                .0
                .push((self.action, Chord::Pad(button, self.modifier)));
        }
        bindings
    }

    fn shortcut(self) -> String {
        let Some(k) = self.key else {
            return "—".into();
        };
        let mut s = String::new();
        if self.mods.ctrl {
            s.push_str("Ctrl+");
        }
        if self.mods.alt {
            s.push_str("Alt+");
        }
        if self.mods.shift {
            s.push_str("Shift+");
        }
        s + &key_label(k)
    }
    fn pad(self) -> String {
        let Some(b) = self.button else {
            return "—".into();
        };
        self.modifier.map_or_else(
            || b.label().into(),
            |m| format!("{}+{}", m.label(), b.label()),
        )
    }
}

fn keys() -> Vec<Key> {
    use Key::*;
    (1..=24)
        .map(F)
        .chain((0..=9).map(Num))
        .chain([
            NumAdd,
            NumSubtract,
            NumMultiply,
            NumDivide,
            NumDecimal,
            Insert,
            Delete,
            Home,
            End,
            PageUp,
            PageDown,
            Up,
            Down,
            Left,
            Right,
            Space,
            Pause,
            ScrollLock,
        ])
        .chain(
            "abcdefghijklmnopqrstuvwxyz0123456789,./;[]\\'-=`"
                .chars()
                .map(Char),
        )
        .collect()
}

fn key_label(k: Key) -> String {
    match k {
        Key::Char(c) => c.to_ascii_uppercase().to_string(),
        Key::F(n) => format!("F{n}"),
        Key::Num(n) => format!("Num {n}"),
        _ => format!("{k:?}"),
    }
}

fn action_label(a: A) -> String {
    let mut name = String::new();
    for c in format!("{a:?}").chars() {
        if c == '(' {
            name.push(' ');
        } else if c != ')' {
            if c.is_uppercase() && !name.is_empty() && !name.ends_with(' ') {
                name.push(' ');
                name.push(c.to_ascii_lowercase());
            } else {
                name.push(c);
            }
        }
    }
    name.replace("fov", "FoV").replace("hud", "HUD")
}

impl Editor {
    pub(in crate::app) fn choose(&mut self, choice: Choice, index: Option<usize>) {
        let Some(edit) = self.binding.as_mut() else {
            return;
        };
        let button = index.and_then(|i| Pad::ALL.get(i).copied());
        match choice {
            Choice::Key => edit.key = index.and_then(|i| keys().get(i).copied()),
            Choice::Button => edit.button = button,
            Choice::Modifier => edit.modifier = button,
            Choice::Path => {}
        }
    }
}

impl Desktop {
    pub(super) fn photo_bindings(
        &mut self,
        context: FeatureContext,
        v: &View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        // Reset all goes back to the layout the bindings were made from.
        let wasd = Chord::Key(Key::Char('W'), Mods::default());
        let defaults = CameraBindings::preset(
            if v.bindings.0.contains(&(A::MoveForward, wasd)) {
                Keymap::Wasd
            } else {
                Keymap::Numpad
            },
        );
        let mut actions = Vec::new();
        for a in defaults
            .0
            .iter()
            .map(|(a, _)| *a)
            .chain([A::ToggleTimeOverride])
        {
            if !actions.contains(&a) && a != A::MovePlayer {
                actions.push(a);
            }
        }
        let query = self
            .workspace
            .ensure(context)
            .filter
            .trim()
            .to_ascii_lowercase();
        let keymap = v.bindings.keymap();
        let mut layouts = row().gap_1();
        for preset in Keymap::ALL {
            layouts = layouts.child(
                self.button(
                    format!("keymap-{}", preset.label()),
                    preset.label(),
                    command(C::Bindings(CameraBindings::preset(preset))),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .selected(keymap == Some(preset))
                .tooltip(match preset {
                    Keymap::Numpad => "Fly with the numpad",
                    Keymap::Wasd => "Fly with WASD, Q and E, for keyboards without a numpad",
                }),
            );
        }
        let mut body = column().child(
            row()
                .justify_between()
                .child(layouts)
                .child(muted("Gamepad"))
                .child(
                    self.button(
                        "restore-bindings",
                        "Reset all",
                        command(C::Bindings(defaults.clone())),
                        v.bindings != defaults,
                        cx,
                    )
                    .small(),
                ),
        );
        for action in actions {
            let edit = BindingEdit::new(action, &v.bindings);
            let name = action_label(action);
            let key = edit.shortcut();
            let pad = edit.pad();
            if !format!("{name} {key} {pad}")
                .to_lowercase()
                .contains(&query)
            {
                continue;
            }
            let active = self.camera.binding.filter(|e| e.action == action);
            let mut item = column().gap_2().child(
                self.button(
                    format!("binding-{action:?}"),
                    "",
                    Action::Camera(Edit::Binding(if active.is_some() {
                        None
                    } else {
                        Some(edit)
                    })),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .w_full()
                .selected(active.is_some())
                .child(
                    row()
                        .w_full()
                        .gap_2()
                        .child(label(name).flex_1().truncate())
                        .child(muted(key).w(px(102.)).text_right())
                        .child(muted(pad).w(px(54.)).text_right()),
                ),
            );
            if let Some(e) = active {
                let keys = keys();
                let key_choice = self
                    .select(
                        (context, Selection::Camera(Choice::Key)),
                        keys.iter().copied().map(key_label).collect(),
                        keys.iter().position(|k| Some(*k) == e.key),
                        "Keyboard",
                        window,
                        cx,
                    )
                    .cleanable(true);
                let mut mods = bar();
                for (id, on) in [
                    ("Ctrl", e.mods.ctrl),
                    ("Shift", e.mods.shift),
                    ("Alt", e.mods.alt),
                ] {
                    let mut next = e;
                    match id {
                        "Ctrl" => next.mods.ctrl = !on,
                        "Shift" => next.mods.shift = !on,
                        _ => next.mods.alt = !on,
                    }
                    mods = mods.child(
                        self.button(id, id, Action::Camera(Edit::Binding(Some(next))), true, cx)
                            .small()
                            .selected(on),
                    );
                }
                let mut buttons = row().gap_2();
                for (choice, value, placeholder) in [
                    (Choice::Modifier, e.modifier, "Modifier"),
                    (Choice::Button, e.button, "Button"),
                ] {
                    let picker = self
                        .select(
                            (context, Selection::Camera(choice)),
                            Pad::ALL.iter().map(|b| b.label().into()).collect(),
                            Pad::ALL.iter().position(|b| Some(*b) == value),
                            placeholder,
                            window,
                            cx,
                        )
                        .cleanable(true);
                    buttons = buttons.child(div().flex_1().min_w_0().child(picker));
                }
                item = item.child(key_choice).child(mods).child(buttons).child(
                    bar()
                        .child(
                            self.button(
                                "apply-binding",
                                "Apply",
                                Action::Camera(Edit::ApplyBinding),
                                e.button.is_none() || e.button != e.modifier,
                                cx,
                            )
                            .small()
                            .primary(),
                        )
                        .child(
                            self.button(
                                "cancel-binding",
                                "Cancel",
                                Action::Camera(Edit::Binding(None)),
                                true,
                                cx,
                            )
                            .small(),
                        ),
                );
            }
            body = body.child(item);
        }
        body.gap_1()
    }
}
