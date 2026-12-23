//! Sharing camera paths: clipboard codes and `.json` files.
use super::*;
use std::path::PathBuf;
use veyveytool_camera::{SharedPath, share_size_note, unique_path_name};
use veyveytool_core::camera::key as camera_key;

fn safe_filename(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "camera-path".into()
    } else {
        trimmed.to_owned()
    }
}

/// The app's export folder, or the working directory when it can't be made.
fn export_dir() -> PathBuf {
    veyveytool_storage::data_dir()
        .map(|d| d.join("exports"))
        .ok()
        .filter(|d| std::fs::create_dir_all(d).is_ok())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

impl Desktop {
    fn import_camera_path(&mut self, path: CameraPath) {
        let name = self.snapshot.camera.as_ref().map_or_else(
            || unique_path_name(&[] as &[&str], &path.name),
            |view| unique_path_name(&view.paths, &path.name),
        );
        match self.client.send(Request::Camera(C::ImportPath(path))) {
            Ok(()) => self.set_status(format!("Imported camera path \"{name}\""), false),
            Err(error) => self.set_status(error.to_string(), true),
        }
    }

    /// The game a shared path is written for or read into.
    fn camera_share_key(&self) -> &'static str {
        camera_key(
            self.snapshot
                .camera
                .as_ref()
                .map_or(self.snapshot.game.unwrap_or(Game::EldenRing), |view| {
                    view.game
                }),
        )
    }

    /// The selected path, reporting when there is none.
    fn path_to_share(&mut self) -> Option<CameraPath> {
        let path = self
            .snapshot
            .camera
            .as_ref()
            .and_then(|view| view.path.clone());
        if path.is_none() {
            self.set_status("Select a path to export".into(), true);
        }
        path
    }

    pub(super) fn copy_camera_path(&mut self, cx: &mut Context<Self>) {
        let share_key = self.camera_share_key();
        let Some(path) = self.path_to_share() else {
            return;
        };
        let name = path.name.clone();
        match SharedPath::new(share_key, path, None).to_code() {
            Ok(code) => {
                let note = share_size_note(&code);
                cx.write_to_clipboard(ClipboardItem::new_string(code));
                self.set_status(format!("Copied share code for \"{name}\" · {note}"), false);
            }
            Err(error) => self.set_status(format!("Copy share code: {error:#}"), true),
        }
    }

    pub(super) fn paste_camera_path(&mut self, cx: &mut Context<Self>) {
        let text = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        if text.trim().is_empty() {
            self.set_status("Clipboard is empty".into(), true);
            return;
        }
        self.import_shared_path(SharedPath::from_text(&text, self.camera_share_key()));
    }

    fn import_shared_path(&mut self, shared: anyhow::Result<SharedPath>) {
        match shared {
            Ok(shared) => self.import_camera_path(shared.path),
            Err(error) => self.set_status(format!("Import camera path: {error:#}"), true),
        }
    }

    pub(super) fn export_camera_path(&mut self, cx: &mut Context<Self>) {
        let share_key = self.camera_share_key();
        let Some(path) = self.path_to_share() else {
            return;
        };
        let suggested = format!("{}.json", safe_filename(&path.name));
        let json = match SharedPath::new(share_key, path, None).to_json() {
            Ok(json) => json,
            Err(error) => {
                self.set_status(format!("Export camera path: {error:#}"), true);
                return;
            }
        };
        let picker = cx.prompt_for_new_path(&export_dir(), Some(&suggested));
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(file))) => match std::fs::write(&file, &json) {
                        Ok(()) => this.set_status(
                            format!("Exported camera path to {}", file.display()),
                            false,
                        ),
                        Err(error) => {
                            this.set_status(format!("Export camera path: {error}"), true);
                        }
                    },
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.set_status(
                        format!("File dialog unavailable ({error:#}); use Copy code instead"),
                        true,
                    ),
                    Err(_) => this.set_status(
                        "File dialog unavailable; use Copy code instead".into(),
                        true,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn import_camera_file(&mut self, cx: &mut Context<Self>) {
        let share_key = self.camera_share_key();
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import camera path (.json)".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(file) = paths.into_iter().next() {
                            this.import_shared_path(
                                std::fs::read_to_string(&file)
                                    .map_err(anyhow::Error::from)
                                    .and_then(|text| SharedPath::from_text(&text, share_key)),
                            );
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.set_status(
                        format!("File picker unavailable ({error:#}); use Paste instead"),
                        true,
                    ),
                    Err(_) => {
                        this.set_status("File picker unavailable; use Paste instead".into(), true);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::safe_filename;

    #[test]
    fn export_names_are_plain_and_never_empty() {
        assert_eq!(safe_filename("Boss intro"), "Boss-intro");
        assert_eq!(safe_filename("  ../a//b  "), "a-b");
        assert_eq!(safe_filename("take_2-final"), "take_2-final");
        assert_eq!(safe_filename("日本語"), "camera-path");
        assert_eq!(safe_filename(""), "camera-path");
    }
}
