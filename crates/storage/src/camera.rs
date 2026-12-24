//! Per-game camera library. Each save or deletion affects only the named row.
use super::*;
use std::collections::BTreeMap;
use veyveytool_camera::{CameraPath, Config, Pose, Slot};

#[derive(Default)]
pub struct CameraData {
    pub paths: Vec<CameraPath>,
    pub poses: BTreeMap<String, Pose>,
    pub slots: BTreeMap<Slot, Pose>,
    pub config: Config,
}

fn slot_key(slot: Slot) -> &'static str {
    match slot {
        Slot::One => "1",
        Slot::Two => "2",
        Slot::Three => "3",
    }
}

impl Storage {
    pub fn camera(&self, game: &str) -> Result<CameraData> {
        let pool = self.pool.clone();
        let game = game.to_owned();
        self.runtime.run(async move {
            let rows: Vec<(String, String, String)> = sqlx::query_as(
                "SELECT kind, name, data FROM camera WHERE game = ? ORDER BY kind, name",
            )
            .bind(&game)
            .fetch_all(&pool)
            .await?;
            let mut camera = CameraData::default();
            for (kind, name, json) in rows {
                let context = || format!("Load {game} camera {kind} {name:?}");
                match kind.as_str() {
                    "path" => camera
                        .paths
                        .push(serde_json::from_str(&json).with_context(context)?),
                    "pose" => {
                        let pose = serde_json::from_str(&json).with_context(context)?;
                        camera.poses.insert(name, pose);
                    }
                    "slot" => {
                        let slot = [Slot::One, Slot::Two, Slot::Three]
                            .into_iter()
                            .find(|&s| slot_key(s) == name)
                            .with_context(context)?;
                        camera
                            .slots
                            .insert(slot, serde_json::from_str(&json).with_context(context)?);
                    }
                    "config" => {
                        camera.config = serde_json::from_str(&json).with_context(context)?
                    }
                    _ => bail!("Unknown camera record {kind:?}"),
                }
            }
            Ok(camera)
        })
    }

    pub fn save_camera_path(&self, game: &str, path: &CameraPath) -> Result<()> {
        self.camera_row(game, "path", &path.name, Some(serde_json::to_string(path)?))
    }
    pub fn delete_camera_path(&self, game: &str, name: &str) -> Result<()> {
        self.camera_row(game, "path", name, None)
    }
    pub fn save_camera_pose(&self, game: &str, name: &str, pose: Pose) -> Result<()> {
        self.camera_row(game, "pose", name, Some(serde_json::to_string(&pose)?))
    }
    pub fn delete_camera_pose(&self, game: &str, name: &str) -> Result<()> {
        self.camera_row(game, "pose", name, None)
    }
    pub fn save_camera_slot(&self, game: &str, slot: Slot, pose: Option<Pose>) -> Result<()> {
        self.camera_row(
            game,
            "slot",
            slot_key(slot),
            pose.map(|p| serde_json::to_string(&p)).transpose()?,
        )
    }
    pub fn save_camera_config(&self, game: &str, config: &Config) -> Result<()> {
        self.camera_row(game, "config", "", Some(serde_json::to_string(config)?))
    }

