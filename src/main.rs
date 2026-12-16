#![windows_subsystem = "windows"]

mod downloader;
mod events;
mod lyrics;
mod placement;
mod update;

use downloader::Downloader;
use events::Events;
use lyrics::{Lyrics, Track};
use placement::Placement;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, SystemTime},
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget},
    platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows},
    window::{Fullscreen, Icon, Theme, Window, WindowBuilder},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND},
        Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute},
        System::Threading::CreateMutexW,
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{HSTRING, w},
};
use update::Update;
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, http::Uri};

const HOME: &str = "https://music.youtube.com/";
// Both web views share one browser process, which requires identical arguments
// No HTTP/3: library downloads were faster over TCP with two merged internet connections (about 0.6 against 0.4 MB/s)
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI --disable-quic";

/// Remembered between runs in state.json
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct State {
    main: Option<Placement>,
    lyrics: Option<Placement>,
    lyrics_open: bool,
    lyrics_pinned: bool,
    lyrics_font: i32,
    theme: String,
    /// Page colour of the theme as #rrggbb, so the windows open in it before the page has loaded
    background: String,
    downloads: bool,
    mini: Option<Placement>,
    mini_open: bool,
    last: Option<Last>,
    /// Reopen the last song at the start
    resume: bool,
    /// Keep playing when the main window is closed
    stay: bool,
    shortcuts: bool,
    language: Language,
}

#[derive(Serialize, Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Language {
    #[default]
    En,
    Tr,
}

/// The song that was playing last
#[derive(Serialize, Deserialize, Default)]
struct Last {
    id: String,
    list: String,
    position: f64,
}

impl Last {
    fn address(&self) -> Option<String> {
        let plain = |text: &str| text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let list = if self.list.is_empty() { String::new() } else { format!("&list={}", self.list) };
        (!self.id.is_empty() && plain(&self.id) && plain(&self.list))
            .then(|| format!("{HOME}watch?v={}{list}&t={}", self.id, self.position as u32))
    }
}

impl Default for State {
    fn default() -> Self {
        State {
            main: None,
            lyrics: None,
            lyrics_open: false,
            lyrics_pinned: false,
            lyrics_font: 24,
            theme: String::new(),
            background: "#030303".into(),
            downloads: false,
            mini: None,
            mini_open: false,
            last: None,
            resume: true,
            stay: false,
            shortcuts: false,
            language: Language::En,
        }
    }
}

enum Message {
    Page(String),
    Lyrics(String),
    Fetched(String, Result<Lyrics, String>),
    /// Process id of the downloader and the line it wrote, or nothing once it has ended
    Downloader(u32, Option<String>),
    FromMini(String),
    Show,
    Mini,
    Do(Action),
    Quit,
    Update(Update),
    /// Whether the new version is in place
    Installed(bool),
}

