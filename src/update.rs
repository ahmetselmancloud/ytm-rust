//! Updates the program from its GitHub releases and starts it with Windows.

use crate::lyrics::AGENT;
use serde_json::Value;
use std::{env, fs, io, path::PathBuf, process::Command, time::Duration};
use windows::{
    Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW},
    core::{HSTRING, PCWSTR, w},
};

const LATEST: &str = "https://api.github.com/repos/ahmetselmancloud/ytm-rust/releases/latest";
const FILES: &str = "https://github.com/ahmetselmancloud/ytm-rust/releases/download/";
const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_NAME: PCWSTR = w!("YTM Rust");

#[derive(Clone)]
pub struct Update {
    pub version: String,
    address: String,
    size: u64,
}

/// The latest release, if it is newer than this program.
pub fn find() -> Option<Update> {
    let release: Value = AGENT.get(LATEST).call().ok()?.body_mut().read_json().ok()?;
    let version = release["tag_name"].as_str()?.trim_start_matches('v');
    let file = release["assets"].as_array()?.iter().find(|file| file["name"] == "ytm-rust.exe")?;
    let address = file["browser_download_url"].as_str().filter(|address| address.starts_with(FILES))?;
    newer(version, env!("CARGO_PKG_VERSION"))
        .then_some(Update { version: version.into(), address: address.into(), size: file["size"].as_u64()? })
}

fn newer(candidate: &str, current: &str) -> bool {
    let parse = |text: &str| text.split('.').map(|part| part.parse().ok()).collect::<Option<Vec<u32>>>().filter(|parts| parts.len() == 3);
    parse(candidate).is_some_and(|candidate| Some(candidate) > parse(current))
}

/// Puts the new program in the place of the running one. It takes over at the next start.
pub fn install(update: &Update) -> io::Result<()> {
    let program = program()?;
    let (new, old) = (program.with_extension("new"), program.with_extension("old"));
    let request = AGENT.get(&update.address).config().timeout_global(Some(Duration::from_secs(600))).build();
    let mut response = request.call().map_err(io::Error::other)?;
    let size = io::copy(&mut response.body_mut().as_reader(), &mut fs::File::create(&new)?)?;
    if size != update.size {
        let _ = fs::remove_file(&new);
        return Err(io::Error::other("incomplete download"));
    }
    // Windows does not let a running program be overwritten, but it can be renamed
    let _ = fs::remove_file(&old);
    fs::rename(&program, &old)?;
    fs::rename(&new, &program).inspect_err(|_| {
        let _ = fs::rename(&old, &program);
    })
}

/// Starts the program again. The new one waits until this one has ended.
pub fn restart() {
    let _ = program().and_then(|program| Command::new(program).arg("--wait").spawn());
}

pub fn remove_old() {
    let _ = program().and_then(|program| fs::remove_file(program.with_extension("old")));
}

/// After an update the running file is the renamed one
fn program() -> io::Result<PathBuf> {
    env::current_exe().map(|path| path.with_extension("exe"))
}

pub fn starts_with_windows() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, RUN_NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn start_with_windows(on: bool) {
    let Ok(program) = program() else { return };
    let command = HSTRING::from(format!("\"{}\" --hidden", program.display()));
    let size = (command.len() as u32 + 1) * 2; // with the closing zero
    unsafe {
        let _ = if on {
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME, REG_SZ.0, Some(command.as_ptr().cast()), size)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(newer("0.10.0", "0.9.1") && newer("1.0.0", "0.9.9"));
        for other in ["0.9.1", "0.9.0", "0.8.12", "abc", "1.0", ""] {
            assert!(!newer(other, "0.9.1"), "{other}");
        }
    }
}
