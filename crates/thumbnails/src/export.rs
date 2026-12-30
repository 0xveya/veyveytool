//! Animated previews rendered and encoded by background callers.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use image::codecs::gif::{GifEncoder, Repeat};
use veyveytool_inspector::EnemyData;
use veyveytool_inspector::model::{
    Animation, Camera, Mat4, Model, Overlay, Renderer, Target, player_position, root_motion,
};

pub const FPS: u32 = 25;
pub const WIDTH: u32 = 480;

pub struct Settings {
    /// A resolved sequence of animation IDs, in playback order.
    pub animations: Vec<u64>,
    pub camera: Camera,
    pub overlay: Overlay,
    pub follow: bool,
    pub show_hitboxes: bool,
    pub height: u32,
    /// The game's effects to draw (Elden Ring), if loaded.
    pub effects: Option<std::sync::Arc<veyveytool_inspector::effects::Effects>>,
}

#[derive(Clone, Copy)]
pub enum Progress {
    Loading,
    Rendering { done: u32, total: u32 },
    Saving,
    Copying,
}

pub struct Artifact {
    pub path: PathBuf,
    pub gif: Vec<u8>,
    pub frames: u32,
    pub elapsed: Duration,
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        bail!("GIF export cancelled");
    }
    Ok(())
}

/// Preserve the current camera and overlays, including continuous chain motion.
/// The caller owns scheduling and must run this outside the UI thread.
pub fn render(
    model: &Model,
    data: &EnemyData,
    settings: &Settings,
    destination: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(Progress),
) -> Result<Artifact> {
    let started = Instant::now();
    ensure!(
        !settings.animations.is_empty(),
        "This act has no playable animation"
    );
    progress(Progress::Loading);
    let mut clips: Vec<(u64, Animation, f32)> = Vec::new();
    let mut total = 0u32;
    for id in &settings.animations {
        check_cancel(cancel)?;
        let animation = model
            .animation(data.motion(*id))
            .with_context(|| format!("Decode animation a{id}"))?
            .with_context(|| format!("Animation a{id} has no playable clip"))?;
        ensure!(
            animation.duration.is_finite() && animation.duration > 0.0,
            "Animation a{id} has an invalid duration"
        );
        let length = data
            .tae
            .as_ref()
            .and_then(|tae| {
                tae.animations
                    .iter()
                    .find(|a| a.id == *id)
                    .map(|a| a.active_length(tae.flavor))
            })
            .filter(|length| length.is_finite() && *length > 0.2)
            .unwrap_or(animation.duration)
            .min(animation.duration);
        total = total
            .checked_add((length * FPS as f32).ceil() as u32)
            .context("GIF sequence is too long")?;
        ensure!(
            total <= 3000,
            "GIF sequence exceeds two minutes; select a shorter chain"
        );
        clips.push((*id, animation, length));
    }
    let mut renderer = Renderer::new(WIDTH as usize, settings.height.clamp(120, 960) as usize);
    let mut drawer = crate::Frames::new("GIF export");
    let mut gif = Vec::new();
    let mut encoder = GifEncoder::new_with_speed(&mut gif, 10);
    encoder.set_repeat(Repeat::Infinite)?;
    let mut root = Mat4::IDENTITY;
    let rest = model.rig.rest_focus(Some(&clips[0].1));
    let mut done = 0;
    let mut overlay = settings.overlay.clone();
    if let Some(effects) = &settings.effects {
        overlay.sprite_textures =
            veyveytool_inspector::model::SpriteTextures(effects.textures.clone());
    }
    for (id, animation, length) in &clips {
        let events = data
            .tae
            .as_ref()
            .and_then(|tae| tae.animations.iter().find(|a| a.id == *id))
            .map(|a| a.events.as_slice())
            .unwrap_or_default();
        let frames = (*length * FPS as f32).ceil() as u32;
        for frame in 0..frames {
            check_cancel(cancel)?;
            let time = frame as f32 / FPS as f32;
            let bones = model.rig.bones_at(Some(animation), time);
            let motion = root * root_motion(Some(animation), time);
            let camera = if settings.follow {
                settings
                    .camera
                    .following(model.rig.focus(&bones, motion) - rest)
            } else {
                settings.camera
            };
            if settings.show_hitboxes || settings.effects.is_some() {
                let player = settings.overlay.player.map(|(away, angle)| {
                    let place = player_position(away, angle);
                    Target::At(root.inverse().transform_point3(place))
                });
                let active = model.active_at(
                    events,
                    Some(animation),
                    time,
                    data.enemy.behavior_variation,
                    player.unwrap_or(Target::USUAL),
                    settings.effects.as_deref(),
                );
                if settings.show_hitboxes {
                    overlay.hitboxes = active.hitboxes;
                    overlay.blasts = active.blasts;
                }
                overlay.sprites = active.sprites;
            }
            drawer.draw(&mut renderer, &model.rig, &bones, motion, &camera, &overlay);
            let mut rgba = renderer.color.clone();
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
            let buffer =
                image::RgbaImage::from_raw(renderer.width as u32, renderer.height as u32, rgba)
                    .context("Invalid GIF frame dimensions")?;
            encoder.encode_frame(image::Frame::from_parts(
                buffer,
                0,
                0,
                image::Delay::from_numer_denom_ms(1000 / FPS, 1),
            ))?;
            done += 1;
            progress(Progress::Rendering { done, total });
        }
        root *= root_motion(Some(animation), *length);
    }
    drop(encoder);
    check_cancel(cancel)?;
    progress(Progress::Saving);
    let parent = destination
        .parent()
        .context("GIF destination has no parent directory")?;
    std::fs::create_dir_all(parent).with_context(|| format!("Create {}", parent.display()))?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&gif)?;
    file.as_file().sync_all()?;
    check_cancel(cancel)?;
    file.persist_noclobber(destination)
        .with_context(|| format!("Save {}", destination.display()))?;
    Ok(Artifact {
        path: destination.to_owned(),
        gif,
        frames: done,
        elapsed: started.elapsed(),
    })
}

