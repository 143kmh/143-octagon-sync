//! Optional UI. Network and history access share the CLI's scoped worker.
use super::{
    discovery, manifest_request, request, updater, valid_token, watch_loop, HistoryDirs, Manifest,
};
use eframe::egui;
#[path = "gui/settings.rs"]
mod settings;
#[path = "gui/theme.rs"]
mod theme;
#[path = "gui/views.rs"]
mod views;
use super::SyncSignal;
use base64::Engine;
use reqwest::{blocking::Client, redirect::Policy};
use serde::Deserialize;
use std::time::SystemTime;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};
#[cfg(windows)]
#[path = "tray.rs"]
mod tray;
#[cfg(target_os = "linux")]
#[path = "tray_linux.rs"]
mod tray;

const SERVICE: &str = "143 Octagon Sync";
const ACCOUNT: &str = "personal-sync-token";
fn vault() -> keyring::Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, ACCOUNT)
}
#[derive(Deserialize)]
struct Avatar {
    key: Option<String>,
    jpeg: Option<String>,
}
fn avatar(client: &Client, token: &str, key: Option<&str>) -> Option<egui::ColorImage> {
    let key = key?;
    let data = request::<Avatar>(client, token, &serde_json::json!({"action":"avatar"})).ok()?;
    if data.key.as_deref() != Some(key) {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.jpeg?)
        .ok()?;
    if bytes.len() > 65536 {
        return None;
    }
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(256);
    limits.max_image_height = Some(256);
    limits.max_alloc = Some(2 * 1024 * 1024);
    reader.limits(limits);
    let rgba = reader.decode().ok()?.into_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        rgba.as_raw(),
    ))
}

