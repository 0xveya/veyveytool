//! The colors of the interface, from the theme in use.
use super::*;
use gpui::component::ThemeConfigColors;
use std::sync::atomic::{AtomicU32, Ordering};
use veyveytool_theme::{Color, Palette as Colors, Role, Theme as Chosen};

/// A color that changes with the theme.
pub(super) struct Shade(AtomicU32);

impl Shade {
    const fn new(color: u32) -> Self {
        Self(AtomicU32::new(color))
    }

    pub(super) fn get(&self) -> u32 {
        self.0.load(Ordering::Relaxed)
    }

    pub(super) fn rgb(&self) -> Rgba {
        rgb(self.get())
    }

    /// Its red, green and blue.
    #[cfg(feature = "viewer3d")]
    pub(super) fn bytes(&self) -> [u8; 3] {
        let [_, red, green, blue] = self.get().to_be_bytes();
        [red, green, blue]
    }

    /// With this much of it to see, from 0 to 255.
    pub(super) fn alpha(&self, alpha: u8) -> Rgba {
        rgba((self.get() << 8) | u32::from(alpha))
    }

    fn set(&self, Color(color): Color) {
        self.0.store(color, Ordering::Relaxed);
    }
}

/// What a color of the theme is now.
pub(super) fn color_of(role: Role) -> u32 {
    match role {
        Role::Background => &BG,
        Role::Surface => &SURFACE,
        Role::Popup => &POPUP,
        Role::Border => &BORDER,
        Role::Text => &TEXT,
        Role::Muted => &MUTED,
        Role::Accent => &ACCENT,
        Role::Good => &GOOD,
        Role::Warning => &WARNING,
        Role::Bad => &BAD,
        Role::Info => &INFO,
        Role::Attack => &ATTACK,
        Role::Boss => &BOSS,
        Role::You => &YOU,
    }
    .get()
}

pub(super) static BG: Shade = Shade::new(0x09090b);
pub(super) static SURFACE: Shade = Shade::new(0x111114);
/// Cards and switches on a panel.
pub(super) static TILE: Shade = Shade::new(0x17171a);
/// Hover fill for list rows and clickable cards.
pub(super) static HOVER: Shade = Shade::new(0x1a1a1d);
/// Menus, open lists and tooltips.
pub(super) static POPUP: Shade = Shade::new(0x24222a);
pub(super) static POPUP_HOVER: Shade = Shade::new(0x35333a);
/// Hairline between rows inside a pane.
pub(super) static DIVIDER: Shade = Shade::new(0x1d1d22);
pub(super) static BORDER: Shade = Shade::new(0x2c2c33);
pub(super) static BORDER_STRONG: Shade = Shade::new(0x45454b);
pub(super) static TEXT: Shade = Shade::new(0xf4f1f5);
pub(super) static MUTED: Shade = Shade::new(0xb7b3c0);
/// What's hardly there: labels of a scale, what isn't known.
pub(super) static FAINT: Shade = Shade::new(0x8a888b);
pub(super) static ACCENT: Shade = Shade::new(0xf69ac0);
/// Text on the accent color.
pub(super) static ON_ACCENT: Shade = Shade::new(0x09090b);
pub(super) static GOOD: Shade = Shade::new(0x5cc98a);
pub(super) static WARNING: Shade = Shade::new(0xf0c27a);
pub(super) static BAD: Shade = Shade::new(0xf85149);
pub(super) static INFO: Shade = Shade::new(0x6cb6ff);
/// What hits, and how likely that is.
pub(super) static ATTACK: Shade = Shade::new(0xff963c);
pub(super) static BOSS: Shade = Shade::new(0xd97757);
pub(super) static YOU: Shade = Shade::new(0x6cb4ee);

// What isn't the theme's to choose, but has to be readable in it.
pub(super) static DECISION: Shade = Shade::new(0xe0c35c);
/// Behind a decision, a grab and a move that doesn't hit.
pub(super) static CHECK: Shade = Shade::new(0x432f4f);
pub(super) static GRAB_BACK: Shade = Shade::new(0x331a26);
pub(super) static MOVE_BACK: Shade = Shade::new(0x13242b);

/// Some of a color on a panel.
fn tint(color: u32, share: f32) -> u32 {
    Color(SURFACE.get()).mix(Color(color), share).0
}

