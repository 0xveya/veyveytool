//! Work beside the window: futures on its thread and jobs on threads of their
//! own.
use crate::app::App;
use std::fmt::Display;
use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Wake};
use std::time::Duration;
use veyveytool_pane_system::Waker;

type Local<T> = Pin<Box<dyn Future<Output = T>>>;

/// What will be there once some work is done.
pub struct Task<T>(Work<T>);

enum Work<T> {
    /// Goes on whenever the window's thread polls it.
    Local(Local<T>),
    /// Runs on another thread, which leaves the result here.
    Remote(Arc<Answer<T>>),
}

/// Where a result goes, and who waits for it.
pub(crate) struct Answer<T>(Mutex<(Option<T>, Option<std::task::Waker>)>);

impl<T> Answer<T> {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new((None, None))))
    }

    pub fn give(&self, value: T) {
        let waker = {
            let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            state.0 = Some(value);
            state.1.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Task<T> {
    pub(crate) fn local(future: impl Future<Output = T> + 'static) -> Self {
        Self(Work::Local(Box::pin(future)))
    }

    pub(crate) fn answered(by: Arc<Answer<T>>) -> Self {
        Self(Work::Remote(by))
    }
}

impl<T> Future for Task<T> {
    type Output = T;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        match &mut self.0 {
            Work::Local(future) => future.as_mut().poll(cx),
            Work::Remote(answer) => {
                let mut state = answer.0.lock().unwrap_or_else(PoisonError::into_inner);
                match state.0.take() {
                    Some(value) => Poll::Ready(value),
                    None => {
                        state.1 = Some(cx.waker().clone());
                        Poll::Pending
                    }
                }
            }
        }
    }
}

pub trait TaskExt {
    /// Lets it finish on its own. An error goes to standard error.
    fn detach_and_log_err(self, cx: &App);
}

impl<T: 'static, E: Display + 'static> TaskExt for Task<Result<T, E>> {
    fn detach_and_log_err(self, cx: &App) {
        cx.tasks.start(async move {
            if let Err(error) = self.await {
                eprintln!("{error:#}");
            }
        });
    }
}

/// Runs work on other threads.
#[derive(Clone, Copy)]
pub struct BackgroundExecutor;

impl BackgroundExecutor {
    pub fn spawn<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Task<T> {
        let answer = Answer::new();
        let to = answer.clone();
        std::thread::spawn(move || to.give(wait_for(work)));
        Task::answered(answer)
    }

    pub fn timer(&self, time: Duration) -> Task<()> {
        self.spawn(async move { std::thread::sleep(time) })
    }
}

/// Polls `work` on this thread until it is done.
fn wait_for<T>(work: impl Future<Output = T>) -> T {
    struct Unpark(std::thread::Thread);

    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Arc::new(Unpark(std::thread::current())).into();
    let mut work = pin!(work);
    loop {
        if let Poll::Ready(value) = work.as_mut().poll(&mut Context::from_waker(&waker)) {
            return value;
        }
        std::thread::park();
    }
}

/// The futures on the window's thread.
pub(crate) struct Tasks {
    /// Those that can go on, by their place in `running`.
    ready: Arc<Ready>,
    started: std::cell::RefCell<Vec<Local<()>>>,
    running: std::cell::RefCell<Vec<Option<Local<()>>>>,
}

struct Ready {
    places: Mutex<Vec<usize>>,
    waker: Waker,
}

struct TaskWaker {
    ready: Arc<Ready>,
    place: usize,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        let places = self.ready.places.lock();
        places
            .unwrap_or_else(PoisonError::into_inner)
            .push(self.place);
        self.ready.waker.wake();
    }
}

impl Tasks {
    pub fn new(waker: Waker) -> Self {
        let places = Mutex::default();
        Self {
            ready: Arc::new(Ready { places, waker }),
            started: Vec::new().into(),
            running: Vec::new().into(),
        }
    }

    pub fn start(&self, task: impl Future<Output = ()> + 'static) {
        self.started.borrow_mut().push(Box::pin(task));
        self.ready.waker.wake();
    }

    /// Goes on with what can. Nothing of the app may be borrowed meanwhile.
    pub fn poll(&self) {
        loop {
            let started = std::mem::take(&mut *self.started.borrow_mut());
            let places = self.ready.places.lock();
            let mut places = std::mem::take(&mut *places.unwrap_or_else(PoisonError::into_inner));
            for task in started {
                let mut running = self.running.borrow_mut();
                places.push(running.len());
                running.push(Some(task));
            }
            if places.is_empty() {
                return;
            }
            for place in places {
                let Some(mut task) = self.running.borrow_mut()[place].take() else {
                    continue;
                };
                let ready = self.ready.clone();
                let waker = Arc::new(TaskWaker { ready, place }).into();
                if task
                    .as_mut()
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
                {
                    self.running.borrow_mut()[place] = Some(task);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BackgroundExecutor, Tasks};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};
    use veyveytool_pane_system::Waker;

    #[test]
    fn a_task_goes_on_when_its_job_is_done() {
        let tasks = Tasks::new(Waker::default());
        let said = Rc::new(Cell::new(0));
        let to = said.clone();
        tasks.start(async move {
            to.set(1);
            BackgroundExecutor.timer(Duration::from_millis(20)).await;
            let sum = BackgroundExecutor.spawn(async { 40 + 2 }).await;
            to.set(sum);
        });
        tasks.poll();
        assert_eq!(said.get(), 1);
        let start = Instant::now();
        while said.get() != 42 {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
            tasks.poll();
        }
    }
}