enum Event {
    Line(String),
    Connected {
        token: String,
        manifest: Manifest,
        saved: bool,
        grant: Option<settings::Grant>,
        relay: bool,
        manual: bool,
    },
    Manifest(Manifest),
    Finished,
    InvalidToken,
    BootNetworkRetry {
        rate_limited: bool,
    },
    Signal(SyncSignal, SystemTime),
}
struct App {
    heading_font: egui::FontFamily,
    ru: bool,
    pending: Option<usize>,
    last_sent: Option<SystemTime>,
    network_lost: bool,
    notice: Option<String>,
    scanned: bool,
    operation: &'static str,
    wake: Option<egui::Context>,
    preferences: settings::Preferences,
    preferences_path: Option<PathBuf>,
    token_saved: bool,
    resume_enabled: bool,
    resume_pending: bool,
    boot_retry: Option<Instant>,
    boot_attempt: u8,
    background_phase: u8,
    background_hidden: bool,
    background_silent: bool,
    avatar_rx: Option<mpsc::Receiver<(String, Option<egui::ColorImage>)>>,
    avatar_requested: Option<String>,
    #[cfg(windows)]
    startup: bool,
    relay: bool,
    offline: bool,
    mod_root: Option<PathBuf>,
    remove_confirm: bool,
    folder: Option<PathBuf>,
    candidates: Vec<PathBuf>,
    scanning: Option<mpsc::Receiver<Vec<PathBuf>>>,
    token_input: String,
    token: Option<String>,
    remember: bool,
    consent: bool,
    manifest: Option<Manifest>,
    avatar: Option<egui::TextureHandle>,
    log: VecDeque<String>,
    receiver: Option<mpsc::Receiver<Event>>,
    stop: Arc<AtomicBool>,
    syncing: bool,
    stopping: bool,
    updates: updater::Updates,
    #[cfg(any(windows, target_os = "linux"))]
    tray: Option<tray::Tray>,
}
impl Default for App {
    fn default() -> Self {
        Self {
            heading_font: egui::FontFamily::Proportional,
            ru: initial_ru(),
            pending: None,
            last_sent: None,
            network_lost: false,
            notice: None,
            scanned: false,
            operation: "",
            wake: None,
            preferences: settings::Preferences::default(),
            preferences_path: None,
            token_saved: false,
            resume_enabled: true,
            resume_pending: false,
            boot_retry: None,
            boot_attempt: 0,
            background_phase: 0,
            background_hidden: false,
            background_silent: false,
            avatar_rx: None,
            avatar_requested: None,
            #[cfg(windows)]
            startup: super::startup::enabled(),
            relay: false,
            offline: false,
            mod_root: None,
            remove_confirm: false,
            folder: None,
            candidates: Vec::new(),
            scanning: None,
            token_input: String::new(),
            token: None,
            remember: true,
            consent: false,
            manifest: None,
            avatar: None,
            log: VecDeque::new(),
            receiver: None,
            stop: Arc::new(AtomicBool::new(false)),
            syncing: false,
            stopping: false,
            updates: updater::Updates::new(),
            #[cfg(any(windows, target_os = "linux"))]
            tray: None,
        }
    }
}
fn initial_ru() -> bool {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(s) = std::env::var(var) {
            if !s.is_empty() && s != "C" && s != "POSIX" {
                return s.starts_with("ru") || s.starts_with("uk");
            }
        }
    }
    true
}
#[derive(Clone)]
struct Notifier {
    tx: mpsc::Sender<Event>,
    ctx: Option<egui::Context>,
}
impl Notifier {
    fn send(&self, e: Event) -> std::result::Result<(), mpsc::SendError<Event>> {
        let r = self.tx.send(e);
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
        r
    }
}
impl App {
    fn channel(&mut self) -> Notifier {
        let (tx, rx) = mpsc::channel();
        self.receiver = Some(rx);
        Notifier {
            tx,
            ctx: self.wake.clone(),
        }
    }
    fn line(&mut self, text: String) {
        if [
            "Connection failed",
            "Fight refresh failed",
            "Stopped:",
            "Install failed:",
            "Removal stopped:",
            "Cannot open",
            "The Normal folder moved",
            "Credential vault unavailable",
            "Could not save token",
            "Disconnected; could not remove",
            "Token revoked",
            "Could not update startup preferences",
            "Windows could not",
        ]
        .iter()
        .any(|p| text.starts_with(p))
        {
            self.notice = Some(text.clone());
        }
        if self.log.len() >= 200 {
            self.log.pop_front();
        }
        self.log.push_back(text);
    }
    fn save_preferences(&mut self) -> bool {
        let success = self
            .preferences_path
            .as_ref()
            .is_some_and(|p| self.preferences.save(p).is_ok());
        if !success {
            self.line(
                "Could not update startup preferences; changes apply to this session only.".into(),
            );
        }
        success
    }
    fn cancel_resume(&mut self, keep_paused: bool) {
        self.resume_pending = false;
        self.boot_retry = None;
        if self.preferences.grant.is_none() {
            return;
        }
        if let Some(grant) = self.preferences.grant.as_mut().filter(|_| keep_paused) {
            grant.running = false;
        } else {
            self.preferences.grant = None;
        }
        if !self.save_preferences() {
            // If replacement failed, best-effort delete the previous grant to
            // prevent automatic uploads the user just asked to stop.
            if let Some(p) = &self.preferences_path {
                let _ = std::fs::remove_file(p);
            }
        }
    }
    fn pause_sync(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.stopping = self.syncing;
        self.cancel_resume(true);
    }
    fn set_relay(&mut self, relay: bool) {
        self.relay = relay;
        super::PRIMARY_FIRST.store(false, Ordering::Relaxed);
        super::USE_RELAY.store(relay, Ordering::Relaxed);
    }
    fn change_relay(&mut self, relay: bool) {
        self.cancel_resume(false);
        self.consent = false;
        self.set_relay(relay);
    }
    fn defer_boot(&mut self, now: Instant, rate_limited: bool) {
        if self.stop.load(Ordering::Relaxed) || !self.preferences.restore_credential {
            return;
        }
        let floor = if rate_limited {
            super::RATE_BACKOFF
        } else {
            Duration::ZERO
        };
        self.boot_retry = Some(now + settings::retry_after(self.boot_attempt).max(floor));
        self.boot_attempt = self.boot_attempt.saturating_add(1);
    }
    fn connect(&mut self, restore: bool, explicit: bool) {
        if self.receiver.is_some() || (restore && !self.preferences.restore_credential) {
            return;
        }
        let boot = restore && !explicit;
        self.boot_retry = None;
        if explicit {
            self.boot_attempt = 0;
        }
        let input = if restore {
            String::new()
        } else {
            std::mem::take(&mut self.token_input)
        };
        let remember = self.remember && self.preferences_path.is_some();
        let preferences = self.preferences.clone();
        let selected_relay = self.relay;
        let tx = self.channel();
        self.syncing = false;
        self.operation = if boot { "boot" } else { "connect" };
        self.notice = None;
        thread::spawn(move || {
            let token = if restore {
                match vault().and_then(|v| v.get_password()) {
                    Ok(s) => s,
                    Err(keyring::Error::NoEntry) => {
                        let _ = tx.send(Event::Line(
                            "No saved token. Paste a token to connect.".into(),
                        ));
                        let _ = tx.send(Event::Finished);
                        return;
                    }
                    Err(_) => {
                        let text = if explicit || preferences.grant.is_some() {
                            "Credential vault unavailable; paste token manually."
                        } else {
                            "No credential vault; manual session available."
                        };
                        let _ = tx.send(Event::Line(text.into()));
                        let _ = tx.send(Event::Finished);
                        return;
                    }
                }
            } else {
                input
            };
            let token = token.trim().to_owned();
            let result = (|| -> super::Result<()> {
                if !valid_token(&token) {
                    return Err("Invalid token format".into());
                }
                let grant = if restore {
                    preferences.grant.filter(|g| g.matches_token(&token))
                } else {
                    None
                };
                // The alternate host only receives the credential when this
                // exact credential was approved for it (or a manual opt-in).
                let relay = if boot {
                    grant.as_ref().is_some_and(|g| g.relay)
                } else {
                    selected_relay
                };
                super::PRIMARY_FIRST.store(false, Ordering::Relaxed);
                super::USE_RELAY.store(relay, Ordering::Relaxed);
                let client = Client::builder()
                    .https_only(true)
                    .redirect(Policy::none())
                    .no_proxy()
                    .timeout(Duration::from_secs(15))
                    .build()?;
                let manifest = request::<Manifest>(&client, &token, &manifest_request(None))?;
                let saved =
                    restore || (remember && vault().and_then(|v| v.set_password(&token)).is_ok());
                let _ = tx.send(Event::Connected {
                    token,
                    manifest,
                    saved,
                    grant,
                    relay,
                    manual: !restore,
                });
                if !restore && remember && !saved {
                    let _ = tx.send(Event::Line(
                        "Could not save token to system vault; session only.".into(),
                    ));
                }
                Ok(())
            })();
            if let Err(e) = result {
                let message = e.to_string();
                if boot && transient_boot_error(&message) {
                    let _ = tx.send(Event::BootNetworkRetry {
                        rate_limited: message.starts_with("HTTP 429"),
                    });
                } else {
                    let _ = tx.send(Event::Line(format!("Connection failed: {message}")));
                    if message.starts_with("HTTP 401")
                        || (restore && message == "Invalid token format")
                    {
                        let _ = tx.send(Event::InvalidToken);
                    }
                }
            }
            let _ = tx.send(Event::Finished);
        });
    }
    fn poll_avatar(&mut self, ctx: &egui::Context, visible: bool) {
        if let Some(Ok((key, image))) = self.avatar_rx.as_ref().map(mpsc::Receiver::try_recv) {
            self.avatar_rx = None;
            if self
                .manifest
                .as_ref()
                .and_then(|m| m.profile.avatar_key.as_ref())
                == Some(&key)
            {
                self.avatar = image
                    .map(|i| ctx.load_texture("steam-avatar", i, egui::TextureOptions::LINEAR));
            }
        }
        if !visible || self.avatar_rx.is_some() {
            return;
        }
        let Some(key) = self
            .manifest
            .as_ref()
            .and_then(|m| m.profile.avatar_key.clone())
        else {
            return;
        };
        let Some(token) = self.token.clone() else {
            return;
        };
        if self.avatar_requested.as_ref() == Some(&key) {
            return;
        }
        self.avatar_requested = Some(key.clone());
        let (tx, rx) = mpsc::channel();
        self.avatar_rx = Some(rx);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let image = Client::builder()
                .https_only(true)
                .redirect(Policy::none())
                .no_proxy()
                .timeout(Duration::from_secs(15))
                .build()
                .ok()
                .and_then(|client| avatar(&client, &token, Some(&key)));
            let _ = tx.send((key, image));
            ctx.request_repaint();
        });
    }
    fn retry_boot(&mut self, ctx: &egui::Context) {
        if let Some(when) = self.boot_retry {
            if Instant::now() >= when && self.receiver.is_none() {
                if self.preferences.restore_credential {
                    self.connect(true, false);
                } else {
                    self.boot_retry = None;
                }
            } else {
                ctx.request_repaint_after(
                    when.saturating_duration_since(Instant::now())
                        .max(Duration::from_millis(50)),
                );
            }
        }
    }
    fn refresh_fights(&mut self) {
        if self.receiver.is_some() {
            return;
        }
        let Some(token) = self.token.clone() else {
            return;
        };
        let tx = self.channel();
        self.operation = "refresh";
        self.notice = None;
        thread::spawn(move || {
            let result = (|| -> super::Result<Manifest> {
                let client = Client::builder()
                    .https_only(true)
                    .redirect(Policy::none())
                    .no_proxy()
                    .timeout(Duration::from_secs(15))
                    .build()?;
                request(&client, &token, &manifest_request(None))
            })();
            match result {
                Ok(m) => {
                    let _ = tx.send(Event::Manifest(m));
                }
                Err(e) => {
                    let _ = tx.send(Event::Line(format!("Fight refresh failed: {e}")));
                    if e.to_string().starts_with("HTTP 401") {
                        let _ = tx.send(Event::InvalidToken);
                    }
                }
            }
            let _ = tx.send(Event::Finished);
        });
    }
    fn find_folders(&mut self, root: Option<PathBuf>) {
        if self.scanning.is_some() {
            return;
        }
        self.cancel_resume(false);
        self.consent = false;
        self.folder = None;
        self.candidates.clear();
        let (tx, rx) = mpsc::channel();
        self.scanning = Some(rx);
        let wake = self.wake.clone();
        thread::spawn(move || {
            let paths = match root {
                Some(root) => discovery::find_from(&root),
                None => discovery::discover(),
            };
            let _ = tx.send(paths);
            if let Some(ctx) = wake {
                ctx.request_repaint();
            }
        });
    }
    fn drain_folders(&mut self) {
        let Some(result) = self.scanning.as_ref().map(|rx| rx.try_recv()) else {
            return;
        };
        match result {
            Ok(paths) => {
                self.scanning = None;
                self.scanned = true;
                match paths.as_slice(){
                    [only]=>self.folder=Some(only.clone()),
                    []=>self.line("Aimbeast Normal folder not found; choose your Steam library or Aimbeast folder.".into()),
                    _=>self.line("Multiple Aimbeast installations found; select the one you use.".into()),
                }
                self.candidates = paths;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.scanning = None;
                self.line("Folder discovery stopped; choose the Steam or Aimbeast folder.".into());
            }
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    fn start(&mut self, resume: bool) {
        if self.receiver.is_some() || !self.consent {
            return;
        }
        let Some(token) = self.token.clone() else {
            return;
        };
        if self.offline {
            let Some(root) = self.mod_root.clone() else {
                return;
            };
            let tx = self.channel();
            self.pending = None;
            self.network_lost = false;
            self.notice = None;
            self.stop.store(false, Ordering::Relaxed);
            let stop = self.stop.clone();
            self.syncing = true;
            self.stopping = false;
            self.line("Offline sync started. Keep this client running while playing.".into());
            thread::spawn(move || {
                let result = super::offline::watch(
                    &root,
                    &token,
                    &stop,
                    |s| {
                        let _ = tx.send(Event::Line(s));
                    },
                    |m| {
                        let _ = tx.send(Event::Manifest(m.clone()));
                    },
                    |sig| {
                        let _ = tx.send(Event::Signal(sig, SystemTime::now()));
                    },
                );
                if let Err(e) = result {
                    let _ = tx.send(Event::Line(format!("Stopped: {e}")));
                    if e.to_string().contains("Token expired or revoked") {
                        let _ = tx.send(Event::InvalidToken);
                    }
                }
                let _ = tx.send(Event::Finished);
            });
            return;
        }
        let Some(folder) = self.folder.clone() else {
            return;
        };
        if discovery::canonical_normal(&folder).as_ref() != Some(&folder) {
            self.cancel_resume(false);
            self.folder = None;
            self.consent = false;
            self.line("The Normal folder moved or changed. Choose it again.".into());
            return;
        }
        let dirs = match HistoryDirs::open(&folder) {
            Ok(d) => d,
            Err(_) => {
                self.line("Cannot open selected directory.".into());
                return;
            }
        };
        self.notice = None;
        if !resume && self.token_saved && self.resume_enabled {
            self.preferences.grant = Some(settings::Grant::new(folder, &token, self.relay));
            self.save_preferences();
        }
        let tx = self.channel();
        let tx2 = tx.clone();
        self.pending = None;
        self.network_lost = false;
        self.stop.store(false, Ordering::Relaxed);
        let stop = Arc::clone(&self.stop);
        self.syncing = true;
        self.stopping = false;
        self.line("Sync started. Only current scenario histories are read.".into());
        thread::spawn(move || {
            let result = watch_loop(
                &dirs,
                None,
                &token,
                &stop,
                |line| {
                    let _ = tx.send(Event::Line(line));
                },
                |m| {
                    let _ = tx2.send(Event::Manifest(m.clone()));
                },
                |sig| {
                    let _ = tx.send(Event::Signal(sig, SystemTime::now()));
                },
            );
            if let Err(e) = result {
                let _ = tx.send(Event::Line(format!("Stopped: {e}")));
                if e.to_string().contains("Token expired or revoked") {
                    let _ = tx.send(Event::InvalidToken);
                }
            }
            let _ = tx.send(Event::Finished);
        });
    }
    fn forget(&mut self) {
        if self.receiver.is_some() {
            return;
        }
        self.token = None;
        self.manifest = None;
        self.avatar = None;
        self.avatar_rx = None;
        self.avatar_requested = None;
        self.token_saved = false;
        self.consent = false;
        self.token_input.clear();
        self.last_sent = None;
        self.pending = None;
        self.network_lost = false;
        self.notice = None;
        self.resume_pending = false;
        self.boot_retry = None;
        self.preferences.restore_credential = false;
        self.preferences.grant = None;
        if self.preferences_path.is_none() {
            self.line("Disconnected; could not remove saved credential. Revoke it on website.".into());
            return;
        }
        self.save_preferences();
        match vault().and_then(|v| v.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => {
                self.line("Disconnected; local credential removed.".into())
            }
            Err(_) => self.line(
                "Disconnected; could not remove saved credential. Revoke it on website.".into(),
            ),
        }
    }
    fn drain(&mut self, _ctx: &egui::Context) {
        let mut events = Vec::new();
        let mut done = false;
        if let Some(rx) = &self.receiver {
            loop {
                match rx.try_recv() {
                    Ok(Event::Finished) => {
                        done = true;
                        break;
                    }
                    Ok(event) => events.push(event),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        done = true;
                        break;
                    }
                }
            }
        }
        for e in events {
            match e {
                Event::Line(s) => self.line(s),
                Event::Signal(sig, at) => match sig {
                    SyncSignal::Queue { pending } => self.pending = pending,
                    SyncSignal::ResultSent => self.last_sent = Some(at),
                    SyncSignal::ConnectionLost => self.network_lost = true,
                    SyncSignal::ConnectionRestored => self.network_lost = false,
                },
                Event::Connected {
                    token,
                    manifest,
                    saved,
                    grant,
                    relay,
                    manual,
                } => {
                    self.token_input.clear();
                    self.last_sent = None;
                    self.pending = None;
                    self.network_lost = false;
                    self.token = Some(token);
                    self.manifest = Some(manifest);
                    self.avatar = None;
                    self.avatar_rx = None;
                    self.avatar_requested = None;
                    self.token_saved = saved;
                    self.relay = relay;
                    self.resume_enabled = true;
                    self.boot_attempt = 0;
                    if manual {
                        self.preferences.restore_credential = saved;
                        self.preferences.grant = None;
                        if !self.save_preferences() && !saved {
                            // A session-only sign-in must not resurrect a pre-existing
                            // credential if saving the local deny marker failed.
                            if !matches!(
                                vault().and_then(|v| v.delete_credential()),
                                Ok(()) | Err(keyring::Error::NoEntry)
                            ) {
                                self.line("Disconnected; could not remove saved credential. Revoke it on website.".into());
                            }
                        }
                    } else if let Some(g) = grant {
                        if let Some(source) = g.approved_source(relay) {
                            self.folder = Some(source);
                            self.candidates.clear();
                            self.scanning = None;
                            self.scanned = true;
                            self.consent = true;
                            self.resume_pending = g.running
                                && self.operation == "boot"
                                && !self.stop.load(Ordering::Relaxed);
                        } else {
                            self.cancel_resume(false);
                            self.line(
                                "The Normal folder moved or changed. Choose it again.".into(),
                            );
                        }
                    } else if self.preferences.grant.is_some() {
                        self.cancel_resume(false);
                    }
                    self.line("Account connected.".into());
                }
                Event::BootNetworkRetry { rate_limited } => {
                    self.defer_boot(Instant::now(), rate_limited)
                }
                Event::Manifest(m) => {
                    if self
                        .manifest
                        .as_ref()
                        .and_then(|x| x.profile.avatar_key.as_ref())
                        != m.profile.avatar_key.as_ref()
                    {
                        self.avatar = None;
                        self.avatar_requested = None;
                    }
                    self.manifest = Some(m);
                }
                Event::InvalidToken => {
                    self.resume_pending = false;
                    self.boot_retry = None;
                    self.preferences.restore_credential = false;
                    self.preferences.grant = None;
                    self.save_preferences();
                    self.token_saved = false;
                    self.avatar_rx = None;
                    self.avatar_requested = None;
                    self.last_sent = None;
                    self.pending = None;
                    self.network_lost = false;
                    self.token = None;
                    self.manifest = None;
                    self.avatar = None;
                    self.consent = false;
                    self.line(
                        "Token revoked or invalid. Generate a new token on the website.".into(),
                    );
                }
                Event::Finished => {}
            }
        }
        if done {
            if self.syncing {
                self.line("Sync stopped; no further uploads.".into());
            }
            self.receiver = None;
            self.syncing = false;
            self.stopping = false;
            self.operation = "";
        }
    }
}
fn transient_boot_error(message: &str) -> bool {
    matches!(
        message,
        "Connection failed" | "Incomplete or oversized server reply"
    ) || message
        .strip_prefix("HTTP ")
        .and_then(|v| v.split_ascii_whitespace().next())
        .and_then(|v| v.parse::<u16>().ok())
        .is_some_and(|code| matches!(code, 408 | 429 | 500..=599))
}
impl Drop for App {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.drain(ctx);
        self.drain_folders();
        let mut opened = false;
        #[cfg(any(windows, target_os = "linux"))]
        if let Some(tray) = &self.tray {
            if tray.quit.swap(false, Ordering::Relaxed) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            opened = tray.show.swap(false, Ordering::Relaxed);
        }
        if opened {
            self.background_phase = 0;
            self.background_hidden = false;
            self.background_silent = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if self.stop.load(Ordering::Relaxed)
            && !self.stopping
            && (self.syncing
                || self.resume_pending
                || self.boot_retry.is_some()
                || (!self.syncing && self.preferences.grant.as_ref().is_some_and(|g| g.running)))
        {
            self.pause_sync();
        }
        self.retry_boot(ctx);
        if self.resume_pending && self.receiver.is_none() && !self.updates.busy() {
            self.resume_pending = false;
            self.start(true);
        }
        self.updates.poll(ctx);
        if self.updates.should_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.background_phase != 0 {
            // eframe 0.31 unconditionally maps the root after its first paint.
            // Use its second frame to restore the intended unmapped/minimized state.
            let second_frame = self.background_phase == 2;
            self.background_phase = if second_frame { 0 } else { 2 };
            if !second_frame || !self.background_hidden {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
            if second_frame && self.background_hidden {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            } else if !second_frame {
                ctx.request_repaint();
            }
            return;
        }
        let (minimized, focused) = ctx.input(|i| {
            (
                i.viewport().minimized == Some(true),
                i.viewport().focused == Some(true),
            )
        });
        if focused && !minimized && !self.background_hidden {
            self.background_silent = false;
        }
        if self.background_hidden
            && self.receiver.is_none()
            && self.boot_retry.is_none()
            && !self.syncing
        {
            // If setup is incomplete, remain reachable even if tray registration
            // succeeded before the desktop notification host was ready.
            self.background_hidden = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            return;
        }
        let visible = !(self.background_hidden || minimized || self.background_silent);
        self.poll_avatar(ctx, visible);
        if visible {
            self.dashboard(ctx);
        }
    }
}
pub fn launch(background: bool) -> eframe::Result<()> {
    let pref_path = settings::preferences_path();
    let lock = pref_path.as_deref().map(settings::lock_desktop).transpose();
    // Only one desktop owns the persisted approval and keyring. A second
    // startup is a no-op; the existing window is reachable from the tray or
    // taskbar. If the profile is unwritable, only a manual session is possible.
    let (_profile_lock, pref_path) = match lock {
        Ok(lease) => (lease, pref_path),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(()),
        Err(_) => (None, None),
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([610.0, 700.0])
            .with_min_inner_size([440.0, 460.0])
            .with_active(!background)
            .with_visible(!background),
        ..Default::default()
    };
    eframe::run_native(
        "143 Octagon Sync",
        options,
        Box::new(move |cc| {
            let mut app = App::default();
            app.heading_font = theme::install(&cc.egui_ctx);
            app.wake = Some(cc.egui_ctx.clone());
            app.preferences_path = pref_path;
            if app.preferences_path.is_none() {
                app.preferences.restore_credential = false;
                app.remember = false;
                app.line("Could not update startup preferences; manual session only.".into());
            }
            if let Some(path) = &app.preferences_path {
                match settings::Preferences::load(path) {
                    Ok(s) => app.preferences = s,
                    Err(_) => {
                        app.preferences.restore_credential = false;
                        app.line("Could not update startup preferences; reconnect manually to reset them.".into());
                    }
                }
            }
            #[cfg(any(windows, target_os = "linux"))]
            match tray::Tray::new(&cc.egui_ctx, app.stop.clone()) {
                Ok(t) => app.tray = Some(t),
                Err(_) => app.line("Notification area unavailable; normal window mode.".into()),
            }
            if background {
                app.background_phase = 1;
                app.background_silent = true;
                // Windows' successful shell registration supplies a recoverable icon.
                // Linux StatusNotifierItem creation alone does not guarantee a visible host.
                #[cfg(windows)]
                {
                    app.background_hidden = app.tray.is_some();
                }
            }
            // Scan only if we don't have a known approved source; after an
            // unavailable saved source is discovered, let the user choose again.
            if app.preferences.grant.is_none() {
                app.find_folders(None);
            }
            app.connect(true, false);
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn retries_transient_boot_errors_but_not_revocation_or_invalid_format() {
        for msg in [
            "Connection failed",
            "HTTP 429 Too Many Requests",
            "HTTP 503 Service Unavailable",
        ] {
            assert!(transient_boot_error(msg));
        }
        for msg in [
            "HTTP 401 Unauthorized",
            "HTTP 403 Forbidden",
            "Invalid token format",
            "Invalid server reply",
        ] {
            assert!(!transient_boot_error(msg));
        }
        assert_eq!(settings::retry_after(0), Duration::from_secs(3));
        assert_eq!(settings::retry_after(255), Duration::from_secs(96));
        let mut app = App::default();
        let now = Instant::now();
        app.defer_boot(now, true);
        assert!(app.boot_retry.unwrap().duration_since(now) >= super::super::RATE_BACKOFF);
        app.pause_sync();
        app.defer_boot(now, false);
        assert!(app.boot_retry.is_none());
    }
}