/// A unique filename in the user's Pictures, Videos or Downloads directory.
pub fn destination(boss: &str, animations: &[u64]) -> Result<PathBuf> {
    let directory = dirs::picture_dir()
        .or_else(dirs::video_dir)
        .or_else(dirs::download_dir)
        .or_else(|| dirs::home_dir().map(|home| home.join("Pictures")))
        .context("No Pictures, Videos or Downloads directory; configure a user media directory")?;
    let boss = boss
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_owned();
    let acts = animations
        .iter()
        .map(|id| format!("a{id}"))
        .collect::<Vec<_>>()
        .join("-");
    let stem = format!(
        "veyveytool-{}-{}",
        boss.chars().take(64).collect::<String>(),
        acts.chars().take(80).collect::<String>()
    );
    for suffix in 0..10000 {
        let name = if suffix == 0 {
            format!("{stem}.gif")
        } else {
            format!("{stem}-{suffix}.gif")
        };
        let path = directory.join(name);
        if !path.try_exists()? {
            return Ok(path);
        }
    }
    bail!("Too many GIFs with this name; choose another destination")
}

#[cfg(target_os = "linux")]
pub fn copy(artifact: &Artifact) -> Result<()> {
    use wl_clipboard_rs::copy::{MimeSource, MimeType, Options, Source, copy_multi};
    let uri = url::Url::from_file_path(&artifact.path)
        .map_err(|()| anyhow::anyhow!("Invalid GIF file path"))?;
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        copy_multi(
            Options::new(),
            vec![
                MimeSource {
                    mime_type: MimeType::Specific("image/gif".into()),
                    source: Source::Bytes(artifact.gif.clone().into_boxed_slice()),
                },
                MimeSource {
                    mime_type: MimeType::Specific("text/uri-list".into()),
                    source: Source::Bytes(format!("{uri}\r\n").into_bytes().into_boxed_slice()),
                },
                MimeSource {
                    mime_type: MimeType::Specific("x-special/gnome-copied-files".into()),
                    source: Source::Bytes(format!("copy\n{uri}").into_bytes().into_boxed_slice()),
                },
            ],
        )
        .context("Copy GIF and file to Wayland clipboard")
    } else {
        use std::process::{Command, Stdio};
        let mut child = Command::new("xclip")
            .args(["-selection", "clipboard", "-t", "text/uri-list", "-i"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Copy GIF file requires xclip on X11")?;
        child
            .stdin
            .take()
            .context("Open xclip input")?
            .write_all(format!("{uri}\r\n").as_bytes())?;
        let status = child.wait()?;
        ensure!(
            status.success(),
            "Copy GIF file with xclip failed ({status})"
        );
        Ok(())
    }
}
