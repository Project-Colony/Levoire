//! The process that reads one PDF file. It has no window, no path and no
//! network. Its input is the open file, its output the line to Levoire, and it
//! ends with it.

use super::contents::Contents;
use super::line::{Answer, END, Facts, Order, Reply};
use super::words;
use hayro::hayro_interpret::hayro_syntax::object::{Array, Stream};
use hayro::hayro_interpret::hayro_syntax::page::Page;
use hayro::hayro_interpret::hayro_syntax::{DecryptionError, LoadPdfError, Pdf, PdfData};
use hayro::hayro_interpret::{InterpreterSettings, TransformExt};
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings, render_into};
use rustix::process::{Resource, Rlimit, Signal, setrlimit};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::os::unix::fs::FileExt;
use std::os::unix::net::UnixStream;
use std::panic::{self, AssertUnwindSafe};
use std::process::ExitCode;
use std::thread;

/// The most memory it can ask for, besides the size of the file.
const MEMORY: u64 = 2 << 30;
/// What was made for the pages before is dropped above this.
const KEPT: u64 = 400 << 20;
/// A file can have objects inside of each other, many times.
const STACK: usize = 64 << 20;
/// The most pages.
const MOST_PAGES: usize = 20_000;
/// The sides of a page, in points. The format itself stops at 14,400.
const SIDES: (f32, f32) = (1.0, 100_000.0);
/// The most a page can be longer than wide, or wider than long.
const LONGEST: f32 = 100.0;

pub fn run() -> ExitCode {
    let work = thread::Builder::new().stack_size(STACK).spawn(serve);
    match work.map(thread::JoinHandle::join) {
        Ok(Ok(Ok(()))) => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

fn serve() -> io::Result<()> {
    let file = File::from(io::stdin().as_fd().try_clone_to_owned()?);
    let line = UnixStream::from(io::stdout().as_fd().try_clone_to_owned()?);
    let size = file.metadata()?.len();
    set_limits(size)?;
    // Whole, or a program that writes the file again would end this one.
    let mut bytes = vec![0; usize::try_from(size).map_err(io::Error::other)?];
    file.read_exact_at(&mut bytes, 0)?;
    drop(file);

    let mut line = Line {
        orders: BufReader::new(line.try_clone()?),
        answers: line,
    };
    let data = PdfData::from(bytes);
    // Until the password is the right one.
    while let Some(order) = line.next()? {
        let Order::Open { password } = order else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        let opened = guarded(|| Pdf::new_with_password(data.clone(), &password));
        let refused = match opened {
            Some(Ok(pdf)) if pdf.pages().len() > MOST_PAGES => Answer::TooLarge,
            Some(Ok(pdf)) if !pdf.pages().is_empty() => return answer_all(&pdf, &mut line),
            Some(Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected))) => {
                Answer::Locked
            }
            _ => Answer::Damaged,
        };
        line.answer(refused, &[])?;
    }
    Ok(())
}

/// Before the first byte of the file is looked at.
fn set_limits(size: u64) -> io::Result<()> {
    let limit = |most| Rlimit {
        current: Some(most),
        maximum: Some(most),
    };
    setrlimit(Resource::As, limit(MEMORY + size))?;
    // What was in the memory stays out of the disk.
    setrlimit(Resource::Core, limit(0))?;
    rustix::process::set_parent_process_death_signal(Some(Signal::KILL))?;
    Ok(())
}

struct Line {
    orders: BufReader<UnixStream>,
    answers: UnixStream,
}

impl Line {
    /// `None` once Levoire has closed its end.
    fn next(&mut self) -> io::Result<Option<Order>> {
        let mut words = String::new();
        if self.orders.read_line(&mut words)? == 0 {
            return Ok(None);
        }
        Ok(Some(serde_json::from_str(&words)?))
    }

    fn answer(&mut self, answer: Answer, pixels: &[u8]) -> io::Result<()> {
        let memory = memory();
        let has_pixels = matches!(answer, Answer::Drawn(_));
        let mut words = serde_json::to_vec(&Reply { answer, memory })?;
        words.push(b'\n');
        self.answers.write_all(&words)?;
        if has_pixels {
            self.answers.write_all(pixels)?;
            self.answers.write_all(&[END])?;
        }
        Ok(())
    }
}

/// What the process has in memory now, in bytes.
fn memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let kilobytes = line.and_then(|line| line.trim().strip_suffix(" kB"));
    kilobytes
        .and_then(|kilobytes| kilobytes.parse::<u64>().ok())
        .unwrap_or(0)
        * 1024
}

