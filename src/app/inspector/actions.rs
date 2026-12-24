use super::*;

fn note_heading(enemy_name: &str, targets: &[NoteTarget]) -> String {
    match targets
        .iter()
        .find(|t| matches!(t, NoteTarget::Attack { .. }))
    {
        Some(NoteTarget::Attack { animation, .. }) => format!("{enemy_name}: attack {animation}"),
        _ => format!("{enemy_name} strategy"),
    }
}

fn export_filename(game_short: &str, chr: Option<u32>) -> String {
    match chr {
        Some(c) => format!("notes-{game_short}-c{c:04}.json"),
        None => format!("notes-{game_short}.json"),
    }
}

fn append_reference(body: &mut String, text: &str) {
    if !body.is_empty() && !body.ends_with([' ', '\n']) {
        body.push(' ');
    }
    body.push_str(text);
}

fn image_extension(format: ImageFormat) -> anyhow::Result<&'static str> {
    match format {
        ImageFormat::Png => Ok("png"),
        ImageFormat::Jpeg => Ok("jpg"),
        ImageFormat::Gif => Ok("gif"),
        ImageFormat::Webp => Ok("webp"),
        ImageFormat::Bmp => Ok("bmp"),
        _ => anyhow::bail!("That image type isn't supported; paste a PNG or JPEG"),
    }
}

impl Desktop {
    pub(in crate::app) fn inspector_action(
        &mut self,
        action: InspectorAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use InspectorAction as A;
        let title = self.inspector_title(self.context());
        match action {
            A::Select(title, chr) => self.select_enemy(title, chr, cx),
            A::TogglePin(title, key) => self.toggle_pin(title, key, cx),
            A::BossesOnly(on) => self.inspector.enemies.bosses_only = on,
            A::Script(index) => {
                self.inspector.ai.script = index;
                self.inspector.ai.function = None;
            }
            A::Function(index) => {
                self.inspector.ai.function = Some(index);
                if matches!(self.inspector.ai.mode, AiMode::Fight | AiMode::Tree) {
                    self.inspector.ai.mode = AiMode::Flow;
                }
            }
            A::AiMode(mode) => self.inspector.ai.mode = mode,
            A::Label(edit) => self.label_edit(edit, window, cx),
            A::CopyLua(key, original) => self.copy_lua(&key, original, cx),
            A::SaveLua(key, battle, original) => self.save_lua(&key, battle, original, cx),
            A::FitGraph(key) => {
                if let Some(view) = self.inspector.graphs.views.get_mut(&key) {
                    view.fit();
                }
            }
            A::ExpandNode(key, node) => {
                if let Some(geometry) = self.inspector.graphs.flows.get_mut(&key) {
                    *geometry = Arc::new(geometry.toggle(node));
                }
            }
            A::PlayAct(act) => self.play_act(title, act, window, cx),
            A::PlaySequence(list) => self.play_sequence(list),
            #[cfg(feature = "viewer3d")]
            A::CopyGif(animations) => self.copy_gif(animations, cx),
            A::FocusAct(act) => self.inspector.tree.focus = act,
            A::NameAct(key, act) => {
                self.inspector.tree.focus = Some(act);
                self.action(Action::EditAct(key, act), window, cx);
            }
            A::ChooseGif(act) => {
                self.inspector.ai.mode = AiMode::Tree;
                self.inspector.tree.focus = Some(act);
            }
            A::BossHp(hp) => self.inspector.player.boss_hp = hp.clamp(0.0, 1.0),
            A::Memory(i, v) => {
                self.inspector.player.memory.insert(i, v);
            }
            A::Flag(key, on) => {
                self.inspector.player.flags.insert(key, on);
            }
            A::Animation(id) => {
                self.inspector.playback.sequence.clear();
                self.inspector.playback.chain.clear();
                self.inspector.playback.start(id);
            }
            A::AttacksOnly(on) => self.inspector.playback.attacks_only = on,
            A::Play => {
                self.inspector.playback.playing =
                    Some((std::time::Instant::now(), self.inspector.playback.playhead));
            }
            A::Pause => self.inspector.playback.playing = None,
            A::Stand(d) => self.inspector.player.distance = d.clamp(0.0, 30.0),
            A::StandAngle(a) => self.inspector.player.angle = a.rem_euclid(360.0),
            #[cfg(feature = "viewer3d")]
            A::View3d(action) => self.view3d_action(action, cx),
            A::Seek(t) => {
                self.inspector.playback.playhead = t.max(0.);
                if self.inspector.playback.playing.is_some() {
                    self.inspector.playback.playing =
                        Some((std::time::Instant::now(), self.inspector.playback.playhead));
                }
            }
            A::OpenBattle(battle_id, act) => {
                if !self.open_battle(battle_id, act, window, cx) {
                    return;
                }
            }
            A::Reload(title) => self.invalidate_installation(title, cx),
            A::NewNote(targets) => {
                if !self.create_note(title, targets, cx) {
                    return;
                }
            }
            A::OpenNote(id) => self.inspector.notes.open = Some(id),
            A::CloseNote => self.inspector.notes.open = None,
            A::DeleteNote(id) => self.delete_note(id, cx),
            A::Attach(id, target) => {
                self.inspector.notes.book.edit(id, |n| {
                    if !n.targets.contains(&target) {
                        n.targets.push(target);
                    }
                });
                self.save_now(super::super::saver::SaveTarget::StrategyNotes, cx);
            }
            A::Detach(id, index) => {
                self.inspector.notes.book.edit(id, |n| {
                    if index < n.targets.len() {
                        n.targets.remove(index);
                    }
                });
                self.save_now(super::super::saver::SaveTarget::StrategyNotes, cx);
            }
            A::AddImage(id) => self.add_image_draft(id, cx),
            A::PasteImage(id) => self.paste_image(id, cx),
            A::AddVideo(id) => self.add_video_draft(id, cx),
            A::RemoveMedia(id, index) => {
                self.inspector.notes.book.edit(id, |n| {
                    if index < n.media.len() {
                        n.media.remove(index);
                    }
                });
                self.save_now(super::super::saver::SaveTarget::StrategyNotes, cx);
            }
            A::OpenMedia(id, index, at) => self.open_media(id, index, at, cx),
            A::InsertReference(id, text) => self.insert_note_reference(id, &text, window, cx),
            A::ExportNotes(title, chr) => self.export_notes(title, chr, cx),
            A::ImportNotes => {
                if !self.import_notes_from_clipboard(cx) {
                    return;
                }
            }
        }
        cx.notify();
    }