    fn camera_row(
        &self,
        game: &str,
        kind: &'static str,
        name: &str,
        data: Option<String>,
    ) -> Result<()> {
        let pool = self.pool.clone();
        let game = game.to_owned();
        let name = name.to_owned();
        self.runtime.run(async move {
            if let Some(json) = data {
                sqlx::query(
                    "INSERT INTO camera (game, kind, name, data) VALUES (?, ?, ?, ?)
                    ON CONFLICT (game, kind, name) DO UPDATE SET data = excluded.data",
                )
                .bind(game)
                .bind(kind)
                .bind(name)
                .bind(json)
                .execute(&pool)
                .await?;
            } else {
                sqlx::query("DELETE FROM camera WHERE game = ? AND kind = ? AND name = ?")
                    .bind(game)
                    .bind(kind)
                    .bind(name)
                    .execute(&pool)
                    .await?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_camera::{Action, Chord, Frame, Key, Mode, Vec3};

    #[test]
    fn camera_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Storage::open(dir.path(), None)?;
        let mut path = CameraPath::new("sunset", Mode::PlayerRelative);
        let pose = Pose {
            position: Vec3::X,
            ..Pose::default()
        };
        path.add(Frame::default()).unwrap();
        path.add(Frame {
            pose,
            time_of_day: Some(23.),
            game_speed: Some(0.5),
        })
        .unwrap();
        path.retime(7.)?;
        path.shape(0.1, 0.2)?;
        path.constant_speed = true;
        path.looping = true;
        let sample = path.sample(3.);
        let mut config = Config::default();
        config.settings.movement_speed = 0.07;
        config.bindings.0.push((
            Action::ToggleTimeOverride,
            Chord::Key(Key::Space, Default::default()),
        ));
        db.save_camera_config("er", &config)?;
        db.save_camera_path("er", &path)?;
        db.save_camera_pose("er", "sunset", pose)?;
        for slot in [Slot::One, Slot::Two, Slot::Three] {
            db.save_camera_slot("er", slot, Some(pose))?;
        }
        db.save_camera_pose("ds3", "sunset", Pose::default())?;
        drop(db);
        let db = Storage::open(dir.path(), None)?;
        let data = db.camera("er")?;
        assert_eq!(data.config, config);
        assert_eq!(data.paths.len(), 1);
        let p = &data.paths[0];
        assert_eq!(p.mode(), Mode::PlayerRelative);
        assert!(p.looping && p.constant_speed);
        assert_eq!(p.nodes(), path.nodes());
        assert_eq!(p.sample(3.), sample);
        assert_eq!(data.slots.len(), 3);
        assert_eq!(data.slots[&Slot::Two], pose);
        assert_eq!(data.poses["sunset"], pose);
        let other = db.camera("ds3")?;
        assert!(other.paths.is_empty() && other.slots.is_empty());
        assert_eq!(other.config, Config::default());
        assert_eq!(other.poses["sunset"], Pose::default());
        Ok(())
    }

    #[test]
    fn camera_independent_updates_and_deletes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Storage::open(dir.path(), None)?;
        let other = Storage::open(dir.path(), None)?;
        let pose = Pose::default();
        db.save_camera_path("er", &CameraPath::new("1", Mode::World))?;
        db.save_camera_slot("er", Slot::One, Some(pose))?;
        db.save_camera_pose("er", "1", pose)?;
        other.save_camera_pose("er", "2", pose)?;
        db.save_camera_pose(
            "er",
            "1",
            Pose {
                position: Vec3::Y,
                ..pose
            },
        )?;
        assert_eq!(other.camera("er")?.poses["1"].position, Vec3::Y);
        db.delete_camera_path("er", "1")?;
        db.save_camera_slot("er", Slot::One, None)?;
        db.delete_camera_pose("er", "1")?;
        let data = other.camera("er")?;
        assert!(data.slots.is_empty() && data.paths.is_empty());
        assert_eq!(data.poses, BTreeMap::from([("2".into(), pose)]));
        Ok(())
    }

    #[test]
    fn camera_path_without_game_speed_loads_with_default_none() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = Storage::open(dir.path(), None)?;
        let legacy_json = r#"{
            "name": "legacy",
            "mode": "World",
            "looping": false,
            "constant_speed": false,
            "nodes": [{
                "time": 0.0,
                "frame": {
                    "pose": {
                        "position": [1.0, 2.0, 3.0],
                        "orientation": [0.0, 0.0, 0.0, 1.0],
                        "fov": 1.0
                    },
                    "time_of_day": 14.5
                },
                "tension": 0.0,
                "ease": 0.0
            }],
            "active": 0
        }"#;
        db.camera_row("er", "path", "legacy", Some(legacy_json.into()))?;
        let loaded = db.camera("er")?;
        assert_eq!(loaded.paths.len(), 1);
        let node = &loaded.paths[0].nodes()[0];
        assert_eq!(node.frame.time_of_day, Some(14.5));
        assert_eq!(node.frame.game_speed, None);
        Ok(())
    }
}
