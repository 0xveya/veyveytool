//! The open note: its title, what it is about, its text and its media.
use super::super::*;
use super::Draft;

/// How a target reads on its chip in a note opened at `enemy`.
fn target_label(target: &NoteTarget, enemy: &veyveytool_inspector::Enemy) -> String {
    match target {
        NoteTarget::Encounter { .. } => enemy.name(),
        NoteTarget::Boss { chr } => enemy
            .names
            .first()
            .filter(|_| *chr == enemy.chr)
            .cloned()
            .unwrap_or_else(|| format!("c{chr:04}")),
        NoteTarget::Attack { animation, .. } => format!("attack {animation}"),
        NoteTarget::Act { act, battle_id } => format!("act {act} ({battle_id})"),
    }
}

/// What clicking a target opens, if it leads anywhere.
fn target_action(title: Title, target: &NoteTarget) -> Option<InspectorAction> {
    match target {
        NoteTarget::Attack { animation, .. } => {
            Some(EncounterAction::Animation(u64::from(*animation)).of(title))
        }
        NoteTarget::Act { battle_id, act } => {
            Some(EncounterAction::OpenBattle(*battle_id, Some(*act)).of(title))
        }
        NoteTarget::Boss { .. } | NoteTarget::Encounter { .. } => None,
    }
}

fn play_label(start: u32) -> String {
    if start > 0 {
        format!("▶ {}", veyveytool_notes::timestamp(start))
    } else {
        "▶".into()
    }
}

impl Desktop {
    pub(super) fn note_detail(
        &mut self,
        title: Title,
        id: u64,
        data: &EnemyData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(note) = self.inspector.notes.book.get(id).cloned() else {
            return div().into_any_element();
        };
        let back = Action::Inspector(InspectorAction::CloseNote);
        let title_row = self.note_title_row(id, note.title.clone(), back, window, cx);
        let targets = self.note_targets(title, &note, data, cx);
        let moment = (note.strat.as_ref()).map(|strat| self.strat_moment("note-timeline", strat));
        let link = moment.is_some().then(|| self.strat_link(id, cx));
        let content = self.note_content(title, &note, window, cx);
        self.note_drop(id, cx)
            .child(title_row)
            .child(targets)
            .children(moment)
            .children(link.map(|link| row().child(link)))
            .children(content)
            .into_any_element()
    }

