use super::*;

// ---- Panic-safe thread-local scratch pools ----

struct Pools {
    small: Vec<Arena>,
    parser: Vec<Arena>,
    streaming: Vec<Arena>,
    frame: Vec<Arena>,
}

impl Pools {
    const fn new() -> Self {
        Self {
            small: Vec::new(),
            parser: Vec::new(),
            streaming: Vec::new(),
            frame: Vec::new(),
        }
    }
}

#[derive(Clone, Copy)]
enum PoolKind {
    Small,
    Parser,
    Streaming,
    Frame,
}

thread_local! {
    static POOLS: RefCell<Pools> = const { RefCell::new(Pools::new()) };
}

struct PoolGuard {
    kind: PoolKind,
    arena: Option<Arena>,
}

impl Drop for PoolGuard {
    fn drop(&mut self) {
        if let Some(mut arena) = self.arena.take() {
            arena.reset();
            let _ = POOLS.try_with(|pools| {
                let mut pools = pools.borrow_mut();
                let list = match self.kind {
                    PoolKind::Small => &mut pools.small,
                    PoolKind::Parser => &mut pools.parser,
                    PoolKind::Streaming => &mut pools.streaming,
                    PoolKind::Frame => &mut pools.frame,
                };
                list.push(arena);
            });
        }
    }
}

#[inline]
fn run_pooled<R>(kind: PoolKind, default_config: ArenaConfig, f: impl FnOnce(&Arena) -> R) -> R {
    let arena = POOLS
        .with(|pools| {
            let mut pools = pools.borrow_mut();
            match kind {
                PoolKind::Small => pools.small.pop(),
                PoolKind::Parser => pools.parser.pop(),
                PoolKind::Streaming => pools.streaming.pop(),
                PoolKind::Frame => pools.frame.pop(),
            }
        })
        .unwrap_or_else(|| Arena::with_config(default_config));
    let guard = PoolGuard {
        kind,
        arena: Some(arena),
    };
    f(guard.arena.as_ref().expect("guard holds arena"))
}

/// Runs `f` with a pooled default (`parser`) arena for this thread and resets it
/// afterwards (including on unwind). Nested calls get their own arena.
#[inline]
pub fn scratch<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(PoolKind::Parser, ArenaConfig::parser(), f)
}

/// Runs `f` with a pooled small (64 KiB heap-backed) arena.
#[inline]
pub fn scratch_small<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(PoolKind::Small, ArenaConfig::small(), f)
}

/// Runs `f` with a pooled parser (1 MiB geometric mmap) arena.
#[inline]
pub fn scratch_parser<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(PoolKind::Parser, ArenaConfig::parser(), f)
}

/// Runs `f` with a pooled streaming (4 MiB geometric mmap, releases pages > 16 MiB) arena.
#[inline]
pub fn scratch_streaming<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(PoolKind::Streaming, ArenaConfig::streaming(), f)
}

/// Runs `f` with a pooled frame (1 MiB geometric mmap, keeps pages warm) arena.
#[inline]
pub fn scratch_frame<R>(f: impl FnOnce(&Arena) -> R) -> R {
    run_pooled(PoolKind::Frame, ArenaConfig::frame(), f)
}

/// Runs `f` with a fresh arena configured by `config`.
#[inline]
pub fn scratch_with<R>(config: ArenaConfig, f: impl FnOnce(&Arena) -> R) -> R {
    let arena = Arena::with_config(config);
    f(&arena)
}
