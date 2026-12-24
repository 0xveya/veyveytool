use crate::{Design, FIRST, Library, Scene};
use serde_json::{Value, json};
use std::{
    net::TcpStream,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// What open pages wait for.
#[derive(Default)]
struct State {
    scene: Arc<Scene>,
    /// The chosen design's id.
    chosen: String,
    /// Goes up with every change of anything.
    change: u64,
    connected: usize,
    is_over: bool,
}

pub struct Live {
    pub library: Library,
    port: u16,
    state: Mutex<State>,
    changed: Condvar,
}

/// The newest of everything for one page.
struct News {
    change: u64,
    design: Design,
    scene: Arc<Scene>,
}

impl Live {
    pub fn new(library: Library, port: u16) -> Self {
        Self {
            library,
            port,
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state();
        change(&mut state);
        state.change += 1;
        self.changed.notify_all();
    }

    pub fn show(&self, scene: Scene) {
        if *self.state().scene != scene {
            self.change(|state| state.scene = Arc::new(scene));
        }
    }

    pub fn choose(&self, design: &str) {
        self.change(|state| design.clone_into(&mut state.chosen));
    }

    pub fn refresh(&self) {
        self.change(|_| {});
    }

    pub fn stop(&self) {
        self.change(|state| state.is_over = true);
    }

    pub fn is_over(&self) -> bool {
        self.state().is_over
    }

    pub fn connected(&self) -> usize {
        self.state().connected
    }

    pub fn scene(&self) -> Arc<Scene> {
        self.state().scene.clone()
    }

    /// The asked for or chosen design, or our first one if it's gone.
    fn design(&self, asked: Option<&str>, chosen: &str) -> Design {
        (self.library.get(asked.unwrap_or(chosen)))
            .or_else(|_| self.library.get(FIRST))
            .unwrap_or_default()
    }

    /// Waits for something newer than `after`. `None` if it's over.
    fn wait(&self, after: u64, asked: Option<&str>, is_gone: &AtomicBool) -> Option<News> {
        let (change, chosen, scene) = {
            let mut state = self.state();
            loop {
                if state.is_over || is_gone.load(Ordering::Acquire) {
                    return None;
                }
                if state.change > after {
                    break (state.change, state.chosen.clone(), state.scene.clone());
                }
                state = (self.changed.wait(state)).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let design = self.design(asked, &chosen);
        Some(News {
            change,
            design,
            scene,
        })
    }

    /// Sends the newest state to a page until it's closed. What a slow page
    /// misses in between is skipped.
    pub fn feed(self: &Arc<Self>, stream: TcpStream, asked: Option<&str>) -> std::io::Result<()> {
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        stream.set_read_timeout(None)?;
        stream.set_nodelay(true)?;
        let is_gone = Arc::new(AtomicBool::new(false));
        // The page never says anything, so anything it does means that it
        // leaves.
        let (live, gone, mut reader) = (self.clone(), is_gone.clone(), stream.try_clone()?);
        std::thread::spawn(move || {
            let _ = std::io::Read::read(&mut reader, &mut [0]);
            // Not between the look at it and the wait.
            let _state = live.state();
            gone.store(true, Ordering::Release);
            live.changed.notify_all();
        });
        self.state().connected += 1;
        let result = self.push(&stream, asked, &is_gone);
        self.state().connected -= 1;
        // Also ends the reader.
        let _ = stream.shutdown(std::net::Shutdown::Both);
        result
    }

    fn push(
        &self,
        mut stream: &TcpStream,
        asked: Option<&str>,
        is_gone: &AtomicBool,
    ) -> std::io::Result<()> {
        let mut last = 0;
        let mut sent = Value::Null;
        while let Some(news) = self.wait(last, asked, is_gone) {
            last = news.change;
            let Design {
                id,
                page,
                version,
                feed,
                style,
                ..
            } = &news.design;
            let message = json!({
                "design": format!(
                    "http://{id}.localhost:{}/{}?v={version}-{}",
                    self.port,
                    encode(page),
                    env!("CARGO_PKG_VERSION"),
                ),
                "data": feed.data(&news.scene, style, now_ms()),
            });
            // Something else has changed.
            if message == sent {
                continue;
            }
            std::io::Write::write_all(&mut stream, &frame(&message.to_string()))?;
            sent = message;
        }
        Ok(())
    }
}

pub fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(0))
}

/// A whole text message of a WebSocket. A server doesn't mask it.
pub fn frame(text: &str) -> Vec<u8> {
    let mut frame = vec![0x81];
    match text.len() {
        short @ 0..126 => frame.push(short as u8),
        middle @ 126..=0xffff => {
            frame.push(126);
            frame.extend((middle as u16).to_be_bytes());
        }
        long => {
            frame.push(127);
            frame.extend((long as u64).to_be_bytes());
        }
    }
    frame.extend(text.as_bytes());
    frame
}

fn encode(path: &str) -> String {
    let mut encoded = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.".contains(&byte) {
            encoded.push(byte.into());
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}