    /// Holds a note, which takes files that are dropped on it.
    pub(in crate::app) fn note_drop(&self, id: u64, cx: &Context<Self>) -> Stateful<Div> {
        let accent = ACCENT.get();
        column()
            .id(SharedString::from(format!("note-drop-{id}")))
            .p_2()
            .gap_2()
            .rounded_md()
            .border_1()
            .border_color(gpui::transparent_black())
            // Drop image files to attach them, or a notes bundle to import it.
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(rgb(accent)))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                cx.stop_propagation();
                this.drop_on_note(id, paths.paths(), cx);
            }))
    }

    /// The text of a note, its media, and what adds more of them.
    pub(in crate::app) fn note_content(
        &mut self,
        title: Title,
        note: &veyveytool_notes::Note,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let id = note.id;
        let mut content = vec![self.body_editor(title, id, window, cx)];
        let media = note.media.iter().enumerate();
        content.extend(
            media.map(|(index, media)| self.note_media(id, index, media, cx).into_any_element()),
        );
        content.push(self.add_image_row(id, window, cx).into_any_element());
        content.push(self.add_video_row(id, window, cx).into_any_element());
        content
    }

    /// The title of a note, between what leaves and what deletes it.
    pub(in crate::app) fn note_title_row(
        &mut self,
        id: u64,
        title: String,
        back: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = self
            .draft_input(Draft::Title(id), title, "Title", window, cx)
            .small();
        row()
            .gap_1()
            .child(
                self.icon_button("note-back", "back", "Back to the list", back, true, cx)
                    .xsmall(),
            )
            .child(div().flex_1().child(input))
            .child(
                self.icon_button(
                    format!("note-delete-{id}"),
                    "delete",
                    "Delete this note",
                    Action::Inspector(InspectorAction::DeleteNote(id)),
                    true,
                    cx,
                )
                .xsmall(),
            )
    }

    /// What the note is about, and chips to add the selected attack.
    fn note_targets(
        &self,
        title: Title,
        note: &veyveytool_notes::Note,
        data: &EnemyData,
        cx: &Context<Self>,
    ) -> Div {
        let id = note.id;
        let mut targets = row().gap_1().flex_wrap();
        for (i, target) in note.targets.iter().enumerate() {
            let text = target_label(target, &data.enemy);
            targets = targets.child(
                row()
                    .gap_0p5()
                    .child(match target_action(title, target) {
                        Some(action) => self
                            .chip(format!("note-target-{i}"), text, action, false, cx)
                            .xsmall()
                            .into_any_element(),
                        None => muted(text).text_size(dp(11.)).px_1().into_any_element(),
                    })
                    .child(
                        self.icon_button(
                            format!("note-detach-{i}"),
                            "close",
                            "Detach",
                            Action::Inspector(InspectorAction::Detach(id, i)),
                            true,
                            cx,
                        )
                        .xsmall(),
                    ),
            );
        }
        let Some(animation) = self.inspector.encounters[title].playback.animation else {
            return targets;
        };
        let target = NoteTarget::Attack {
            chr: data.enemy.chr,
            animation: animation as u32,
        };
        if !note.targets.contains(&target) {
            targets = targets.child(
                self.chip(
                    "note-attach-attack",
                    format!("+ attack {animation}"),
                    InspectorAction::Attach(id, target),
                    false,
                    cx,
                )
                .xsmall(),
            );
        }
        targets.child(
            self.chip(
                "note-ref-attack",
                format!("insert [[attack:{animation}]]"),
                InspectorAction::InsertReference(id, format!("[[attack:{animation}]]")),
                false,
                cx,
            )
            .xsmall(),
        )
    }

    fn note_media(&self, id: u64, index: usize, media: &Media, cx: &Context<Self>) -> Div {
        let n = index + 1;
        let remove = self
            .icon_button(
                format!("media-remove-{index}"),
                "close",
                "Remove",
                Action::Inspector(InspectorAction::RemoveMedia(id, index)),
                true,
                cx,
            )
            .xsmall();
        let open = Action::Inspector(InspectorAction::OpenMedia(id, index, None));
        match media {
            Media::Image { path, caption } => column()
                .gap_1()
                .child(
                    row()
                        .gap_1()
                        .child(
                            muted(format!("[[image:{n}]] {caption}"))
                                .text_size(dp(11.))
                                .flex_1(),
                        )
                        .child(
                            self.icon_button(
                                format!("media-open-{index}"),
                                "open",
                                "Open",
                                open,
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                        .child(remove),
                )
                .child(note_image(path)),
            Media::Video { source, start, .. } => row()
                .gap_1()
                .child(muted(format!("[[video:{n}]]")).text_size(dp(11.)))
                .child(label(source.clone()).text_size(dp(11.)).truncate().flex_1())
                .child(
                    self.button(
                        format!("media-play-{index}"),
                        play_label(*start),
                        open,
                        true,
                        cx,
                    )
                    .xsmall(),
                )
                .child(remove),
        }
    }

    fn add_image_row(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let draft = self.inspector.notes.image_draft.clone();
        let input = self
            .draft_input(Draft::Image, draft, "Image file path", window, cx)
            .xsmall();
        row()
            .gap_1()
            .child(div().flex_1().child(input))
            .child(
                self.button(
                    "note-add-image",
                    "Add image",
                    Action::Inspector(InspectorAction::AddImage(id)),
                    true,
                    cx,
                )
                .xsmall(),
            )
            .child(
                self.icon_button(
                    "note-paste-image",
                    "paste",
                    "Paste an image from the clipboard",
                    Action::Inspector(InspectorAction::PasteImage(id)),
                    true,
                    cx,
                )
                .xsmall(),
            )
    }

    fn add_video_row(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let video = self.inspector.notes.video_draft.clone();
        let time = self.inspector.notes.time_draft.clone();
        let video = self
            .draft_input(Draft::Video, video, "Video URL or file", window, cx)
            .xsmall();
        let time = self
            .draft_input(Draft::Time, time, "1:23", window, cx)
            .xsmall();
        row()
            .gap_1()
            .child(div().flex_1().child(video))
            .child(div().w(dp(64.)).child(time))
            .child(
                self.button(
                    "note-add-video",
                    "Add video",
                    Action::Inspector(InspectorAction::AddVideo(id)),
                    true,
                    cx,
                )
                .xsmall(),
            )
    }
}

fn note_image(path: &str) -> AnyElement {
    let missing = veyveytool_notes::missing_image(path);
    let file = missing
        .is_none()
        .then(|| crate::tools::resolve_media(path))
        .filter(|file| file.exists());
    match file {
        Some(file) => img(file)
            .max_h(dp(180.))
            .max_w_full()
            .rounded_md()
            .into_any_element(),
        None => label(format!("Missing image: {}", missing.unwrap_or(path)))
            .text_size(dp(12.))
            .text_color(BAD.rgb())
            .into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::{NoteTarget, play_label, target_label};
    use veyveytool_inspector::Enemy;

    #[test]
    fn boss_targets_of_another_enemy_show_their_model() {
        let enemy = Enemy {
            id: 1,
            chr: 2130,
            npc_param: None,
            think_param: None,
            behavior_variation: None,
            names: vec!["Margit".into()],
            alias: None,
            boss: true,
            battle_ids: vec![213000],
        };
        let boss = |chr| target_label(&NoteTarget::Boss { chr }, &enemy);
        assert_eq!(boss(2130), "Margit");
        assert_eq!(boss(230), "c0230");
        let act = NoteTarget::Act {
            battle_id: 213000,
            act: 4,
        };
        assert_eq!(target_label(&act, &enemy), "act 4 (213000)");
    }

    #[test]
    fn videos_show_their_start_only_when_set() {
        assert_eq!(play_label(0), "▶");
        assert_eq!(play_label(83), "▶ 1:23");
    }
}
