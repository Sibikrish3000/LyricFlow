//! Which of several players to show, and what to call it. Used on Linux, where every
//! player reports for itself.

/// What is needed to choose.
#[derive(Clone, Debug, Default)]
pub(super) struct Player {
    /// The bus name.
    pub name: String,
    pub title: String,
    pub playing: bool,
    /// Counts up: the higher, the more recently it started.
    pub since: u64,
}

/// Players that only repeat what another one says.
fn repeats(p: &Player, all: &[Player]) -> bool {
    p.name.ends_with(".playerctld") || (p.name.ends_with(".plasma-browser-integration") && all.iter().any(|o| o.name != p.name && o.title == p.title))
}

/// The one playing, the latest to start among several. With none playing, the one shown
/// last, else any with a song.
pub(super) fn choose(all: &[Player], last: Option<&str>) -> Option<usize> {
    let songs = || all.iter().enumerate().filter(|(_, p)| !p.title.trim().is_empty() && !repeats(p, all));
    songs().filter(|(_, p)| p.playing).max_by_key(|(_, p)| p.since).or_else(|| songs().find(|(_, p)| Some(p.name.as_str()) == last)).or_else(|| songs().next()).map(|(i, _)| i)
}

/// What the settings call a player. The bus name comes last: browsers and the apps built
/// like them often share "chromium" there, and one permission mustn't cover them all.
pub(super) fn app_id(desktop_entry: Option<&str>, identity: Option<&str>, bus_name: &str) -> String {
    let named = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map(|s| s.chars().filter(|c| !c.is_control()).collect::<String>());
    named(desktop_entry).or_else(|| named(identity)).unwrap_or_else(|| {
        let name = bus_name.strip_prefix("org.mpris.MediaPlayer2.").unwrap_or(bus_name);
        name.split(".instance").next().unwrap_or(name).to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(name: &str, title: &str, playing: bool, since: u64) -> Player {
        Player { name: format!("org.mpris.MediaPlayer2.{name}"), title: title.into(), playing, since }
    }

    #[test]
    fn a_playing_one_beats_a_paused_one() {
        let all = [player("a", "One", false, 9), player("b", "Two", true, 1), player("c", "Three", true, 2)];
        assert_eq!(choose(&all, Some("org.mpris.MediaPlayer2.a")), Some(2));
    }

    #[test]
    fn with_none_playing_the_last_stays() {
        let all = [player("a", "One", false, 1), player("b", "Two", false, 2)];
        assert_eq!(choose(&all, Some("org.mpris.MediaPlayer2.b")), Some(1));
        assert_eq!(choose(&all, Some("gone")), Some(0));
        assert_eq!(choose(&[player("a", " ", true, 1)], None), None);
        assert_eq!(choose(&[], None), None);
    }

    #[test]
    fn repeaters_are_left_out() {
        let all = [player("playerctld", "One", true, 5), player("plasma-browser-integration", "One", true, 4), player("firefox.instance1", "One", true, 3)];
        assert_eq!(choose(&all, None), Some(2));
        assert_eq!(choose(&all[1..2], None), Some(0), "alone, it is the only one to ask");
    }

    #[test]
    fn players_are_named() {
        assert_eq!(app_id(Some("spotify"), Some("Spotify"), "org.mpris.MediaPlayer2.spotify"), "spotify");
        assert_eq!(app_id(Some(""), Some("Brave"), "org.mpris.MediaPlayer2.chromium.instance7"), "Brave");
        assert_eq!(app_id(None, None, "org.mpris.MediaPlayer2.chromium.instance7"), "chromium");
    }
}
