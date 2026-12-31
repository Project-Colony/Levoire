//! The open file, seen from Levoire: the process that reads it, started when it is
//! needed, ended when it hangs, takes too much or answers something else.

use super::line::{Answer, Broken, Facts, Line, Order};
use super::{Entry, Link, Text, WORKER};
use crate::archive::BookError;
use crate::picture::PageError;
use std::collections::HashSet;
use std::fmt;
use std::fs::File;
use std::io;
use std::ops::Range;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// How long a page can take. The usual one takes a few milliseconds.
const LIMIT: Duration = Duration::from_secs(20);
/// The file is not read any more after so many ends of its process, in so long.
const DEATHS: usize = 3;
const DEATHS_WITHIN: Duration = Duration::from_mins(1);
/// The process starts again when it has more than this in memory, besides the
/// file.
const HEAVY: u64 = 1 << 30;
/// The largest file, which its process has in memory.
const LARGEST: u64 = 2 << 30;
/// The most pixels asked for at once.
const MOST_BYTES: usize = 512 << 20;
/// What waits while pages are drawn for the window looks again after this.
const TURN: Duration = Duration::from_millis(2);

/// An open PDF. Its clones share one process, which ends with the last of them.
#[derive(Clone)]
pub struct Pdf(Arc<Inner>);

struct Inner {
    file: File,
    size: u64,
    /// Asked once, and only kept here: the process can have to start again.
    password: String,
    is_locked: bool,
    facts: Facts,
    program: fn() -> Command,
    limit: Duration,
    /// Held while the process answers.
    worker: Mutex<Option<Worker>>,
    /// Never held for long: the window asks for it too.
    record: Mutex<Record>,
    /// How many pages wait to be drawn, which goes before the search.
    drawing: AtomicUsize,
}

/// What the file did to its processes.
#[derive(Default)]
struct Record {
    /// When the last processes ended by accident.
    deaths: Vec<Instant>,
    /// The pages that ended one.
    bad: HashSet<usize>,
    is_refused: bool,
}

struct Worker {
    child: Child,
    line: Line,
}

/// Why there is no answer.
enum Trouble {
    /// The process ended because of this order.
    Broken,
    /// It cannot start, or the file is not the one that was opened.
    Lost,
}

impl fmt::Debug for Pdf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Pdf({} pages)", self.0.facts.sizes.len())
    }
}

impl Pdf {
    /// `password` is empty until it is asked for.
    pub fn open(file: File, password: &str) -> Result<Self, BookError> {
        Self::open_with(file, password, itself, LIMIT)
    }

    pub(super) fn open_with(
        file: File,
        password: &str,
        program: fn() -> Command,
        limit: Duration,
    ) -> Result<Self, BookError> {
        let size = file.metadata()?.len();
        if size > LARGEST {
            return Err(BookError::TooLarge);
        }
        let mut record = Record::default();
        loop {
            let mut worker = Worker::start(program, &file)?;
            match worker.open(password, limit) {
                Ok((answer, is_locked)) => {
                    let facts = match answer {
                        Answer::Opened(facts) => facts,
                        Answer::Locked if is_locked => return Err(BookError::WrongPassword),
                        Answer::Locked => return Err(BookError::Locked),
                        Answer::TooLarge => return Err(BookError::TooLarge),
                        _ => return Err(BookError::Damaged),
                    };
                    if facts.sizes.is_empty() || facts.marks.len() != facts.sizes.len() {
                        return Err(BookError::Damaged);
                    }
                    return Ok(Self(Arc::new(Inner {
                        file,
                        size,
                        password: password.to_string(),
                        is_locked,
                        facts,
                        program,
                        limit,
                        worker: Mutex::new(Some(worker)),
                        record: Mutex::new(record),
                        drawing: AtomicUsize::new(0),
                    })));
                }
                Err(broken) => {
                    tracing::warn!("a PDF ended the process that opens it: {broken:?}");
                    // Waiting as long again would give the same.
                    if record.died() || broken == Broken::Hung {
                        return Err(BookError::Dangerous);
                    }
                }
            }
        }
    }

    pub fn page_count(&self) -> usize {
        self.0.facts.sizes.len()
    }

    /// The width and the height of a page, in points.
    pub fn size(&self, page: usize) -> (f32, f32) {
        self.0.facts.sizes[page]
    }

    pub fn mark(&self, page: usize) -> (u32, u64) {
        self.0.facts.marks[page]
    }

    pub fn contents(&self) -> &[Entry] {
        &self.0.facts.contents
    }

    /// Whether it opened with a password. Nothing of it is written on the disk.
    pub fn is_locked(&self) -> bool {
        self.0.is_locked
    }

    /// Some rows of a page drawn `width` by `height`, in RGBA.
    pub fn draw(
        &self,
        page: usize,
        (width, height): (u32, u32),
        rows: Range<u32>,
    ) -> Result<Vec<u8>, PageError> {
        let count = rows.end.saturating_sub(rows.start);
        let bytes = 4 * width as usize * count as usize;
        let short = u16::try_from(width).ok();
        let Some(width) = short.filter(|_| bytes > 0 && bytes <= MOST_BYTES) else {
            return Err(PageError::TooLarge);
        };
        let order = Order::Draw {
            page,
            width,
            height,
            rows: (rows.start, rows.end),
        };
        self.0.drawing.fetch_add(1, Ordering::Relaxed);
        let answer = self.ask(page, &order, bytes);
        self.0.drawing.fetch_sub(1, Ordering::Relaxed);
        match answer? {
            (Answer::Drawn(_), pixels) => Ok(pixels),
            _ => Err(PageError::Damaged),
        }
    }

