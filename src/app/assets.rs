//! Icons built into the app.
use super::*;

pub(super) struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path.strip_prefix("material/") {
            let data: &'static [u8] = match name {
                "home" => include_bytes!("../../assets/icons/home.svg"),
                "settings" => include_bytes!("../../assets/icons/settings.svg"),
                "search" => include_bytes!("../../assets/icons/search.svg"),
                "refresh" => include_bytes!("../../assets/icons/refresh.svg"),
                "open" => include_bytes!("../../assets/icons/open.svg"),
                "more" => include_bytes!("../../assets/icons/more.svg"),
                "person" => include_bytes!("../../assets/icons/person.svg"),
                "hits" => include_bytes!("../../assets/icons/hits.svg"),
                "broadcast" => include_bytes!("../../assets/icons/broadcast.svg"),
                "palette" => include_bytes!("../../assets/icons/palette.svg"),
                "warning" => include_bytes!("../../assets/icons/warning.svg"),
                "tune" => include_bytes!("../../assets/icons/tune.svg"),
                "star" => include_bytes!("../../assets/icons/star.svg"),
                "star-outline" => include_bytes!("../../assets/icons/star-outline.svg"),
                "target" => include_bytes!("../../assets/icons/target.svg"),
                "travel" => include_bytes!("../../assets/icons/travel.svg"),
                "items" => include_bytes!("../../assets/icons/items.svg"),
                "events" => include_bytes!("../../assets/icons/events.svg"),
                "tools" => include_bytes!("../../assets/icons/tools.svg"),
                "saves" => include_bytes!("../../assets/icons/saves.svg"),
                "folder" => include_bytes!("../../assets/icons/folder.svg"),
                "folder-add" => include_bytes!("../../assets/icons/folder-add.svg"),
                "edit" => include_bytes!("../../assets/icons/edit.svg"),
                "lock" => include_bytes!("../../assets/icons/lock.svg"),
                "lock-open" => include_bytes!("../../assets/icons/lock-open.svg"),
                "dot" => include_bytes!("../../assets/icons/dot.svg"),
                "pin" => include_bytes!("../../assets/icons/pin.svg"),
                "close" => include_bytes!("../../assets/icons/close.svg"),
                "grip" => include_bytes!("../../assets/icons/grip.svg"),
                "pan" => include_bytes!("../../assets/icons/pan.svg"),
                "keyboard" => include_bytes!("../../assets/icons/keyboard.svg"),
                "gamepad" => include_bytes!("../../assets/icons/gamepad.svg"),
                "terminal" => include_bytes!("../../assets/icons/terminal.svg"),
                "check" => include_bytes!("../../assets/icons/check.svg"),
                "expand" => include_bytes!("../../assets/icons/expand.svg"),
                "chevron" => include_bytes!("../../assets/icons/chevron.svg"),
                "remove" => include_bytes!("../../assets/icons/remove.svg"),
                "grid" => include_bytes!("../../assets/icons/grid.svg"),
                "dashboard" => include_bytes!("../../assets/icons/dashboard.svg"),
                "add" => include_bytes!("../../assets/icons/add.svg"),
                "play" => include_bytes!("../../assets/icons/play.svg"),
                "pause" => include_bytes!("../../assets/icons/pause.svg"),
                "stop" => include_bytes!("../../assets/icons/stop.svg"),
                "repeat" => include_bytes!("../../assets/icons/repeat.svg"),
                "back" => include_bytes!("../../assets/icons/back.svg"),
                "redo" => include_bytes!("../../assets/icons/redo.svg"),
                "undo" => include_bytes!("../../assets/icons/undo.svg"),
                "skip-next" => include_bytes!("../../assets/icons/skip-next.svg"),
                "videocam" => include_bytes!("../../assets/icons/videocam.svg"),
                "sun" => include_bytes!("../../assets/icons/sun.svg"),
                "copy" => include_bytes!("../../assets/icons/copy.svg"),
                "paste" => include_bytes!("../../assets/icons/paste.svg"),
                "delete" => include_bytes!("../../assets/icons/delete.svg"),
                "image" => include_bytes!("../../assets/icons/image.svg"),
                "arrow-up" => include_bytes!("../../assets/icons/arrow-up.svg"),
                "arrow-down" => include_bytes!("../../assets/icons/arrow-down.svg"),
                "map" => include_bytes!("../../assets/icons/map.svg"),
                "bars" => include_bytes!("../../assets/icons/bars.svg"),
                "flow" => include_bytes!("../../assets/icons/flow.svg"),
                "sidebar-close" => include_bytes!("../../assets/icons/sidebar-close.svg"),
                "fullscreen" => include_bytes!("../../assets/icons/fullscreen.svg"),
                "fullscreen-exit" => include_bytes!("../../assets/icons/fullscreen-exit.svg"),
                "sidebar-open" => include_bytes!("../../assets/icons/sidebar-open.svg"),
                _ => return Ok(None),
            };
            return Ok(Some(Cow::Borrowed(data)));
        }
        if let Some(name) = path
            .strip_prefix("map-icons/")
            .and_then(|n| n.strip_suffix(".svg"))
        {
            return Ok(veyveytool_core::maps::MarkerIcon::ALL
                .into_iter()
                .find(|i| map::icon_name(*i) == name)
                .map(|i| Cow::Borrowed(i.svg().as_bytes())));
        }
        gpui::assets::Assets.load(path)
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui::assets::Assets.list(path)
    }
}