/// What the player can be told from outside the page
#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Action {
    Toggle,
    Next,
    Previous,
    Like,
    Louder,
    Quieter,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum FromPage {
    Ready,
    Toggle,
    Fullscreen { on: bool },
    Theme { name: String, background: String },
    Mini,
    /// A switch in the settings
    Set { name: Switch, on: bool },
    Language { name: Language },
    Sleep { minutes: i32 },
    Font { step: i32 },
    Update,
    /// A command from the buttons of the downloader
    Download { command: String },
    Sync(Sync),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Switch {
    Resume,
    Background,
    Autostart,
    Shortcuts,
    Downloads,
}

#[derive(Deserialize, Default, Clone)]
struct Sync {
    id: String,
    title: String,
    artist: String,
    list: String,
    art: String,
    liked: bool,
    duration: f64,
    position: f64,
    playing: bool,
    rate: f64,
    ad: bool,
}

/// Sleep timer. Minutes: 0 is off, -1 is the end of the song, which the page watches for
#[derive(Serialize, Default)]
struct Sleep {
    minutes: i32,
    /// Milliseconds since 1970, as JavaScript counts them
    until: u64,
}

impl Sleep {
    fn new(minutes: i32, now: u64) -> Self {
        Sleep { minutes, until: now + minutes.max(0) as u64 * 60_000 }
    }

    fn is_over(&self, now: u64) -> bool {
        self.minutes > 0 && now >= self.until
    }
}

fn milliseconds() -> u64 {
    SystemTime::UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() as u64
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum FromLyrics {
    Ready,
    Retry,
    Pin,
    Font { step: i32 },
    Seek { seconds: f64 },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum FromMini {
    Ready,
    Do { action: Action },
    Seek { seconds: f64 },
    Drag,
    Main,
    Close,
}

/// The web view is declared first so it is dropped before its window
struct Pane {
    view: WebView,
    window: Window,
}

struct App {
    main: Pane,
    lyrics: Option<Pane>,
    mini: Option<Pane>,
    /// The main window has been on screen. Started with Windows, it waits behind the tray icon
    on_screen: bool,
    events: Option<Events>,
    /// Shortcuts that another program uses
    taken: Vec<&'static str>,
    sleep: Sleep,
    update: Option<Update>,
    /// "", "busy" or "failed"
    updating: &'static str,
    downloader: Option<Downloader>,
    download_failed: bool,
    web: WebContext,
    proxy: EventLoopProxy<Message>,
    folder: PathBuf,
    state: State,
    now: Sync,
    /// What the lyrics window shows: "idle", "loading", "ad", ... or the lyrics themselves
    shown: Value,
    /// Track the lyrics were requested for, shared with the lookup threads so skipped songs are not looked up
    wanted: Arc<Mutex<String>>,
}

fn main() {
    let argument = env::args().nth(1).unwrap_or_default();
    // Held until the process ends. After an update the old program needs a moment to end
    let mut tries = if argument == "--wait" { 100 } else { 1 };
    loop {
        let instance = unsafe { CreateMutexW(None, false, w!("ytm-rust-single-instance")) };
        if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            break;
        }
        tries -= 1;
        if tries == 0 {
            return events::show_running();
        }
        let _ = instance.map(|handle| unsafe { CloseHandle(handle) });
        thread::sleep(Duration::from_millis(100));
    }
    update::remove_old();

    let folder = PathBuf::from(env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA is not set")).join("ytm-rust");
    let state: State = fs::read_to_string(folder.join("state.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();

    let event_loop = EventLoopBuilder::<Message>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let mut web = WebContext::new(Some(folder.join("browser")));

    let colour = parse_colour(&state.background).unwrap_or_default();
    let window = base_window("YouTube Music", "ytm-rust-main", LogicalSize::new(1280.0, 800.0)).build(&event_loop);
    let window = window.expect("the main window could not be created");
    paint(&window, colour);
    let ipc = event_loop.create_proxy();
    let last = state.last.as_ref().filter(|_| state.resume).and_then(Last::address);
    let script = format!(
        "{{ const START_PAUSED = {}, SETTINGS_CSS = {}, PAGE_CSS = {};\n{} }}",
        last.is_some(),
        json!(concat!(include_str!("themes.css"), include_str!("settings.css"))),
        json!(include_str!("page.css")),
        include_str!("page.js")
    );
    let view = base_view(&mut web, colour)
        .with_url(last.as_deref().unwrap_or(HOME))
        .with_initialization_script(script)
        .with_ipc_handler(move |request| {
            if request.uri().host() == Some("music.youtube.com") {
                let _ = ipc.send_event(Message::Page(request.into_body()));
            }
        })
        .with_navigation_handler(|url| {
            let inside = stays_inside(&url);
            if !inside {
                open_in_browser(&url);
            }
            inside
        })
        .with_new_window_req_handler(|url, _| {
            open_in_browser(&url);
            NewWindowResponse::Deny
        })
        .build(&window)
        .expect("WebView2 could not be started");
    let events = Events::new(event_loop.create_proxy());
    let hidden = argument == "--hidden" && events.is_some();

    let mut app = App {
        main: Pane { view, window },
        lyrics: None,
        mini: None,
        on_screen: false,
        events,
        taken: Vec::new(),
        sleep: Sleep::default(),
        update: None,
        updating: "",
        downloader: None,
        download_failed: false,
        web,
        proxy,
        folder,
        now: Sync::default(),
        shown: json!({ "type": "idle" }),
        wanted: Arc::default(),
        state,
    };
    if let Some(events) = &app.events {
        events.set_turkish(app.state.language == Language::Tr);
        events.show_icon(app.state.stay || hidden);
        app.taken = events.set_shortcuts(app.state.shortcuts);
    }
    if !hidden {
        app.show_main();
        if app.state.lyrics_open {
            app.open_lyrics(&event_loop);
        }
        if app.state.mini_open {
            app.open_mini(&event_loop);
        }
    }
    if app.state.downloads {
        app.start_downloader();
    }
    let proxy = app.proxy.clone();
    thread::spawn(move || update::find().map(|update| proxy.send_event(Message::Update(update))));
    let mut app = Some(app);

    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        let Some(running) = app.as_mut() else { return };
        match event {
            Event::UserEvent(Message::Page(text)) => running.on_page(&text, target),
            Event::UserEvent(Message::Lyrics(text)) => running.on_lyrics(&text),
            Event::UserEvent(Message::Downloader(id, line)) => running.on_downloader(id, line),
            Event::UserEvent(Message::Fetched(id, result)) => running.on_fetched(&id, result),
            Event::UserEvent(Message::FromMini(text)) => running.on_mini(&text),
            Event::UserEvent(Message::Show) => running.show_main(),
            Event::UserEvent(Message::Mini) => running.toggle_mini(target),
            Event::UserEvent(Message::Do(action)) => running.play(action),
            Event::UserEvent(Message::Update(update)) => {
                running.update = Some(update);
                running.send_settings();
            }
            Event::UserEvent(Message::Installed(false)) => {
                running.updating = "failed";
                running.send_settings();
            }
            Event::UserEvent(message @ (Message::Quit | Message::Installed(_))) => {
                running.save();
                app = None; // closes the browser cleanly before the process exits
                if let Message::Installed(_) = message {
                    update::restart();
                }
                *flow = ControlFlow::Exit;
            }
            Event::WindowEvent { window_id, event, .. } => {
                match event {
                    WindowEvent::CloseRequested if window_id == running.main.window.id() => {
                        if running.state.stay && running.events.is_some() {
                            running.save();
                            running.main.window.set_visible(false);
                        } else {
                            let _ = running.proxy.send_event(Message::Quit);
                        }
                    }
                    WindowEvent::CloseRequested if running.mini.as_ref().is_some_and(|mini| mini.window.id() == window_id) => {
                        running.close_mini();
                    }
                    WindowEvent::CloseRequested => running.close_lyrics(),
                    WindowEvent::Focused(true) => {
                        for pane in running.panes() {
                            placement::ensure_visible(pane.window.hwnd());
                        }
                    }
                    // Also saved here so a Windows shutdown does not lose the position
                    WindowEvent::Focused(false) => running.save(),
                    _ => {}
                }
            }
            _ => {}
        }
    })
}

impl App {
    fn on_page(&mut self, text: &str, target: &EventLoopWindowTarget<Message>) {
        match serde_json::from_str(text) {
            Ok(FromPage::Ready) => {
                self.send_settings();
                self.add_download_buttons();
            }
            Ok(FromPage::Set { name, on }) => {
                match name {
                    Switch::Resume => self.state.resume = on,
                    Switch::Background => {
                        self.state.stay = on;
                        self.events.as_ref().inspect(|events| events.show_icon(on));
                    }
                    Switch::Autostart => update::start_with_windows(on),
                    Switch::Shortcuts => {
                        self.state.shortcuts = on;
                        self.taken = self.events.as_ref().map(|events| events.set_shortcuts(on)).unwrap_or_default();
                    }
                    Switch::Downloads => {
                        self.state.downloads = on;
                        self.download_failed = false;
                        if on {
                            self.start_downloader();
                        } else {
                            // Dropping it closes its input: it finishes the running downloads and ends
                            self.downloader = None;
                            self.run_in_page("window.__ytmdDlStop?.()");
                        }
                    }
                }
                self.save();
                self.send_settings();
            }
            Ok(FromPage::Language { name }) => {
                self.state.language = name;
                self.events.as_ref().inspect(|events| events.set_turkish(name == Language::Tr));
                for (pane, title) in [(&self.lyrics, self.lyrics_title()), (&self.mini, self.mini_title())] {
                    pane.as_ref().inspect(|pane| pane.window.set_title(title));
                }
                self.save();
                self.send_settings();
                self.send_options();
                self.send_now();
            }
            Ok(FromPage::Sleep { minutes }) => {
                self.sleep = Sleep::new(minutes, milliseconds());
                self.send_settings();
            }
            Ok(FromPage::Font { step }) => self.change_font(step),
            Ok(FromPage::Update) => {
                let Some(update) = self.update.clone().filter(|_| self.updating != "busy") else { return };
                self.updating = "busy";
                self.send_settings();
                let proxy = self.proxy.clone();
                thread::spawn(move || proxy.send_event(Message::Installed(update::install(&update).is_ok())));
            }
            Ok(FromPage::Mini) => self.toggle_mini(target),
            Ok(FromPage::Download { command }) => {
                if let Some(downloader) = &mut self.downloader {
                    downloader.send(&command);
                }
            }
            Ok(FromPage::Toggle) if self.lyrics.is_some() => self.close_lyrics(),
            Ok(FromPage::Toggle) => self.open_lyrics(target),
            Ok(FromPage::Fullscreen { on }) => {
                self.main.window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
            }
            Ok(FromPage::Theme { name, background }) => {
                let Some(colour) = parse_colour(&background) else { return };
                for pane in self.panes() {
                    paint(&pane.window, colour);
                }
                (self.state.theme, self.state.background) = (name, background);
                self.save();
                self.send_options();
                self.send_now();
            }
            Ok(FromPage::Sync(now)) => self.on_sync(now),
            Err(_) => {}
        }
    }

    fn on_sync(&mut self, now: Sync) {
        let time = milliseconds();
        if self.sleep.is_over(time) {
            // Reports stop while nothing plays: hours after the end the user is starting a song on purpose
            if time - self.sleep.until < 60_000 {
                self.run_in_page("document.getElementById('movie_player')?.pauseVideo()");
            }
            self.sleep = Sleep::default();
            self.send_settings();
        }
        let changed = now.id != self.now.id || now.playing != self.now.playing;
        // Only while playing: a song that is still loading reports position 0
        if now.playing && !now.ad {
            self.state.last = Some(Last { id: now.id.clone(), list: now.list.clone(), position: now.position });
        }
        self.now = now;
        if changed {
            self.save();
        }
        self.refresh();
        self.send_now();
    }

    fn on_mini(&mut self, text: &str) {
        match serde_json::from_str(text) {
            Ok(FromMini::Ready) => self.send_now(),
            Ok(FromMini::Do { action }) => self.play(action),
            Ok(FromMini::Seek { seconds }) => self.seek(seconds),
            Ok(FromMini::Drag) => {
                let _ = self.mini.as_ref().map(|mini| mini.window.drag_window());
            }
            Ok(FromMini::Main) => self.show_main(),
            Ok(FromMini::Close) => self.close_mini(),
            Err(_) => {}
        }
    }

    fn panes(&self) -> impl Iterator<Item = &Pane> {
        // A window that was never on screen has no place to keep
        let main = self.on_screen.then_some(&self.main);
        [main, self.lyrics.as_ref(), self.mini.as_ref()].into_iter().flatten()
    }

    fn show_main(&mut self) {
        let window = &self.main.window;
        if !self.on_screen {
            self.on_screen = true;
            return show(window, self.state.main);
        }
        window.set_visible(true);
        window.set_minimized(false);
        // It may already have the focus on a monitor that is gone, then no focus event brings it back
        placement::ensure_visible(window.hwnd());
        window.set_focus();
    }

    fn play(&self, action: Action) {
        self.run_in_page(&format!("window.ytmRustPlay?.({})", json!(action)));
    }

    fn seek(&self, seconds: f64) {
        self.run_in_page(&format!("document.getElementById('movie_player')?.seekTo({seconds}, true)"));
    }

    fn change_font(&mut self, step: i32) {
        self.state.lyrics_font = (self.state.lyrics_font + step).clamp(14, 48);
        self.send_options();
        self.send_settings();
    }

    fn start_downloader(&mut self) {
        self.downloader = Downloader::start(self.proxy.clone());
        self.download_failed = self.downloader.is_none();
    }

    fn on_downloader(&mut self, id: u32, line: Option<String>) {
        // One that was switched off can still be finishing its downloads
        let Some(downloader) = self.downloader.as_mut().filter(|downloader| downloader.id == id) else { return };
        let Some(line) = line else {
            self.downloader = None;
            self.run_in_page("window.__ytmdDlStop?.()");
            self.download_failed = true;
            return self.send_settings();
        };
        let Ok(mut message) = serde_json::from_str::<Value>(&line) else { return };
        if let Value::String(script) = message["script"].take() {
            downloader.script = script;
            self.add_download_buttons();
        } else {
            self.run_in_page(&format!("window.__ytmdDlReceiveState?.({})", message["state"]));
        }
    }

    fn add_download_buttons(&self) {
        let Some(downloader) = self.downloader.as_ref().filter(|downloader| !downloader.script.is_empty()) else { return };
        self.run_in_page(&format!(
            "if (location.hostname === 'music.youtube.com') {{ window.__ytmdDownloaderBridge = command => window.ipc.postMessage(JSON.stringify({{ kind: 'download', command }}));\n{} }}",
            downloader.script
        ));
    }

    fn send_settings(&self) {
        let settings = json!({
            "version": env!("CARGO_PKG_VERSION"),
            "language": self.state.language,
            "resume": self.state.resume,
            "background": self.state.stay,
            "autostart": update::starts_with_windows(),
            "shortcuts": self.state.shortcuts,
            "taken": self.taken,
            "downloads": Downloader::installed().then_some(self.downloader.is_some()),
            "failed": self.download_failed,
            "sleep": self.sleep,
            "font": self.state.lyrics_font,
            "update": self.update.as_ref().map(|update| &update.version),
            "updating": self.updating,
        });
        self.run_in_page(&format!("window.ytmRustSettings?.({settings})"));
    }

    fn run_in_page(&self, script: &str) {
        let _ = self.main.view.evaluate_script(script);
    }

    fn on_lyrics(&mut self, text: &str) {
        match serde_json::from_str(text) {
            Ok(FromLyrics::Ready) => {
                self.send_options();
                self.call("setLyrics", &self.shown);
                self.refresh();
            }
            Ok(FromLyrics::Retry) => {
                self.wanted.lock().unwrap().clear();
                self.refresh();
            }
            Ok(FromLyrics::Pin) => {
                self.state.lyrics_pinned = !self.state.lyrics_pinned;
                if let Some(pane) = &self.lyrics {
                    pane.window.set_always_on_top(self.state.lyrics_pinned);
                }
                self.send_options();
            }
            Ok(FromLyrics::Font { step }) => self.change_font(step),
            Ok(FromLyrics::Seek { seconds }) => self.seek(seconds),
            Err(_) => {}
        }
    }

    /// Sends the player clock to the lyrics window and looks up lyrics when the song changed.
    fn refresh(&mut self) {
        if self.lyrics.is_none() || self.now.id.is_empty() {
            return;
        }
        if self.now.ad {
            self.wanted.lock().unwrap().clear();
            return self.show_lyrics(json!({ "type": "ad" }));
        }
        self.call("setTrack", &json!({ "title": self.now.title, "artist": self.now.artist }));
        self.call(
            "setClock",
            &json!({ "position": self.now.position, "playing": self.now.playing, "rate": self.now.rate }),
        );

        // The first events of a song can arrive before its title and length
        let complete = !self.now.title.is_empty() && self.now.duration > 0.0;
        if !complete || *self.wanted.lock().unwrap() == self.now.id {
            return;
        }
        *self.wanted.lock().unwrap() = self.now.id.clone();
        self.show_lyrics(json!({ "type": "loading" }));

        let track = Track {
            video_id: self.now.id.clone(),
            title: self.now.title.clone(),
            artist: self.now.artist.clone(),
            duration_seconds: self.now.duration,
        };
        let (wanted, proxy, cache) = (self.wanted.clone(), self.proxy.clone(), self.folder.join("lyrics"));
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(250));
            if *wanted.lock().unwrap() == track.video_id {
                let result = lyrics::get(&track, &cache);
                let _ = proxy.send_event(Message::Fetched(track.video_id, result));
            }
        });
    }

    fn on_fetched(&mut self, id: &str, result: Result<Lyrics, String>) {
        if *self.wanted.lock().unwrap() != id {
            return;
        }
        self.show_lyrics(match result {
            Ok(lyrics) => json!(lyrics),
            Err(_) => json!({ "type": "error" }),
        });
    }

    fn show_lyrics(&mut self, value: Value) {
        if self.shown != value {
            self.call("setLyrics", &value);
            self.shown = value;
        }
    }

    fn send_options(&self) {
        self.call(
            "setOptions",
            &json!({ "font": self.state.lyrics_font, "pinned": self.state.lyrics_pinned, "theme": self.state.theme, "language": self.state.language }),
        );
    }

    fn call(&self, function: &str, argument: &Value) {
        if let Some(pane) = &self.lyrics {
            let _ = pane.view.evaluate_script(&format!("window.{function}?.({argument})"));
        }
    }

    fn open_lyrics(&mut self, target: &EventLoopWindowTarget<Message>) {
        let window = base_window(self.lyrics_title(), "ytm-rust-lyrics", LogicalSize::new(420.0, 720.0))
            .with_always_on_top(self.state.lyrics_pinned)
            .build(target);
        let Ok(window) = window else { return };
        let colour = parse_colour(&self.state.background).unwrap_or_default();
        paint(&window, colour);
        let ipc = self.proxy.clone();
        let view = base_view(&mut self.web, colour)
            .with_html(include_str!("lyrics.html").replace("/*themes.css*/", include_str!("themes.css")))
            .with_navigation_handler(|url| url.starts_with("data:") || url.starts_with("about:"))
            .with_ipc_handler(move |request| {
                let _ = ipc.send_event(Message::Lyrics(request.into_body()));
            })
            .build(&window);
        let Ok(view) = view else { return };
        show(&window, self.state.lyrics);
        self.lyrics = Some(Pane { view, window });
        self.state.lyrics_open = true;
    }

    fn close_lyrics(&mut self) {
        self.save();
        self.lyrics = None;
        self.state.lyrics_open = false;
        self.save();
    }

    fn lyrics_title(&self) -> &'static str {
        if self.state.language == Language::Tr { "Şarkı sözleri" } else { "Lyrics" }
    }

    fn mini_title(&self) -> &'static str {
        if self.state.language == Language::Tr { "Mini oynatıcı" } else { "Mini player" }
    }

    fn send_now(&self) {
        if let Some(mini) = &self.mini {
            let now = json!({
                "title": self.now.title,
                "artist": self.now.artist,
                "art": self.now.art,
                "liked": self.now.liked,
                "playing": self.now.playing,
                "position": self.now.position,
                "duration": self.now.duration,
                "theme": self.state.theme,
                "language": self.state.language,
            });
            let _ = mini.view.evaluate_script(&format!("window.setNow?.({now})"));
        }
    }

    fn toggle_mini(&mut self, target: &EventLoopWindowTarget<Message>) {
        if self.mini.is_some() { self.close_mini() } else { self.open_mini(target) }
    }

    fn open_mini(&mut self, target: &EventLoopWindowTarget<Message>) {
        let size = LogicalSize::new(340.0, 92.0);
        let window = base_window(self.mini_title(), "ytm-rust-mini", size)
            .with_min_inner_size(size)
            .with_resizable(false)
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_always_on_top(true)
            .with_skip_taskbar(true)
            .build(target);
        let Ok(window) = window else { return };
        let colour = parse_colour(&self.state.background).unwrap_or_default();
        paint(&window, colour);
        set_dwm(&window, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND.0);
        let ipc = self.proxy.clone();
        let view = base_view(&mut self.web, colour)
            .with_html(include_str!("mini.html").replace("/*themes.css*/", include_str!("themes.css")))
            .with_navigation_handler(|url| url.starts_with("data:") || url.starts_with("about:"))
            .with_ipc_handler(move |request| {
                let _ = ipc.send_event(Message::FromMini(request.into_body()));
            })
            .build(&window);
        let Ok(view) = view else { return };
        show(&window, self.state.mini);
        self.mini = Some(Pane { view, window });
        self.state.mini_open = true;
    }

    fn close_mini(&mut self) {
        self.save();
        self.mini = None;
        self.state.mini_open = false;
        self.save();
    }

    fn save(&mut self) {
        // In full screen Windows reports the full screen size as the normal one
        if self.on_screen && self.main.window.fullscreen().is_none() {
            self.state.main = placement::read(self.main.window.hwnd()).or(self.state.main);
        }
        if let Some(pane) = &self.lyrics {
            self.state.lyrics = placement::read(pane.window.hwnd()).or(self.state.lyrics);
        }
        if let Some(pane) = &self.mini {
            self.state.mini = placement::read(pane.window.hwnd()).or(self.state.mini);
        }
        // Losing the window positions is not worth interrupting the music
        let _ = fs::write(self.folder.join("state.json"), json!(self.state).to_string());
    }
}

