//! Optional companion program that saves songs as files. It is installed separately: `ytm-downloader.cmd` next to this program.
//! It writes one JSON value per line, `{"script": ...}` with its buttons first and then `{"state": ...}`, and reads their commands.

use crate::Message;
use std::{
    env,
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{ChildStdin, Command, Stdio},
    thread,
};
use tao::event_loop::EventLoopProxy;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

pub struct Downloader {
    pub id: u32,
    /// Adds the buttons to the page. Empty until the program has sent it
    pub script: String,
    input: ChildStdin,
}

impl Downloader {
    pub fn installed() -> bool {
        launcher().is_some()
    }

    pub fn start(proxy: EventLoopProxy<Message>) -> Option<Self> {
        let mut child = Command::new(launcher()?)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let (id, input, output) = (child.id(), child.stdin.take()?, child.stdout.take()?);
        thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let _ = proxy.send_event(Message::Downloader(id, Some(line)));
            }
            let _ = proxy.send_event(Message::Downloader(id, None));
        });
        Some(Downloader { id, script: String::new(), input })
    }

    pub fn send(&mut self, command: &str) {
        // JSON text holds no line breaks of its own, so this stays one command. If the program is gone, its reader reports that
        let _ = writeln!(self.input, "{}", command.replace(['\r', '\n'], " "));
    }
}

fn launcher() -> Option<PathBuf> {
    let path = env::current_exe().ok()?.with_file_name("ytm-downloader.cmd");
    path.is_file().then_some(path)
}