    fn toggle_pin(&mut self, title: Title, key: String, cx: &mut Context<Self>) {
        let entry = self.inspector.enemies.pinned.entry(title).or_default();
        let now_pinned = if entry.contains(&key) {
            entry.remove(&key);
            false
        } else {
            entry.insert(key.clone());
            true
        };
        let game_id = title.short().to_owned();
        cx.spawn(async move |this, cx| {
            let stored = cx
                .background_executor()
                .spawn(async move {
                    veyveytool_storage::global()?.set_pinned_entity(&game_id, &key, now_pinned)
                })
                .await;
            if let Err(error) = stored {
                let _ = this.update(cx, |this, cx| {
                    this.set_status(format!("Remember the pin: {error:#}"), true);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn copy_lua(&mut self, key: &str, original: bool, cx: &mut Context<Self>) {
        if let Some(document) = self.inspector.lua.get(key) {
            cx.write_to_clipboard(ClipboardItem::new_string(if original {
                document.original_text().to_string()
            } else {
                document.text.to_string()
            }));
            self.set_status("Copied the reconstructed Lua script".into(), false);
        }
    }

    fn save_lua(&mut self, key: &str, battle: u32, original: bool, cx: &mut Context<Self>) {
        let Some(document) = self.inspector.lua.get(key) else {
            return;
        };
        let text = if original {
            document.original_text().to_string()
        } else {
            document.text.to_string()
        };
        self.set_status("Saving Lua…".into(), false);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let home = std::env::var_os("HOME")
                        .or_else(|| std::env::var_os("USERPROFILE"))
                        .ok_or_else(|| anyhow::anyhow!("Home directory is unavailable"))?;
                    crate::tools::save_lua(
                        &std::path::PathBuf::from(home).join("Downloads"),
                        battle,
                        &text,
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(path) => this.set_status(format!("Saved Lua to {}", path.display()), false),
                    Err(error) => this.set_status(format!("Save Lua: {error:#}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn play_act(
        &mut self,
        title: Option<Title>,
        act: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(title) = title
            && let Some(data) = self.current(title)
        {
            let script = self
                .inspector
                .ai
                .script
                .min(data.scripts.len().saturating_sub(1));
            if !data.scripts.is_empty() {
                let chain = self
                    .fight_for(ScriptRef {
                        title,
                        data: &data,
                        index: script,
                    })
                    .plan(act, &self.situation())
                    .first()
                    .map(|outcome| {
                        outcome
                            .steps
                            .iter()
                            .filter_map(veyveytool_inspector::fight::Step::animation)
                            .map(u64::from)
                            .collect()
                    })
                    .unwrap_or_default();
                self.inspector_action(InspectorAction::PlaySequence(chain), window, cx);
            }
        }
    }

    fn play_sequence(&mut self, list: Vec<u64>) {
        let mut list: std::collections::VecDeque<u64> = list.into();
        if let Some(first) = list.pop_front() {
            self.inspector.playback.start(first);
            self.inspector.playback.sequence = list;
            self.inspector.playback.chain.clear();
        }
    }

    fn open_battle(
        &mut self,
        battle_id: u32,
        act: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let context = self.context();
        if let Some(title) = self.inspector_title(context) {
            self.action(
                Action::Go(Destination::Feature(Section::Inspector)),
                window,
                cx,
            );
            let Some(chr) = self.encounter_for_battle(title, battle_id) else {
                return false;
            };
            if self.inspector.enemies.selected.get(&title) != Some(&chr) {
                self.select_enemy(title, chr, cx);
            }
            if let Some(data) = self.current(title)
                && let Some(script) = data.scripts.iter().position(|s| s.battle_id == battle_id)
            {
                self.inspector.ai.script = script;
                self.inspector.ai.function = act.and_then(|act| {
                    data.scripts[script]
                        .acts
                        .iter()
                        .find(|a| a.number == act)
                        .map(|a| a.function)
                });
            }
        }
        true
    }

    fn create_note(
        &mut self,
        title: Option<Title>,
        mut targets: Vec<NoteTarget>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(data) = title.and_then(|title| self.current(title)) {
            targets.retain(|target| !matches!(target, NoteTarget::Boss { .. }));
            targets.push(NoteTarget::Encounter {
                chr: data.enemy.chr,
                key: data.enemy.key(),
            });
        }
        if !self.ensure_notes(cx) {
            self.notes_not_ready();
            return false;
        }
        let Some(title) = title else { return false };
        let name = self
            .current(title)
            .map(|d| d.enemy.names.first().cloned().unwrap_or(d.enemy.model()))
            .unwrap_or_default();
        let heading = note_heading(&name, &targets);
        let id = self
            .inspector
            .notes
            .book
            .create(title.short(), &heading, targets);
        self.inspector.notes.open = Some(id);
        self.save_now(super::super::saver::SaveTarget::StrategyNotes, cx);
        true
    }

    fn delete_note(&mut self, id: u64, cx: &mut Context<Self>) {
        self.inspector.notes.book.remove(id);
        self.inspector.notes.bodies.remove(&id);
        if self.inspector.notes.open == Some(id) {
            self.inspector.notes.open = None;
        }
        self.feedback.status = "Deleted the note".into();
        self.save_now(super::super::saver::SaveTarget::StrategyNotes, cx);
    }

    fn add_image_draft(&mut self, id: u64, cx: &mut Context<Self>) {
        let path = self.inspector.notes.image_draft.trim().to_owned();
        if path.is_empty() || !std::path::Path::new(&path).exists() {
            self.feedback.status =
                "Enter the path of an existing image, or copy one and use Paste".into();
        } else {
            match self.add_image_files(id, &[std::path::PathBuf::from(&path)], cx) {
                Ok(_) => {
                    self.inspector.notes.image_draft.clear();
                    self.inspector.notes.inputs.remove("image");
                }
                Err(error) => self.set_status(format!("{error:#}"), true),
            }
        }
    }

    fn paste_image(&mut self, id: u64, cx: &mut Context<Self>) {
        let item = cx.read_from_clipboard();
        let image = item.as_ref().and_then(|item| {
            item.entries().iter().find_map(|entry| match entry {
                ClipboardEntry::Image(image) => Some(image.clone()),
                _ => None,
            })
        });
        // Pasted pictures and pasted file paths are both copied into
        // the managed media folder, named by content.
        let saved = match image {
            Some(image) => crate::tools::notes_path().and_then(|(_, media)| {
                let ext = image_extension(image.format)?;
                veyveytool_notes::store_media(&media, &image.bytes, ext)
            }),
            None => match item.and_then(|i| i.text()) {
                Some(text) if std::path::Path::new(text.trim()).exists() => {
                    crate::tools::notes_path().and_then(|(_, media)| {
                        veyveytool_notes::import_image(&media, std::path::Path::new(text.trim()))
                    })
                }
                _ => Err(anyhow::anyhow!("The clipboard holds no image")),
            },
        };
        match saved {
            Ok(path) => {
                self.inspector.notes.book.edit(id, |n| {
                    n.media.push(Media::Image {
                        path,
                        caption: String::new(),
                    })
                });
                self.feedback.status = "Added the image".into();
                self.save_now(super::super::saver::SaveTarget::StrategyNotes, cx);
            }
            Err(error) => self.set_status(format!("{error:#}"), true),
        }
    }

    fn add_video_draft(&mut self, id: u64, cx: &mut Context<Self>) {
        let source = self.inspector.notes.video_draft.trim().to_owned();
        let start =
            veyveytool_notes::parse_timestamp(&self.inspector.notes.time_draft).unwrap_or(0);
        if source.is_empty() {
            self.feedback.status = "Paste a video URL or file path first".into();
        } else {
            self.inspector.notes.book.edit(id, |n| {
                n.media.push(Media::Video {
                    source,
                    start,
                    caption: String::new(),
                })
            });
            self.inspector.notes.video_draft.clear();
            self.inspector.notes.time_draft.clear();
            self.inspector.notes.inputs.remove("video");
            self.inspector.notes.inputs.remove("time");
            self.save_now(super::super::saver::SaveTarget::StrategyNotes, cx);
        }
    }

    fn open_media(&mut self, id: u64, index: usize, at: Option<u32>, cx: &mut Context<Self>) {
        let media = self
            .inspector
            .notes
            .book
            .get(id)
            .and_then(|n| n.media.get(index).cloned());
        match media {
            Some(Media::Video { source, start, .. }) if !source.starts_with("http") => {
                let seconds = at.unwrap_or(start);
                let mpv = std::process::Command::new("mpv")
                    .arg(format!("--start={seconds}"))
                    .arg(&source)
                    .spawn();
                if mpv.is_err() {
                    cx.open_url(&format!("file://{source}"));
                }
            }
            Some(media @ Media::Video { .. }) => {
                if let Some(url) = media.video_url(at) {
                    cx.open_url(&url);
                }
            }
            Some(Media::Image { path, .. }) => {
                let real = crate::tools::resolve_media(&path);
                if let Some(name) = veyveytool_notes::missing_image(&path) {
                    self.set_status(format!("This note was imported without {name}"), true);
                } else if real.exists() {
                    cx.open_url(&format!("file://{}", real.display()));
                } else {
                    self.set_status(format!("Image missing: {}", real.display()), true);
                }
            }
            None => {}
        }
    }

    fn insert_note_reference(
        &mut self,
        id: u64,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspector.notes.book.edit(id, |n| {
            append_reference(&mut n.body, text);
        });
        if let (Some(entry), Some(note)) = (
            self.inspector.notes.bodies.get(&id),
            self.inspector.notes.book.get(id),
        ) {
            let body = note.body.clone();
            entry
                .state
                .update(cx, |state, cx| state.set_value(body, window, cx));
        }
        self.save_now(super::super::saver::SaveTarget::StrategyNotes, cx);
    }

    fn export_notes(&mut self, title: Title, chr: Option<u32>, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self
            .inspector
            .notes
            .book
            .notes
            .iter()
            .filter(|n| n.game == title.short() && chr.is_none_or(|c| n.about_boss(c)))
            .map(|n| n.id)
            .collect();
        let result = crate::tools::notes_path().and_then(|(dir, _)| {
            anyhow::ensure!(!ids.is_empty(), "No notes to export");
            let dirs = crate::tools::media_dirs();
            let refs: Vec<&std::path::Path> = dirs.iter().map(|d| d.as_path()).collect();
            let mut bundle = self.inspector.notes.book.export(&ids, &refs)?;
            bundle.labels = self.inspector.labels.book.clone();
            bundle
                .labels
                .entries
                .retain(|entry| entry.key.game == title.short());
            let dir = dir.join("exports");
            std::fs::create_dir_all(&dir)?;
            let path = dir.join(export_filename(title.short(), chr));
            std::fs::write(&path, bundle.to_json()?)?;
            Ok((path, bundle))
        });
        match result {
            Ok((path, bundle)) => {
                cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
                let mut status = format!(
                    "Exported {} notes and {} images to {} (path copied)",
                    bundle.notes.len(),
                    bundle.files.len(),
                    path.display()
                );
                if !bundle.left_out.is_empty() {
                    status += &format!(
                        ", without images that are gone or too large: {}",
                        bundle.left_out.join(", ")
                    );
                }
                self.set_status(status, !bundle.left_out.is_empty());
            }
            Err(error) => self.set_status(format!("Export notes: {error:#}"), true),
        }
    }

    fn import_notes_from_clipboard(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.ensure_notes(cx) {
            self.notes_not_ready();
            return false;
        }
        let text = cx
            .read_from_clipboard()
            .and_then(|i| i.text())
            .unwrap_or_default();
        let text = text.trim().to_owned();
        let json = if text.starts_with('{') {
            Ok(text.clone())
        } else {
            std::fs::read_to_string(&text)
                .map_err(|_| anyhow::anyhow!("Copy a notes bundle file path or its JSON first"))
        };
        self.import_notes_json(json, cx);
        true
    }

    /// Merge a notes bundle (JSON text) into the strategy notes.
    pub(super) fn import_notes_json(
        &mut self,
        json: anyhow::Result<String>,
        cx: &mut Context<Self>,
    ) {
        let result = (|| -> anyhow::Result<(usize, veyveytool_labels::Merge)> {
            let bundle = veyveytool_notes::Bundle::from_json(&json?)?;
            let (_, media) = crate::tools::notes_path()?;
            self.inspector.notes.book.import_with_labels(
                bundle,
                &media,
                &mut self.inspector.labels.book,
            )
        })();
        match result {
            Ok((changed, labels)) => {
                self.inspector.notes.bodies.clear();
                self.save_now(super::super::saver::SaveTarget::StrategyNotes, cx);
                self.save_labels(cx);
                self.inspector.lua.clear();
                self.inspector.graphs.flows.clear();
                self.feedback.status = format!(
                    "Imported {changed} notes · {} names · {} conflicts kept local",
                    labels.added,
                    labels.conflicts.len()
                );
            }
            Err(error) => self.set_status(format!("Import notes: {error:#}"), true),
        }
        cx.notify();
    }

    /// Copy image files into the managed media folder and attach them to
    /// note `id`. Returns how many were added.
    pub(super) fn add_image_files(
        &mut self,
        id: u64,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) -> anyhow::Result<usize> {
        let (_, media) = crate::tools::notes_path()?;
        let names = paths
            .iter()
            .map(|path| veyveytool_notes::import_image(&media, path))
            .collect::<anyhow::Result<Vec<String>>>()?;
        self.inspector.notes.book.edit(id, |n| {
            for name in &names {
                n.media.push(Media::Image {
                    path: name.clone(),
                    caption: String::new(),
                });
            }
        });
        self.feedback.status = match names.len() {
            1 => "Added the image".into(),
            n => format!("Added {n} images"),
        };
        self.save_now(super::super::saver::SaveTarget::StrategyNotes, cx);
        Ok(names.len())
    }

    /// Files dropped on a note: images are copied in and attached, a `.json`
    /// notes bundle is imported; anything else is refused with the reason.
    pub(super) fn drop_on_note(
        &mut self,
        id: u64,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) {
        let (bundles, files): (Vec<_>, Vec<_>) = paths.iter().cloned().partition(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        });
        for bundle in bundles {
            let json = std::fs::read_to_string(&bundle)
                .map_err(|e| anyhow::anyhow!("read {}: {e}", bundle.display()));
            self.import_notes_json(json, cx);
        }
        if !files.is_empty()
            && let Err(error) = self.add_image_files(id, &files, cx)
        {
            self.set_status(format!("{error:#}"), true);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ImageFormat, NoteTarget, append_reference, export_filename, image_extension, note_heading,
    };

    #[test]
    fn note_heading_prefers_attack_target() {
        let targets = vec![
            NoteTarget::Boss { chr: 5320 },
            NoteTarget::Attack {
                chr: 5320,
                animation: 3004,
            },
        ];
        assert_eq!(note_heading("Artorias", &targets), "Artorias: attack 3004");
        assert_eq!(
            note_heading("Artorias", &[NoteTarget::Boss { chr: 5320 }]),
            "Artorias strategy"
        );
    }

    #[test]
    fn export_filename_formats_game_and_optional_boss() {
        assert_eq!(export_filename("dsr", Some(5260)), "notes-dsr-c5260.json");
        assert_eq!(export_filename("er", None), "notes-er.json");
    }

    #[test]
    fn append_reference_separates_only_when_needed() {
        let mut body = String::new();
        append_reference(&mut body, "[[attack:3000]]");
        assert_eq!(body, "[[attack:3000]]");
        append_reference(&mut body, "[[attack:3001]]");
        assert_eq!(body, "[[attack:3000]] [[attack:3001]]");
        body.push('\n');
        append_reference(&mut body, "[[attack:3002]]");
        assert_eq!(body, "[[attack:3000]] [[attack:3001]]\n[[attack:3002]]");
    }

    #[test]
    fn image_extension_maps_supported_formats() {
        assert_eq!(image_extension(ImageFormat::Png).unwrap(), "png");
        assert_eq!(image_extension(ImageFormat::Jpeg).unwrap(), "jpg");
        assert_eq!(image_extension(ImageFormat::Webp).unwrap(), "webp");
        assert!(image_extension(ImageFormat::Svg).is_err());
    }
}
