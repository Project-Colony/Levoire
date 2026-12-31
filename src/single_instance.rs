//! One window for each session: a file opened from a terminal or a file manager
//! goes to the Levoire that is already there.
//!
//! The first one holds a lock and listens on a socket next to it. The next ones
//! send it their file and end. On Windows each launch opens its own window.

use std::path::PathBuf;
#[cfg(unix)]
pub use unix::claim;

/// What a launch asks from the Levoire already open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Nothing more than coming to the front, or asking for it.
    Show,
    Open(PathBuf),
    /// Going on with the last book, at its place.
    Resume,
}

pub enum Claim {
    /// This is the only one, or there is no way to know.
    First(Option<Requests>),
    /// Another one took the request.
    #[cfg_attr(not(unix), expect(dead_code, reason = "each launch is alone there"))]
    Sent,
}

/// What the later launches ask for. To keep for as long as the program runs.
pub struct Requests {
    /// Released by the system even when the program crashes.
    #[cfg(unix)]
    _lock: std::fs::File,
    pub receiver: iced::futures::channel::mpsc::UnboundedReceiver<Request>,
}

#[cfg(not(unix))]
pub fn claim(_request: &Request) -> Claim {
    Claim::First(None)
}

#[cfg(unix)]
mod unix {
    use super::{Claim, Request, Requests};
    use iced::futures::channel::mpsc::unbounded;
    use std::ffi::OsString;
    use std::fs::{self, File};
    use std::io::{self, Read, Write};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::thread;
    use std::time::{Duration, Instant};

    /// The longest path the system accepts, and then some.
    const LONGEST_REQUEST: u64 = 16 * 1024;
    /// What is sent for [`Request::Resume`]. A path always starts with a slash.
    const RESUME: &[u8] = b"resume";
    /// How long the other side has to answer.
    const PATIENCE: Duration = Duration::from_secs(2);
    /// How long between two tries, while the other one starts or ends.
    const BETWEEN_TRIES: Duration = Duration::from_millis(20);

    /// Takes the place of the only Levoire of this session, or hands `request`
    /// to the one that has it.
    pub fn claim(request: &Request) -> Claim {
        match folder().map(|folder| claim_in(&folder, request)) {
            Some(Ok(claim)) => claim,
            Some(Err(error)) => {
                tracing::warn!("cannot look for another window: {error}");
                Claim::First(None)
            }
            None => Claim::First(None),
        }
    }

    /// A folder that only this user can read. The one for temporary files is
    /// such a folder on macOS, but not elsewhere.
    fn folder() -> Option<PathBuf> {
        if cfg!(target_os = "macos") {
            Some(std::env::temp_dir())
        } else {
            std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
        }
    }

    fn claim_in(folder: &Path, request: &Request) -> io::Result<Claim> {
        let lock = File::create(folder.join("levoire.lock"))?;
        let socket = folder.join("levoire.sock");
        let start = Instant::now();
        while lock.try_lock().is_err() {
            if send(&socket, request).is_ok() {
                return Ok(Claim::Sent);
            }
            // The other one has the lock a moment before it listens. If it never
            // answers, a second window is better than nothing.
            if start.elapsed() > PATIENCE {
                return Ok(Claim::First(None));
            }
            thread::sleep(BETWEEN_TRIES);
        }

        // Left by a Levoire that did not end well.
        let _ = fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket)?;
        let (sender, receiver) = unbounded();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                match receive(stream) {
                    Ok(request) => {
                        if sender.unbounded_send(request).is_err() {
                            return;
                        }
                    }
                    Err(error) => tracing::warn!("request not understood: {error}"),
                }
            }
        });
        Ok(Claim::First(Some(Requests {
            _lock: lock,
            receiver,
        })))
    }

    fn send(socket: &Path, request: &Request) -> io::Result<()> {
        let mut stream = UnixStream::connect(socket)?;
        stream.set_write_timeout(Some(PATIENCE))?;
        match request {
            Request::Show => {}
            // The other one does not run in the same folder.
            Request::Open(path) => {
                stream.write_all(std::path::absolute(path)?.as_os_str().as_bytes())?;
            }
            Request::Resume => stream.write_all(RESUME)?,
        }
        stream.shutdown(std::net::Shutdown::Write)
    }

    fn receive(stream: UnixStream) -> io::Result<Request> {
        // macOS refuses it once the other side has closed. All it said is there then,
        // and nothing can wait.
        let _ = stream.set_read_timeout(Some(PATIENCE));
        let mut path = Vec::new();
        stream.take(LONGEST_REQUEST).read_to_end(&mut path)?;
        Ok(if path.is_empty() {
            Request::Show
        } else if path == RESUME {
            Request::Resume
        } else {
            Request::Open(OsString::from_vec(path).into())
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use iced::futures::StreamExt;
        use iced::futures::executor::block_on;

        #[test]
        fn the_second_launch_hands_its_file_to_the_first() {
            let folder = tempfile::tempdir().unwrap();
            let claim = |request| claim_in(folder.path(), &request).unwrap();

            // A socket left by a crash does not stop the next start.
            fs::write(folder.path().join("levoire.sock"), "").unwrap();
            let Claim::First(Some(mut first)) = claim(Request::Show) else {
                panic!("nothing else runs");
            };
            let name = OsString::from_vec(b"/books/\xff.cbz".to_vec());
            assert!(matches!(
                claim(Request::Open(name.clone().into())),
                Claim::Sent
            ));
            assert!(matches!(claim(Request::Show), Claim::Sent));
            assert!(matches!(claim(Request::Resume), Claim::Sent));

            let requests = block_on(first.receiver.by_ref().take(3).collect::<Vec<_>>());
            let sent = [Request::Open(name.into()), Request::Show, Request::Resume];
            assert_eq!(requests, sent);

            drop(first);
            assert!(matches!(claim(Request::Show), Claim::First(Some(_))));
        }

        #[test]
        fn two_launches_at_once_give_one_window() {
            for _ in 0..50 {
                let folder = tempfile::tempdir().unwrap();
                let start = std::sync::Barrier::new(2);
                let launch = || {
                    start.wait();
                    claim_in(folder.path(), &Request::Show).unwrap()
                };
                let (one, two) = thread::scope(|scope| {
                    let two = scope.spawn(launch);
                    (launch(), two.join().unwrap())
                });
                let windows = [&one, &two]
                    .into_iter()
                    .filter(|claim| matches!(claim, Claim::First(_)));
                assert_eq!(windows.count(), 1);
            }
        }
    }
}