fn base_window(title: &str, class: &str, size: LogicalSize<f64>) -> WindowBuilder {
    WindowBuilder::new()
        .with_title(title)
        .with_window_classname(class)
        .with_inner_size(size)
        .with_min_inner_size(LogicalSize::new(300.0, 300.0))
        .with_window_icon(Icon::from_resource(1, None).ok())
        .with_visible(false)
}

fn base_view(web: &mut WebContext, (r, g, b): (u8, u8, u8)) -> WebViewBuilder<'_> {
    WebViewBuilder::new_with_web_context(web)
        .with_additional_browser_args(BROWSER_ARGS)
        .with_background_color((r, g, b, 255))
}

/// Gives the window and its title bar the page colour. Windows 10 keeps its own title bar colour.
fn paint(window: &Window, (r, g, b): (u8, u8, u8)) {
    window.set_background_color(Some((r, g, b, 255)));
    window.set_theme(Some(if r > 127 { Theme::Light } else { Theme::Dark }));
    set_dwm(window, DWMWA_CAPTION_COLOR, &u32::from_le_bytes([r, g, b, 0]));
}

fn set_dwm<T>(window: &Window, attribute: DWMWINDOWATTRIBUTE, value: &T) {
    let _ = unsafe { DwmSetWindowAttribute(HWND(window.hwnd() as _), attribute, (&raw const *value).cast(), size_of::<T>() as u32) };
}

