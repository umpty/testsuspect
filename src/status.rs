use std::io::{self, IsTerminal, Write};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

const FIRST: Duration = Duration::from_millis(500);
const EVERY: Duration = Duration::from_millis(100);
const WIDTH: usize = 100;

/// A line on stderr that tells what is running, while stderr is a terminal.
pub(crate) struct Status {
    shared: Arc<Mutex<Line>>,
    ticker: Option<(Sender<()>, JoinHandle<()>)>,
}

#[derive(Default)]
struct Line {
    running: Option<(String, Instant)>,
    is_drawn: bool,
}

impl Status {
    pub(crate) fn start(is_wanted: bool) -> Self {
        let shared = Arc::new(Mutex::new(Line::default()));
        let is_dumb = std::env::var_os("TERM").is_none_or(|term| term == "dumb");
        let ticker = (is_wanted && !is_dumb && io::stderr().is_terminal()).then(|| {
            let shared = Arc::clone(&shared);
            let (sender, receiver) = mpsc::channel();
            let thread = Builder::new().spawn(move || {
                let mut pause = FIRST;
                while receiver.recv_timeout(pause) == Err(RecvTimeoutError::Timeout) {
                    lock(&shared).draw();
                    pause = EVERY;
                }
            });
            // The line is a convenience, and the work goes on without it.
            Some((sender, thread.ok()?))
        });
        Self {
            shared,
            ticker: ticker.flatten(),
        }
    }

    pub(crate) fn show(&self, what: String) {
        lock(&self.shared).running = Some((what, Instant::now()));
    }

    /// Writes with the line off the screen.
    pub(crate) fn write<T>(&self, write: impl FnOnce() -> T) -> T {
        let mut line = lock(&self.shared);
        line.erase();
        write()
    }
}

impl Drop for Status {
    fn drop(&mut self) {
        if let Some((sender, thread)) = self.ticker.take() {
            drop(sender);
            // The thread cannot fail in a way that matters after the work is done.
            let _ = thread.join();
        }
        lock(&self.shared).erase();
    }
}

fn lock(line: &Mutex<Line>) -> MutexGuard<'_, Line> {
    line.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Line {
    fn draw(&mut self) {
        let Some((what, since)) = &self.running else {
            return;
        };
        let what: String = what.chars().take(WIDTH).collect();
        let line = format!("\r\x1b[K{what}, {} s", since.elapsed().as_secs());
        self.is_drawn = io::stderr().write_all(line.as_bytes()).is_ok();
    }

    fn erase(&mut self) {
        if self.is_drawn {
            // Without a working stderr there is nothing to clean.
            let _ = io::stderr().write_all(b"\r\x1b[K");
            self.is_drawn = false;
        }
    }
}
