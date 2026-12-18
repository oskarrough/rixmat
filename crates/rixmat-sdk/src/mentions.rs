//! Mentions as Markdown links in a message body, `[@Name](https://matrix.to/#/@user:server)`:
//! the app writes them from its composer and draws them as pills; the Matrix side sends them
//! as `m.mentions` with an HTML link, and turns received HTML links back into them.

const USER_LINK: &str = "https://matrix.to/#/";

/// The Markdown link that mentions `user_id` as `label`, or plain `label` when no link could
/// carry that ID.
pub fn link(label: &str, user_id: &str) -> String {
    let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    if user_id.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>' | '\\')) {
        return label;
    }
    let mut out = String::with_capacity(label.len() + user_id.len() + 24);
    out.push('[');
    for c in label.chars() {
        if matches!(c, '\\' | '[' | ']' | '*' | '_' | '`' | '<' | '>' | '~') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push_str("](");
    out.push_str(USER_LINK);
    out.push_str(user_id);
    out.push(')');
    out
}

/// The user a link mentions, when it is a matrix.to link to a user.
pub fn linked_user(url: &str) -> Option<&str> {
    let id = url.strip_prefix(USER_LINK)?.split('?').next()?;
    (id.starts_with('@') && id.contains(':')).then_some(id)
}

/// A body as it goes out: plain text without the links, and HTML with them when it mentions anyone.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outgoing {
    pub body: String,
    pub html: Option<String>,
    pub user_ids: Vec<String>,
    /// It says `@room`.
    pub room: bool,
}

/// A mention link in a body: where it stands, its unescaped label and the user it names.
#[derive(Debug, PartialEq, Eq)]
pub struct Link {
    pub range: std::ops::Range<usize>,
    pub label: String,
    pub user_id: String,
}

/// The mention links in `src`, in order.
pub fn links(src: &str) -> Vec<Link> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(open) = src[at..].find('[') {
        let start = at + open;
        match parse_link(&src[start..]) {
            Some((label, user_id, len)) => {
                found.push(Link { range: start..start + len, label, user_id: user_id.to_owned() });
                at = start + len;
            }
            None => at = start + 1,
        }
    }
    found
}

pub fn outgoing(src: &str) -> Outgoing {
    let mut out = Outgoing::default();
    let mut html = String::new();
    let mut last = 0;
    let text = |s: &str, body: &mut String, html: &mut String| {
        body.push_str(s);
        html.push_str(&escape_html(s).replace('\n', "<br>"));
    };
    for link in links(src) {
        text(&src[last..link.range.start], &mut out.body, &mut html);
        out.body.push_str(&link.label);
        html.push_str(&format!("<a href=\"{USER_LINK}{}\">{}</a>", link.user_id, escape_html(&link.label)));
        last = link.range.end;
        if !out.user_ids.contains(&link.user_id) {
            out.user_ids.push(link.user_id);
        }
    }
    text(&src[last..], &mut out.body, &mut html);
    out.room = says_room(&out.body);
    if !out.user_ids.is_empty() {
        out.html = Some(html);
    }
    out
}

/// `[label](https://matrix.to/#/@user)` at the start of `s`: the unescaped label, the user ID
/// and how many bytes it took.
fn parse_link(s: &str) -> Option<(String, &str, usize)> {
    let mut label = String::new();
    let mut chars = s.strip_prefix('[')?.char_indices();
    let close = loop {
        match chars.next()? {
            (_, '\n') => return None,
            (_, '\\') => label.push(chars.next()?.1),
            (i, ']') => break i + 1,
            (_, c) => label.push(c),
        }
    };
    // `close` is the `]`'s offset in `s`.
    let after = s[close..].strip_prefix("](")?;
    let end = after.find(')')?;
    let user_id = linked_user(&after[..end])?;
    Some((label, user_id, close + 2 + end + 1))
}

