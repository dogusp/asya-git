//! A session bus of the test's own, and stand-ins for the desktop on it. Nothing here reaches the user's bus, keyring or trash: every program
//! gets a clean environment with its folders in the test's own, and nothing can be started by a call.
//!
//! Needs the packages `dbus-daemon` and `gnome-keyring`.

#![allow(
    clippy::used_underscore_binding,
    clippy::needless_pass_by_value,
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    reason = "the interfaces of the desktop say what these functions take"
)]

use std::{
    collections::HashMap,
    io::{BufRead as _, BufReader, Write as _},
    os::{fd::AsRawFd as _, unix::fs::PermissionsExt as _},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

use rustix::fs::OFlags;
use zbus::{Connection, OwnedFd, OwnedVariant, interface, message::Header, names::BusName};

use super::portal;

const CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir=FOLDER</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

const KEYRING: &str = "org.freedesktop.secrets";

pub(crate) struct TestBus {
    daemon: Child,
    services: Vec<Child>,
    pub(crate) address: String,
    folder: tempfile::TempDir,
}

impl TestBus {
    pub(crate) async fn start() -> Self {
        let folder = tempfile::tempdir().unwrap();
        for name in ["bus", "home", "data", "config", "cache", "run"] {
            std::fs::create_dir(folder.path().join(name)).unwrap();
        }
        std::fs::set_permissions(folder.path().join("run"), std::fs::Permissions::from_mode(0o700)).unwrap();
        let config = folder.path().join("bus.conf");
        std::fs::write(&config, CONFIG.replace("FOLDER", folder.path().join("bus").to_str().unwrap())).unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--nopidfile", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon runs (package dbus-daemon)");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let address = address.trim().to_owned();
        assert!(address.starts_with("unix:"), "the bus said {address:?}");
        Self { daemon, services: Vec::new(), address, folder }
    }

    /// With a real GNOME Keyring, unlocked.
    pub(crate) async fn with_keyring() -> Self {
        let mut bus = Self::start().await;
        bus.start_keyring().await;
        bus
    }

    pub(crate) async fn start_keyring(&mut self) {
        let at = |name: &str| self.folder.path().join(name);
        let mut keyring = Command::new("gnome-keyring-daemon")
            .args(["--foreground", "--components=secrets", "--unlock"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", at("home"))
            .env("XDG_DATA_HOME", at("data"))
            .env("XDG_CONFIG_HOME", at("config"))
            .env("XDG_CACHE_HOME", at("cache"))
            .env("XDG_RUNTIME_DIR", at("run"))
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("gnome-keyring-daemon runs (package gnome-keyring)");
        // The password of the test's own keyring, then the end.
        keyring.stdin.take().unwrap().write_all(b"made up").unwrap();
        self.services.push(keyring);
        self.wait_for(KEYRING, true).await;
    }

    pub(crate) async fn stop_services(&mut self) {
        for mut service in self.services.drain(..) {
            service.kill().unwrap();
            service.wait().unwrap();
        }
        self.wait_for(KEYRING, false).await;
    }

    async fn wait_for(&self, name: &'static str, is_there: bool) {
        let bus = self.connect().await;
        let daemon = zbus::fdo::DBusProxy::new(&bus).await.unwrap();
        let name = BusName::try_from(name).unwrap();
        for _ in 0..300 {
            if daemon.name_has_owner(name.clone()).await.unwrap() == is_there {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{name} did not come or go");
    }

    pub(crate) async fn connect(&self) -> Connection {
        zbus::connection::Builder::address(self.address.as_str()).build().await.unwrap()
    }
}

impl Drop for TestBus {
    fn drop(&mut self) {
        for child in self.services.iter_mut().chain([&mut self.daemon]) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// One call that the stand-in got.
#[derive(Debug)]
pub(crate) struct Call {
    pub(crate) method: &'static str,
    /// The address, or the path that the open file has.
    pub(crate) what: String,
    pub(crate) options: HashMap<String, OwnedVariant>,
}

#[derive(Default)]
struct Told {
    calls: Vec<Call>,
    answer: Option<u32>,
}

/// A stand-in for the desktop portal's parts for links, files and the trash. It says yes until told otherwise.
pub(crate) struct FakePortal {
    told: Arc<Mutex<Told>>,
    _bus: Connection,
}

impl FakePortal {
    pub(crate) async fn on(bus: &TestBus) -> Self {
        let told = Arc::new(Mutex::new(Told::default()));
        let connection = zbus::connection::Builder::address(bus.address.as_str())
            .serve_at(portal::PATH, OpenUri(Arc::clone(&told)))
            .serve_at(portal::PATH, Trash(Arc::clone(&told)))
            .name(portal::NAME)
            .build()
            .await
            .unwrap();
        Self { told, _bus: connection }
    }

    /// What it answers from now on, in the number of the part that is asked.
    pub(crate) fn answer(&self, answer: u32) {
        self.told.lock().unwrap().answer = Some(answer);
    }

    /// The calls since this was last asked.
    pub(crate) fn calls(&self) -> Vec<Call> {
        std::mem::take(&mut self.told.lock().unwrap().calls)
    }
}

fn path_of(file: &OwnedFd) -> String {
    let link = Path::new("/proc/self/fd").join(file.as_raw_fd().to_string());
    std::fs::read_link(link).unwrap().to_str().unwrap().to_owned()
}

struct OpenUri(Arc<Mutex<Told>>);

impl OpenUri {
    /// Answers as the portal does: with a signal at the address that the caller can work out before.
    async fn take(
        &self,
        method: &'static str,
        what: String,
        options: HashMap<String, OwnedVariant>,
        header: &Header<'_>,
        bus: &Connection,
    ) -> zbus::OwnedObjectPath {
        let caller = header.sender().unwrap().to_owned();
        let token: String = options["handle_token"].try_clone().unwrap().try_into().unwrap();
        let path = format!("{}/request/{}/{token}", portal::PATH, caller.as_str().trim_start_matches(':').replace('.', "_"));
        let answer = {
            let mut told = self.0.lock().unwrap();
            told.calls.push(Call { method, what, options });
            told.answer.unwrap_or(0)
        };
        let nothing: HashMap<String, OwnedVariant> = HashMap::new();
        bus.emit_signal(Some(&caller), path.as_str(), "org.freedesktop.portal.Request", "Response", &(answer, nothing)).await.unwrap();
        zbus::OwnedObjectPath::try_from(path).unwrap()
    }
}

#[interface(name = "org.freedesktop.portal.OpenURI")]
impl OpenUri {
    #[zbus(name = "OpenURI")]
    async fn open_uri(
        &self,
        _window: String,
        address: String,
        options: HashMap<String, OwnedVariant>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> zbus::OwnedObjectPath {
        self.take("OpenURI", address, options, &header, bus).await
    }

    async fn open_file(
        &self,
        _window: String,
        file: OwnedFd,
        options: HashMap<String, OwnedVariant>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> zbus::OwnedObjectPath {
        self.take("OpenFile", path_of(&file), options, &header, bus).await
    }

    async fn open_directory(
        &self,
        _window: String,
        file: OwnedFd,
        options: HashMap<String, OwnedVariant>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] bus: &Connection,
    ) -> zbus::OwnedObjectPath {
        self.take("OpenDirectory", path_of(&file), options, &header, bus).await
    }
}

struct Trash(Arc<Mutex<Told>>);

#[interface(name = "org.freedesktop.portal.Trash")]
impl Trash {
    async fn trash_file(&self, file: OwnedFd) -> u32 {
        // As in the portal's own `xdp-app-info.c` and `trash.c`: 0 for what it does not take.
        let flags = rustix::fs::fcntl_getfl(&file).unwrap();
        let is_taken = if flags.contains(OFlags::PATH) { !flags.contains(OFlags::NOFOLLOW) } else { flags.contains(OFlags::RDWR) };
        if !is_taken {
            return 0;
        }
        let mut told = self.0.lock().unwrap();
        told.calls.push(Call { method: "TrashFile", what: path_of(&file), options: HashMap::new() });
        told.answer.unwrap_or(1)
    }
}
