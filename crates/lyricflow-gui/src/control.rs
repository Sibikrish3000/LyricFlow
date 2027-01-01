//! Telling the running `lyricflow-gui` what a second launch asked for.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    Settings,
    Quit,
}

impl Request {
    fn word(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Quit => "quit",
        }
    }
}

// ponytail: a file looked for twice a second works the same on every system. A socket if
// there is ever more to say.
pub const FILE: &str = "gui.request";

pub fn send(dir: &Path, request: Request) -> std::io::Result<()> {
    std::fs::write(dir.join(FILE), request.word())
}

/// What was asked since the last time.
pub fn take(dir: &Path) -> Option<Request> {
    let path = dir.join(FILE);
    let said = std::fs::read_to_string(&path).ok()?;
    let request = [Request::Settings, Request::Quit].into_iter().find(|r| r.word() == said.trim())?;
    std::fs::remove_file(path).ok()?;
    Some(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_read_once() {
        let dir = std::env::temp_dir().join(format!("lyricflow-control-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(take(&dir), None);
        send(&dir, Request::Quit).unwrap();
        assert_eq!(take(&dir), Some(Request::Quit));
        assert_eq!(take(&dir), None);
        std::fs::remove_dir(&dir).unwrap();
    }
}