/// A color that means something, like the one of an attack, so that it can be
/// read on a panel of this theme.
pub(super) fn ink(color: u32) -> u32 {
    Color(color).readable_on(Color(SURFACE.get()), 3.).0
}

pub(super) fn apply(theme: &Chosen, cx: &mut App) {
    let colors = theme.palette();
    take(&colors);
    let mode = if theme.is_light() {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };
    Theme::change(mode, None, cx);
    let parts = parts(&colors);
    Theme::update(cx, |theme| {
        let given = match mode {
            ThemeMode::Light => &theme.light_theme,
            ThemeMode::Dark => &theme.dark_theme,
        };
        let mut config = (**given).clone();
        config.colors = parts;
        theme.apply_config(&std::rc::Rc::new(config));
        // Scrollbars show while the pointer is over a scroll area, not only
        // mid-scroll.
        theme.scrollbar_mode = gpui::component::scroll::ScrollbarMode::Hover;
        theme.font_size = dp(16.);
        theme.mono_font_size = dp(13.);
    });
    cx.refresh_windows();
}

/// The colors of the toolkit's own parts. What isn't here comes from these.
fn parts(colors: &Colors) -> ThemeConfigColors {
    let some = |color: Color| Some(SharedString::from(color.to_string()));
    let clear = |color: Color, alpha: u8| Some(format!("{color}{alpha:02x}").into());
    let raised = |share| some(colors.surface.mix(colors.text, share));
    let mut parts = ThemeConfigColors::default();
    parts.background = some(colors.background);
    parts.foreground = some(colors.text);
    parts.border = some(colors.border);
    parts.input = some(colors.border);
    parts.muted = raised(0.06);
    parts.muted_foreground = some(colors.muted);
    parts.primary = some(colors.accent);
    parts.primary_foreground = some(colors.on_accent);
    parts.ring = some(colors.accent);
    parts.selection = clear(colors.accent, 0x59);
    parts.secondary = raised(0.06);
    parts.secondary_hover = raised(0.08);
    // What's chosen.
    parts.secondary_active = raised(0.1);
    parts.button = some(colors.popup);
    parts.button_hover = some(colors.popup_hover);
    parts.button_active = some(colors.popup.mix(colors.text, 0.12));
    // Menus and open lists stand out from the page below them.
    parts.popover = some(colors.popup);
    parts.accent = some(colors.popup_hover);
    parts.list = some(colors.popup);
    parts.list_hover = some(colors.popup_hover);
    parts.list_active = some(colors.popup_hover);
    parts.switch = raised(0.25);
    parts.switch_thumb = some(if colors.background.is_light() {
        Color::WHITE
    } else {
        colors.text
    });
    parts.scrollbar_thumb = raised(0.27);
    parts.scrollbar_thumb_hover = raised(0.43);
    parts.danger = some(colors.bad);
    parts.success = some(colors.good);
    parts.warning = some(colors.warning);
    parts.info = some(colors.info);
    parts.list_highlight_foreground = some(colors.info);
    parts
}

fn take(colors: &Colors) {
    for (shade, color) in [
        (&BG, colors.background),
        (&SURFACE, colors.surface),
        (&TILE, colors.tile),
        (&HOVER, colors.hover),
        (&POPUP, colors.popup),
        (&POPUP_HOVER, colors.popup_hover),
        (&DIVIDER, colors.divider),
        (&BORDER, colors.border),
        (&BORDER_STRONG, colors.border_strong),
        (&TEXT, colors.text),
        (&MUTED, colors.muted),
        (&FAINT, colors.faint),
        (&ACCENT, colors.accent),
        (&ON_ACCENT, colors.on_accent),
        (&GOOD, colors.good),
        (&WARNING, colors.warning),
        (&BAD, colors.bad),
        (&INFO, colors.info),
        (&ATTACK, colors.attack),
        (&BOSS, colors.boss),
        (&YOU, colors.you),
    ] {
        shade.set(color);
    }
    DECISION.set(Color(ink(0xe0c35c)));
    for (shade, color, share) in [
        (&CHECK, 0xa86cc8, 0.33),
        (&GRAB_BACK, 0xf472b6, 0.15),
        (&MOVE_BACK, 0x22d3ee, 0.1),
    ] {
        shade.set(Color(tint(color, share)));
    }
}
