//! Link previews as the homeserver describes them. It fetches the page, so the app never
//! contacts the linked site itself.

use serde_json::Value;

/// A card's worth of a web page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkPreview {
    pub site_name: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    /// The page's picture, an mxc URI the homeserver stored.
    pub image: Option<String>,
    /// Who posted it, for a video, when the homeserver passes that on.
    pub author: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    Loading,
    Ready(LinkPreview),
    /// Failed, empty or switched off: nothing to show.
    Unavailable,
}

impl LinkPreview {
    /// Reads the homeserver's OpenGraph-like answer; `None` when there's no title to show.
    pub fn from_open_graph(data: &Value) -> Option<Self> {
        let field = |keys: &[&str]| {
            keys.iter().find_map(|k| {
                let text = data.get(*k)?.as_str()?.split_whitespace().collect::<Vec<_>>().join(" ");
                (!text.is_empty()).then_some(text)
            })
        };
        let preview = Self {
            site_name: field(&["og:site_name"]),
            title: field(&["og:title", "title"]),
            description: field(&["og:description", "description"]),
            image: field(&["og:image"]).filter(|u| u.starts_with("mxc://")),
            author: field(&["og:video:author", "author_name", "og:author", "article:author", "author"]),
        };
        preview.title.is_some().then_some(preview)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_open_graph_and_drops_empty_answers() {
        let p = LinkPreview::from_open_graph(&json!({
            "og:title": "  A\n talk ",
            "og:site_name": "YouTube",
            "og:image": "mxc://hs/abc",
            "matrix:image:size": 1234,
            "og:description": "",
        }))
        .unwrap();
        assert_eq!(p.title.as_deref(), Some("A talk"));
        assert_eq!(p.site_name.as_deref(), Some("YouTube"));
        assert_eq!(p.image.as_deref(), Some("mxc://hs/abc"));
        assert_eq!(p.description, None);
        assert!(LinkPreview::from_open_graph(&json!({})).is_none());
        assert!(LinkPreview::from_open_graph(&json!({ "og:image": "mxc://hs/a" })).is_none());
        let web_image =
            LinkPreview::from_open_graph(&json!({ "og:title": "t", "og:image": "https://x/a.png" }));
        assert_eq!(web_image.unwrap().image, None, "only images the homeserver holds");
    }
}
