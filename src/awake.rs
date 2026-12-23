//! Keeping the screen on while a page scrolls by itself. Nothing else asks for
//! it: during the usual reading, a key or the pointer moves often enough.

/// The screen stays on until this is dropped.
#[derive(Debug)]
pub struct Awake {
    #[cfg(target_os = "linux")]
    held: Option<(zbus::Connection, u32)>,
}

/// `None` when the system has no such service: the screen follows its usual
/// rule then.
pub async fn stay_awake() -> Option<Awake> {
    #[cfg(target_os = "linux")]
    match session::ask().await {
        Ok(awake) => return Some(awake),
        Err(error) => tracing::info!("the screen can turn off: {error}"),
    }
    None
}

#[cfg(target_os = "linux")]
mod session {
    use super::Awake;
    use std::time::Duration;
    use zbus::proxy;

    const PATIENCE: Duration = Duration::from_secs(5);

    #[proxy(
        interface = "org.freedesktop.ScreenSaver",
        default_service = "org.freedesktop.ScreenSaver",
        default_path = "/org/freedesktop/ScreenSaver",
        gen_blocking = false
    )]
    trait ScreenSaver {
        fn inhibit(&self, program: &str, reason: &str) -> zbus::Result<u32>;

        #[zbus(name = "UnInhibit")]
        fn uninhibit(&self, cookie: u32) -> zbus::Result<()>;
    }

    pub async fn ask() -> zbus::Result<Awake> {
        let connection = zbus::connection::Builder::session()?
            .method_timeout(PATIENCE)
            .build()
            .await?;
        ask_through(connection).await
    }

    pub async fn ask_through(connection: zbus::Connection) -> zbus::Result<Awake> {
        let service = ScreenSaverProxy::new(&connection).await?;
        let reason = crate::i18n::t("awake_reason");
        let cookie = service.inhibit(crate::NAME, reason).await?;
        Ok(Awake {
            held: Some((connection, cookie)),
        })
    }

    impl Drop for Awake {
        fn drop(&mut self) {
            let Some((connection, cookie)) = self.held.take() else {
                return;
            };
            // The service also forgets the request when the connection closes,
            // which is what happens if the program dies.
            std::thread::spawn(move || {
                zbus::block_on(async {
                    let released = async {
                        let service = ScreenSaverProxy::new(&connection).await?;
                        service.uninhibit(cookie).await
                    };
                    if let Err(error) = released.await {
                        tracing::info!("the screen was not released: {error}");
                    }
                    let _ = connection.close().await;
                });
            });
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::io::{BufRead, BufReader, stdin};
        use std::process::{Child, Command, Stdio};
        use std::sync::mpsc::{Sender, channel};

        /// Answers like the service of a desktop.
        struct Desktop(Sender<String>);

        #[zbus::interface(name = "org.freedesktop.ScreenSaver")]
        impl Desktop {
            fn inhibit(&self, program: &str, reason: &str) -> u32 {
                assert!(!reason.is_empty());
                let _ = self.0.send(format!("held by {program}"));
                42
            }

            #[zbus(name = "UnInhibit")]
            fn uninhibit(&self, cookie: u32) {
                let _ = self.0.send(format!("released {cookie}"));
            }
        }

        /// The two ends of a private line: no bus of the session is touched.
        fn line(desktop: Option<Desktop>) -> (zbus::Connection, zbus::Connection) {
            use zbus::connection::Builder;

            let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
            let id = zbus::Guid::generate();
            zbus::block_on(async {
                let theirs = Builder::async_io_unix_stream(theirs)
                    .server(id)
                    .unwrap()
                    .p2p();
                let theirs = match desktop {
                    Some(desktop) => theirs
                        .serve_at("/org/freedesktop/ScreenSaver", desktop)
                        .unwrap(),
                    None => theirs,
                };
                let ours = Builder::async_io_unix_stream(ours)
                    .method_timeout(Duration::from_millis(500))
                    .p2p();
                let (theirs, ours) = iced::futures::join!(theirs.build(), ours.build());
                (theirs.unwrap(), ours.unwrap())
            })
        }

        #[test]
        fn the_screen_is_held_and_released() {
            let (said, heard) = channel();
            let (_desktop, ours) = line(Some(Desktop(said)));
            let awake = zbus::block_on(ask_through(ours)).unwrap();
            let next = || heard.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(next(), format!("held by {}", crate::NAME));
            drop(awake);
            assert_eq!(next(), "released 42");
        }

        /// Ends the program with the test.
        struct Running(Child);

        impl Drop for Running {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        /// The way through a real bus, which is one of the test: this same test
        /// is started again as the program whose session it is.
        #[test]
        fn the_service_is_found_on_the_bus_of_the_session() {
            const NAME: &str = "the_service_is_found_on_the_bus_of_the_session";
            const INSIDE: &str = "LEVOIRE_TEST_INSIDE_A_SESSION";
            if std::env::var_os(INSIDE).is_some() {
                drop(zbus::block_on(ask()).unwrap());
                // Until the other end has heard it.
                let _ = stdin().read_line(&mut String::new());
                return;
            }
            let folder = tempfile::tempdir().unwrap();
            let config = folder.path().join("bus.conf");
            let rules = format!(
                "<busconfig><type>session</type><listen>unix:dir={}</listen>
                <policy context='default'><allow send_destination='*' eavesdrop='true'/>
                <allow eavesdrop='true'/><allow own='*'/></policy>
                </busconfig>",
                folder.path().display()
            );
            std::fs::write(&config, rules).unwrap();
            let bus = Command::new("dbus-daemon")
                .args(["--nofork", "--nopidfile", "--print-address"])
                .arg(format!("--config-file={}", config.display()))
                .stdout(Stdio::piped())
                .spawn();
            let Ok(mut bus) = bus.map(Running) else {
                eprintln!("not tried: dbus-daemon is not installed");
                return;
            };
            let mut address = String::new();
            let mut said = BufReader::new(bus.0.stdout.take().unwrap());
            said.read_line(&mut address).unwrap();
            let address = address.trim();

            let (said, heard) = channel();
            let _desktop = zbus::block_on(async {
                zbus::connection::Builder::address(address)?
                    .method_timeout(Duration::from_secs(10))
                    .serve_at("/org/freedesktop/ScreenSaver", Desktop(said))?
                    .name("org.freedesktop.ScreenSaver")?
                    .build()
                    .await
            })
            .unwrap();
            let path = format!("{}::{NAME}", module_path!());
            let path = path.split_once("::").unwrap().1;
            let mut program = Running(
                Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", path, "--nocapture"])
                    .env("DBUS_SESSION_BUS_ADDRESS", address)
                    .env(INSIDE, "1")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .spawn()
                    .unwrap(),
            );
            let next = || heard.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(next(), format!("held by {}", crate::NAME));
            assert_eq!(next(), "released 42");
            drop(program.0.stdin.take());
            assert!(program.0.wait().unwrap().success());
        }

        /// Nothing answers at the other end.
        #[test]
        fn a_desktop_without_the_service_is_an_error() {
            let (_desktop, ours) = line(None);
            assert!(zbus::block_on(ask_through(ours)).is_err());
        }
    }
}