/// A panic only loses what was asked.
fn guarded<T>(work: impl FnOnce() -> T) -> Option<T> {
    panic::catch_unwind(AssertUnwindSafe(work)).ok()
}

fn answer_all(pdf: &Pdf, line: &mut Line) -> io::Result<()> {
    let pages = pdf.pages();
    let contents = guarded(|| Contents::new(pdf));
    let facts = Facts {
        sizes: pages.iter().map(size).collect(),
        marks: pages
            .iter()
            .map(|page| guarded(|| mark(page)).unwrap_or_default())
            .collect(),
        contents: contents
            .as_ref()
            .and_then(|contents| guarded(|| contents.entries()))
            .unwrap_or_default(),
    };
    line.answer(Answer::Opened(facts), &[])?;

    let settings = InterpreterSettings::default();
    let mut cache = RenderCache::new();
    while let Some(order) = line.next()? {
        let mut pixels = Vec::new();
        let answer = guarded(|| match order {
            Order::Draw {
                page,
                width,
                height,
                rows,
            } => {
                pixels = draw(pages.get(page)?, &cache, &settings, (width, height), rows)?;
                Some(Answer::Drawn(pixels.len()))
            }
            Order::Links(page) => {
                let links = contents.as_ref()?.links(pages.get(page)?);
                Some(Answer::Links(links))
            }
            Order::Words(page) => {
                let words = words::of(pages.get(page)?, &settings);
                Some(Answer::Words(words))
            }
            Order::Open { .. } => None,
        });
        if answer.is_none() || memory() > KEPT + pdf.data().as_ref().len() as u64 {
            cache = RenderCache::new();
        }
        line.answer(answer.flatten().unwrap_or(Answer::Failed), &pixels)?;
    }
    Ok(())
}

/// The size of a page in points, always one that can be laid out.
fn size(page: &Page<'_>) -> (f32, f32) {
    let (width, height) = page.render_dimensions();
    let sound = |side: f32| {
        if side.is_finite() {
            side.clamp(SIDES.0, SIDES.1)
        } else {
            SIDES.0
        }
    };
    let (width, height) = (sound(width), sound(height));
    (width.max(height / LONGEST), height.max(width / LONGEST))
}

/// What tells a page from the others: its drawing and its pictures, as they are
/// in the file. That is quick, and enough: a page that did not change is written
/// the same way again.
fn mark(page: &Page<'_>) -> (u32, u64) {
    let mut hash = crc32fast::Hasher::new();
    let mut size = 0;
    let mut add = |stream: &Stream<'_>| {
        let bytes = stream.raw_data();
        hash.update(&bytes);
        size += bytes.len() as u64;
    };
    if let Some(stream) = page.raw().get::<Stream<'_>>("Contents") {
        add(&stream);
    } else if let Some(streams) = page.raw().get::<Array<'_>>("Contents") {
        streams
            .filter_iter::<Stream<'_>>()
            .for_each(|stream| add(&stream));
    }
    let pictures = &page.resources().x_objects;
    let mut names: Vec<_> = pictures.keys().collect();
    names.sort_by(|left, right| left.as_ref().cmp(right.as_ref()));
    for name in names {
        if let Some(picture) = pictures.get::<Stream<'_>>(name.as_ref()) {
            add(&picture);
        }
    }
    (hash.finalize(), size)
}

/// Some rows of a page on white paper, in RGBA.
fn draw<'a>(
    page: &'a Page<'a>,
    cache: &RenderCache<'a>,
    settings: &InterpreterSettings,
    (width, height): (u16, u32),
    (from, to): (u32, u32),
) -> Option<Vec<u8>> {
    let rows = u16::try_from(to.checked_sub(from)?).ok()?;
    if width == 0 || rows == 0 || to > height {
        return None;
    }
    let (page_width, page_height) = page.render_dimensions();
    let place = Affine::translate((0.0, -f64::from(from)))
        * Affine::scale_non_uniform(
            f64::from(width) / f64::from(page_width),
            f64::from(height) / f64::from(page_height),
        )
        * page.initial_transform(true).to_kurbo();
    let mut context = RenderContext::new(width, rows);
    let look = RenderSettings::default();
    render_into(page, cache, settings, &look, &mut context, place);
    context.flush();
    let mut pixels = Pixmap::new(width, rows);
    context.render_with(
        &mut pixels,
        &mut Resources::default(),
        RasterizerSettings {
            target_init: TargetInit::Clear(WHITE),
            ..Default::default()
        },
    );
    Some(pixels.data_as_u8_slice().to_vec())
}