fn parse_colour(text: &str) -> Option<(u8, u8, u8)> {
    let hex = text.strip_prefix('#').filter(|hex| hex.len() == 6)?;
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some((r, g, b))
}

fn show(window: &Window, saved: Option<Placement>) {
    if let Some(saved) = saved {
        placement::restore(window.hwnd(), saved);
    }
    window.set_visible(true);
}

fn open_in_browser(url: &str) {
    // The address comes from a web page: never hand other schemes (file:, ms-settings:, ...) to Windows
    if url.starts_with("https://") || url.starts_with("http://") {
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL) };
    }
}

/// YouTube Music and the Google sign-in pages open in the app, every other site in the normal browser.
fn stays_inside(url: &str) -> bool {
    if url == "about:blank" {
        return true;
    }
    let Ok(uri) = url.parse::<Uri>() else { return false };
    if uri.scheme_str() != Some("https") {
        return false;
    }
    match uri.host().unwrap_or_default() {
        "music.youtube.com" | "accounts.youtube.com" | "consent.youtube.com" => true,
        "www.youtube.com" | "youtube.com" => {
            matches!(uri.path(), "/signin" | "/signin_prompt" | "/premium" | "/musicpremium")
        }
        "consent.google.com" | "myaccount.google.com" | "gds.google.com" => true,
        // Signing in passes through the local Google domain, such as accounts.google.com.tr
        host => host.strip_prefix("accounts.google.").is_some_and(|tld| {
            let country = tld.strip_prefix("com.").or(tld.strip_prefix("co.")).unwrap_or(tld);
            tld == "com" || country.len() == 2
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_music_and_sign_in_pages_stay_inside() {
        for url in [
            HOME,
            "https://music.youtube.com/watch?v=abc",
            "https://accounts.google.com/v3/signin/identifier?x=1",
            "https://accounts.google.com.tr/accounts/SetSID",
            "https://accounts.google.de/accounts/SetSID",
            "https://accounts.youtube.com/accounts/SetSID",
            "https://www.youtube.com/signin?next=/",
        ] {
            assert!(stays_inside(url), "{url}");
        }
        for url in [
            "https://www.youtube.com/watch?v=abc",
            "http://music.youtube.com/",
            "https://accounts.google.evil.com/",
            "https://accounts.google.com.evil.com/",
            "https://music.youtube.com@evil.com/",
            "https://evil.com/music.youtube.com",
            "file:///C:/Windows/system32/calc.exe",
            "javascript:alert(1)",
        ] {
            assert!(!stays_inside(url), "{url}");
        }
    }

    /// Every theme needs a page colour the windows can be painted with
    #[test]
    fn theme_backgrounds_are_readable() {
        let css = include_str!("themes.css");
        let colours: Vec<_> = css.split("--tm-bg: ").skip(1).map(|rest| parse_colour(&rest[..7])).collect();
        assert_eq!(colours.len(), 6);
        assert!(colours.iter().all(Option::is_some));
        assert_eq!(parse_colour("#f2f5f8"), Some((0xf2, 0xf5, 0xf8)));
        assert!(parse_colour("#fff").is_none() && parse_colour("red").is_none());
    }

    #[test]
    fn old_or_partial_state_files_still_load() {
        let state: State = serde_json::from_str(r#"{"lyrics_open":true,"unknown":1}"#).unwrap();
        assert!(state.lyrics_open && state.main.is_none() && state.lyrics_font == 24 && state.background == "#030303");
        assert!(state.resume && !state.stay && !state.shortcuts);
    }

    #[test]
    fn last_song_reopens_where_it_stopped() {
        let last = |id: &str, list: &str| Last { id: id.into(), list: list.into(), position: 83.7 }.address();
        assert_eq!(last("a-b_1", "RD1").unwrap(), format!("{HOME}watch?v=a-b_1&list=RD1&t=83"));
        assert_eq!(last("a", "").unwrap(), format!("{HOME}watch?v=a&t=83"));
        assert!(last("", "").is_none() && last("a&b", "").is_none() && last("a", "x#y").is_none());
    }

    #[test]
    fn sleep_timer_ends_on_time() {
        let timer = Sleep::new(15, 1000);
        assert!(!timer.is_over(900_999) && timer.is_over(901_000));
        assert!(!Sleep::default().is_over(u64::MAX) && !Sleep::new(-1, 0).is_over(u64::MAX));
    }
}
