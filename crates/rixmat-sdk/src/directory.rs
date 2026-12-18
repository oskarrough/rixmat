//! Joining rooms by address and browsing a server's public room directory.

use matrix_sdk::ruma::{MatrixToUri, MatrixUri, RoomOrAliasId, matrix_uri::MatrixId};

/// A room to join: its alias or ID, and servers that can help resolve it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomAddress {
    pub room: String,
    pub via: Vec<String>,
}

impl RoomAddress {
    /// Reads `#alias:server`, `!id:server`, a matrix.to link or a `matrix:` URI to a room.
    pub fn parse(input: &str) -> Option<Self> {
        let s = input.trim();
        if s.starts_with('#') || s.starts_with('!') {
            // A colon keeps `!actions` and `#rooms` in the palette from reading as addresses.
            return s
                .contains(':')
                .then(|| RoomOrAliasId::parse(s).ok())
                .flatten()
                .map(|id| Self { room: id.to_string(), via: Vec::new() });
        }
        let (id, via) = if s.starts_with("https://matrix.to/") {
            let uri = MatrixToUri::parse(s).ok()?;
            (uri.id().clone(), uri.via().to_vec())
        } else if s.starts_with("matrix:") {
            let uri = MatrixUri::parse(s).ok()?;
            (uri.id().clone(), uri.via().to_vec())
        } else {
            return None;
        };
        let room = match id {
            MatrixId::Room(id) => id.to_string(),
            MatrixId::RoomAlias(alias) => alias.to_string(),
            MatrixId::Event(room, _) => room.to_string(),
            _ => return None,
        };
        Some(Self { room, via: via.iter().map(ToString::to_string).collect() })
    }
}

/// One room in a server's public directory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PublicRoom {
    pub id: String,
    pub name: String,
    pub alias: Option<String>,
    pub topic: String,
    pub members: u64,
    pub avatar_url: Option<String>,
}

/// What to list: `server` empty for your own homeserver, `filter` as typed (sent to the
/// server's search), and how many pages to have loaded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DirectoryQuery {
    pub server: String,
    pub filter: String,
    pub pages: usize,
}

/// The rooms found so far for one query.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Directory {
    pub rooms: Vec<PublicRoom>,
    /// The server has another page.
    pub more: bool,
    pub loading: bool,
    pub error: Option<String>,
}

pub(crate) fn fake_rooms(server: &str) -> Option<Vec<PublicRoom>> {
    let room =
        |id: &str, name: &str, alias: &str, topic: &str, members: u64, avatar: Option<&str>| PublicRoom {
            id: id.into(),
            name: name.into(),
            alias: Some(alias.into()),
            topic: topic.into(),
            members,
            avatar_url: avatar.map(Into::into),
        };
    match server.trim() {
        "" | "matrix.org" => Some(vec![
            room(
                "!hq:matrix.org",
                "Matrix HQ",
                "#matrix:matrix.org",
                "The Matrix protocol, its spec and its people. Be excellent to each other.",
                12_480,
                None,
            ),
            room(
                "!rust:matrix.org",
                "Rust",
                "#rust:matrix.org",
                "The Rust programming language. Ask anything, no question too small.",
                6_210,
                None,
            ),
            room(
                "r-design",
                "#design",
                "#design:matrix.org",
                "Rixmat's look and feel",
                9,
                Some("mxc://fake/avatar-design"),
            ),
            room(
                "!sliding:matrix.org",
                "Sliding Sync",
                "#sliding-sync:matrix.org",
                "Making big accounts open instantly",
                841,
                None,
            ),
            room(
                "!clients:matrix.org",
                "Client developers",
                "#clients:matrix.org",
                "For people building Matrix clients",
                1_502,
                None,
            ),
            room(
                "!inner:matrix.org",
                "Inner circle",
                "#inner-circle:matrix.org",
                "Knock to come in",
                12,
                None,
            ),
            room("!offtopic:matrix.org", "Off-topic", "#offtopic:matrix.org", "", 3_377, None),
        ]),
        "gnome.org" => Some(vec![
            room("!gnome:gnome.org", "GNOME", "#gnome:gnome.org", "Everything GNOME", 2_044, None),
            room("!gtk:gnome.org", "GTK", "#gtk:gnome.org", "The GTK toolkit", 1_120, None),
        ]),
        _ => None,
    }
}

/// The fake directory's page size, small so "More" shows.
pub(crate) const FAKE_PAGE: usize = 5;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_aliases_ids_and_links() {
        let alias = RoomAddress::parse(" #rust:matrix.org ").unwrap();
        assert_eq!(alias, RoomAddress { room: "#rust:matrix.org".into(), via: vec![] });
        assert_eq!(RoomAddress::parse("!abc:x.org").unwrap().room, "!abc:x.org");
        let link = RoomAddress::parse("https://matrix.to/#/!abc:x.org?via=a.org&via=b.org").unwrap();
        assert_eq!(link.room, "!abc:x.org");
        assert_eq!(link.via, ["a.org", "b.org"]);
        let encoded = RoomAddress::parse("https://matrix.to/#/%23rust%3Amatrix.org").unwrap();
        assert_eq!(encoded.room, "#rust:matrix.org");
        let event = RoomAddress::parse("https://matrix.to/#/!abc:x.org/$ev?via=x.org").unwrap();
        assert_eq!(event.room, "!abc:x.org");
        assert_eq!(RoomAddress::parse("matrix:r/rust:matrix.org").unwrap().room, "#rust:matrix.org");
        for no in ["rust", "#rust", "!dusk", "https://matrix.to/#/@bob:x.org", "https://example.org"] {
            assert!(RoomAddress::parse(no).is_none(), "{no}");
        }
    }
}