/// Whether `@room` stands as a word in `body`.
fn says_room(body: &str) -> bool {
    body.match_indices("@room").any(|(at, m)| {
        let before = body[..at].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = body[at + m.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A received `body` with each user its HTML `formatted` body links to made a mention link,
/// labelled `@Name` however the sender's client wrote it. Element X already writes them as
/// Markdown links in the body; those are relabelled rather than wrapped again.
pub fn linked_body(body: &str, formatted: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    for (user_id, label) in html_mentions(formatted) {
        let bare = label.trim().trim_start_matches('@');
        let named = rest.find(bare).filter(|_| !bare.is_empty());
        let written = links(rest).into_iter().find(|l| l.user_id == user_id);
        let (at, len) = match (written, named) {
            (Some(l), named) if named.is_none_or(|at| at >= l.range.start) => {
                (l.range.start, l.range.len())
            }
            (_, Some(mut at)) => {
                let mut len = bare.len();
                if rest[..at].ends_with('@') {
                    at -= 1;
                    len += 1;
                }
                (at, len)
            }
            _ => continue,
        };
        let name = if bare.is_empty() { user_id.trim_start_matches('@') } else { bare };
        out.push_str(&rest[..at]);
        out.push_str(&link(&format!("@{name}"), &user_id));
        rest = &rest[at + len..];
    }
    out.push_str(rest);
    out
}

/// The users an HTML body links to, with each link's text, in order.
fn html_mentions(html: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    // A rich reply's quoted fallback isn't part of what this message says.
    let mut rest = html.split_once("</mx-reply>").map_or(html, |(_, after)| after);
    while let Some(open) = rest.find("<a ") {
        rest = &rest[open..];
        let Some(tag_end) = rest.find('>') else { break };
        let tag = &rest[..tag_end];
        let Some(close) = rest.find("</a>") else { break };
        let inner = rest.get(tag_end + 1..close).unwrap_or_default();
        let href = tag.split("href=").nth(1).and_then(|h| {
            let quote = h.chars().next().filter(|q| *q == '"' || *q == '\'')?;
            h[1..].split(quote).next()
        });
        if let Some(href) = href {
            let href = href.replace("%40", "@").replace("%3A", ":").replace("%3a", ":");
            if let Some(user_id) = linked_user(&href) {
                found.push((user_id.to_owned(), unescape_html(&strip_tags(inner))));
            }
        }
        rest = &rest[close + 4..];
    }
    found
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

fn unescape_html(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_go_out_as_plain_text_html_and_user_ids() {
        let src = format!("hi {} & {}\nsee @room", link("@Bo [b]", "@bob:x.org"), link("@Al", "@al:x.org"));
        let out = outgoing(&src);
        assert_eq!(out.body, "hi @Bo [b] & @Al\nsee @room");
        assert_eq!(
            out.html.as_deref(),
            Some(
                "hi <a href=\"https://matrix.to/#/@bob:x.org\">@Bo [b]</a> &amp; \
                 <a href=\"https://matrix.to/#/@al:x.org\">@Al</a><br>see @room"
            )
        );
        assert_eq!(out.user_ids, ["@bob:x.org", "@al:x.org"]);
        assert!(out.room);
        let plain = outgoing("[a](https://example.org) mailroom @roomy");
        assert_eq!((plain.html, plain.room), (None, false));
        assert_eq!(plain.body, "[a](https://example.org) mailroom @roomy");
    }

    #[test]
    fn received_html_links_become_mentions() {
        let html = "<a href=\"https://matrix.to/#/%40alice%3Ax.org\">Alice</a>: and \
                    <a href='https://matrix.to/#/@bob:x.org?via=x.org'>@Bob</a>, \
                    <a href=\"https://example.org\">site</a>";
        let body = linked_body("Alice: and @Bob, site", html);
        assert_eq!(
            body,
            "[@Alice](https://matrix.to/#/@alice:x.org): and [@Bob](https://matrix.to/#/@bob:x.org), site"
        );
        assert_eq!(outgoing(&body).body, "@Alice: and @Bob, site");
        assert_eq!(linked_body("no names", html), "no names");
    }

    #[test]
    fn element_x_markdown_mentions_in_a_reply_become_one_pill() {
        let html = "<mx-reply><blockquote><a href=\"https://matrix.to/#/!r:matrix.org/$e\">In reply to</a> \
                    <a href=\"https://matrix.to/#/@oskarr:matrix.org\">@oskarr:matrix.org</a><br>hi</blockquote>\
                    </mx-reply><a href=\"https://matrix.to/#/@victorutku:matrix.org\">victorutku</a> sure";
        let body = "[victorutku](https://matrix.to/#/@victorutku:matrix.org) sure";
        let linked = linked_body(body, html);
        assert_eq!(linked, "[@victorutku](https://matrix.to/#/@victorutku:matrix.org) sure");
        assert_eq!(links(&linked).len(), 1);
        assert_eq!(outgoing(&linked).body, "@victorutku sure");
    }

    #[test]
    fn a_mention_no_link_can_carry_stays_plain_text() {
        assert_eq!(link(" @Bo\n b ", "@bo:x.org"), "[@Bo b](https://matrix.to/#/@bo:x.org)");
        assert_eq!(link("@Bo", "@b o):x.org"), "@Bo");
    }
}
