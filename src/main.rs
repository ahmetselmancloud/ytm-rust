#![windows_subsystem = "windows"]

mod lyrics;
mod placement;

use lyrics::{Lyrics, Track};
use placement::Placement;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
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
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND},
        Graphics::Dwm::{DWMWA_CAPTION_COLOR, DwmSetWindowAttribute},
        System::Threading::CreateMutexW,
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                FindWindowW, IsIconic, SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};
use wry::{NewWindowResponse, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, http::Uri};

const HOME: &str = "https://music.youtube.com/";
// Both web views share one browser process, which requires identical arguments
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI";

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
}

impl Default for State {
    fn default() -> Self {
        State { main: None, lyrics: None, lyrics_open: false, lyrics_pinned: false, lyrics_font: 24, theme: String::new(), background: "#030303".into() }
    }
}

enum Message {
    Page(String),
    Lyrics(String),
    Fetched(String, Result<Lyrics, String>),
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum FromPage {
    Toggle,
    Fullscreen { on: bool },
    Theme { name: String, background: String },
    Sync(Sync),
}

#[derive(Deserialize, Default, Clone)]
struct Sync {
    id: String,
    title: String,
    artist: String,
    duration: f64,
    position: f64,
    playing: bool,
    rate: f64,
    ad: bool,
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

/// The web view is declared first so it is dropped before its window
struct Pane {
    view: WebView,
    window: Window,
}

struct App {
    main: Pane,
    lyrics: Option<Pane>,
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
    // Held until the process ends
    let _instance = unsafe { CreateMutexW(None, false, w!("ytm-rust-single-instance")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return focus_running_instance();
    }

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
    let script = format!(
        "{{ const PICKER_CSS = {}, PAGE_CSS = {};\n{} }}",
        json!(concat!(include_str!("themes.css"), include_str!("picker.css"))),
        json!(include_str!("page.css")),
        include_str!("page.js")
    );
    let view = base_view(&mut web, colour)
        .with_url(HOME)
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
    show(&window, state.main);

    let mut app = App {
        main: Pane { view, window },
        lyrics: None,
        web,
        proxy,
        folder,
        now: Sync::default(),
        shown: json!({ "type": "idle" }),
        wanted: Arc::default(),
        state,
    };
    if app.state.lyrics_open {
        app.open_lyrics(&event_loop);
    }
    let mut app = Some(app);

    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        let Some(running) = app.as_mut() else { return };
        match event {
            Event::UserEvent(Message::Page(text)) => running.on_page(&text, target),
            Event::UserEvent(Message::Lyrics(text)) => running.on_lyrics(&text),
            Event::UserEvent(Message::Fetched(id, result)) => running.on_fetched(&id, result),
            Event::WindowEvent { window_id, event, .. } => {
                let is_main = window_id == running.main.window.id();
                match event {
                    WindowEvent::CloseRequested if is_main => {
                        running.save();
                        app = None; // closes the browser cleanly before the process exits
                        *flow = ControlFlow::Exit;
                    }
                    WindowEvent::CloseRequested => running.close_lyrics(),
                    WindowEvent::Focused(true) => {
                        for pane in [Some(&running.main), running.lyrics.as_ref()].into_iter().flatten() {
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
            Ok(FromPage::Toggle) if self.lyrics.is_some() => self.close_lyrics(),
            Ok(FromPage::Toggle) => self.open_lyrics(target),
            Ok(FromPage::Fullscreen { on }) => {
                self.main.window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
            }
            Ok(FromPage::Theme { name, background }) => {
                let Some(colour) = parse_colour(&background) else { return };
                for pane in [Some(&self.main), self.lyrics.as_ref()].into_iter().flatten() {
                    paint(&pane.window, colour);
                }
                (self.state.theme, self.state.background) = (name, background);
                self.save();
                self.send_options();
            }
            Ok(FromPage::Sync(now)) => {
                self.now = now;
                self.refresh();
            }
            Err(_) => {}
        }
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
            Ok(FromLyrics::Font { step }) => {
                self.state.lyrics_font = (self.state.lyrics_font + step).clamp(14, 48);
                self.send_options();
            }
            Ok(FromLyrics::Seek { seconds }) => {
                let _ = self.main.view.evaluate_script(&format!(
                    "document.getElementById('movie_player')?.seekTo({seconds}, true)"
                ));
            }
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
            &json!({ "font": self.state.lyrics_font, "pinned": self.state.lyrics_pinned, "theme": self.state.theme }),
        );
    }

    fn call(&self, function: &str, argument: &Value) {
        if let Some(pane) = &self.lyrics {
            let _ = pane.view.evaluate_script(&format!("window.{function}?.({argument})"));
        }
    }

    fn open_lyrics(&mut self, target: &EventLoopWindowTarget<Message>) {
        let window = base_window("Şarkı sözleri", "ytm-rust-lyrics", LogicalSize::new(420.0, 720.0))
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

    fn save(&mut self) {
        // In full screen Windows reports the full screen size as the normal one
        if self.main.window.fullscreen().is_none() {
            self.state.main = placement::read(self.main.window.hwnd()).or(self.state.main);
        }
        if let Some(pane) = &self.lyrics {
            self.state.lyrics = placement::read(pane.window.hwnd()).or(self.state.lyrics);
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
    let colour = u32::from_le_bytes([r, g, b, 0]);
    let _ = unsafe {
        DwmSetWindowAttribute(HWND(window.hwnd() as _), DWMWA_CAPTION_COLOR, (&raw const colour).cast(), size_of::<u32>() as u32)
    };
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

fn focus_running_instance() {
    unsafe {
        if let Ok(window) = FindWindowW(w!("ytm-rust-main"), PCWSTR::null()) {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            // It may already have the focus on a monitor that is gone, then no focus event brings it back
            placement::ensure_visible(window.0 as isize);
            let _ = SetForegroundWindow(window);
        }
    }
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
    }
}