    pub fn links(&self, page: usize) -> Result<Vec<Link>, PageError> {
        match self.ask(page, &Order::Links(page), 0)? {
            (Answer::Links(links), _) => Ok(links),
            _ => Err(PageError::Damaged),
        }
    }

    /// The words of a page, once nobody waits for a drawing.
    pub fn words(&self, page: usize) -> Result<Text, PageError> {
        while self.0.drawing.load(Ordering::Relaxed) > 0 {
            thread::sleep(TURN);
        }
        match self.ask(page, &Order::Words(page), 0)? {
            (Answer::Words(text), _) if text.places.len() == text.text.chars().count() => Ok(text),
            _ => Err(PageError::Damaged),
        }
    }

    /// Whether a page of it ended the process. What can wait is not done then: only
    /// the pages that the reader looks at can have the whole file refused.
    pub fn is_fragile(&self) -> bool {
        !self.0.record().deaths.is_empty()
    }

    /// Tries again the pages that ended the process: the reader asks for it.
    pub fn forgive(&self) {
        *self.0.record() = Record::default();
    }

    fn ask(
        &self,
        page: usize,
        order: &Order,
        pixels: usize,
    ) -> Result<(Answer, Vec<u8>), PageError> {
        let worker = self.0.worker.lock();
        let mut worker = worker.unwrap_or_else(PoisonError::into_inner);
        self.0.record().allows(page)?;
        self.0
            .ask(&mut worker, order, pixels)
            .map_err(|trouble| match trouble {
                Trouble::Broken => {
                    tracing::warn!("page {} ended the process that draws it", page + 1);
                    let mut record = self.0.record();
                    record.bad.insert(page);
                    if record.died() {
                        PageError::Refused
                    } else {
                        PageError::Dangerous
                    }
                }
                Trouble::Lost => PageError::Damaged,
            })
    }
}

impl Inner {
    fn record(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ask(
        &self,
        worker: &mut Option<Worker>,
        order: &Order,
        pixels: usize,
    ) -> Result<(Answer, Vec<u8>), Trouble> {
        if worker.is_none() {
            *worker = Some(self.start_again()?);
        }
        let open = worker.as_mut().ok_or(Trouble::Lost)?;
        match open.line.ask(order, pixels, self.limit) {
            Ok((reply, drawn)) => {
                if reply.memory > HEAVY + self.size {
                    tracing::info!("the process of a PDF is heavy, and starts again");
                    *worker = None;
                }
                Ok((reply.answer, drawn))
            }
            Err(broken) => {
                tracing::warn!("the process of a PDF is ended: {broken:?}");
                *worker = None;
                Err(Trouble::Broken)
            }
        }
    }

    /// Another process for the same file.
    fn start_again(&self) -> Result<Worker, Trouble> {
        let mut worker = Worker::start(self.program, &self.file).map_err(|error| {
            tracing::warn!("cannot start the process of a PDF: {error}");
            Trouble::Lost
        })?;
        match worker.open(&self.password, self.limit) {
            Ok((Answer::Opened(facts), _)) if facts == self.facts => Ok(worker),
            // It is being written again. Its new version comes by another way.
            _ => Err(Trouble::Lost),
        }
    }
}

impl Record {
    fn allows(&self, page: usize) -> Result<(), PageError> {
        if self.is_refused {
            Err(PageError::Refused)
        } else if self.bad.contains(&page) {
            Err(PageError::Dangerous)
        } else {
            Ok(())
        }
    }

    /// The process ended by accident. Whether that was once too often.
    fn died(&mut self) -> bool {
        let now = Instant::now();
        self.deaths
            .retain(|death| now.duration_since(*death) < DEATHS_WITHIN);
        self.deaths.push(now);
        self.is_refused = self.deaths.len() >= DEATHS;
        self.is_refused
    }
}

impl Worker {
    fn start(program: fn() -> Command, file: &File) -> io::Result<Self> {
        let (ours, theirs) = UnixStream::pair()?;
        let mut command = program();
        command
            .stdin(file.try_clone()?)
            .stdout(OwnedFd::from(theirs))
            .stderr(Stdio::null());
        Ok(Self {
            child: spawn(command)?,
            line: Line::new(ours),
        })
    }
}

impl Worker {
    /// Opens the file, with the password only if it asks for one. The second value
    /// says whether it did.
    fn open(&mut self, password: &str, limit: Duration) -> Result<(Answer, bool), Broken> {
        let mut ask = |password: &str| {
            let password = password.to_string();
            let (reply, _) = self.line.ask(&Order::Open { password }, 0, limit)?;
            Ok(reply.answer)
        };
        match ask("")? {
            Answer::Locked if !password.is_empty() => Ok((ask(password)?, true)),
            answer => Ok((answer, false)),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Levoire itself, also when its file was replaced by another version.
fn itself() -> Command {
    let mut command = Command::new("/proc/self/exe");
    command.arg(WORKER);
    command
}

/// Linux ends the process with the thread that started it, and those that open
/// books come and go. This one stays.
fn spawn(command: Command) -> io::Result<Child> {
    type Asked = (Command, mpsc::Sender<io::Result<Child>>);
    static STARTER: LazyLock<mpsc::Sender<Asked>> = LazyLock::new(|| {
        let (sender, asked) = mpsc::channel::<Asked>();
        thread::spawn(move || {
            for (mut command, answer) in asked {
                let _ = answer.send(command.spawn());
            }
        });
        sender
    });
    let (sender, answer) = mpsc::channel();
    STARTER.send((command, sender)).map_err(io::Error::other)?;
    answer.recv().map_err(io::Error::other)?
}

#[cfg(test)]
#[path = "tests.rs"]
pub mod tests;
