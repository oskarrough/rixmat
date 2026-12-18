//! `:shortcode:` emoji and `/` commands in a composer. The popover itself is the mention
//! popover's; this module finds what it lists and what a command sends.

use crate::mentions::Field;
use crate::reactions::emoji::EMOJI;
use crate::state::AppState;
use rixmat_sdk::gif::parse_gif_command;

/// Common shortcodes the emoji table names differently.
const ALIASES: &[(&str, &str)] = &[
    ("tada", "🎉"),
    ("+1", "👍"),
    ("-1", "👎"),
    ("heart", "❤️"),
    ("joy", "😂"),
    ("sob", "😭"),
    ("rofl", "🤣"),
    ("pray", "🙏"),
    ("100", "💯"),
    ("ok", "👌"),
];

/// A slash command: its name, what follows it, and what it does.
pub struct Command {
    pub name: &'static str,
    pub args: &'static str,
    pub about: &'static str,
}

pub const COMMANDS: &[Command] = &[
    Command { name: "me", args: "action", about: "Say what you're doing" },
    Command { name: "shrug", args: "[message]", about: "Append ¯\\_(ツ)_/¯" },
    Command { name: "tableflip", args: "[message]", about: "Append (╯°□°)╯︵ ┻━┻" },
    Command { name: "lenny", args: "[message]", about: "Append ( ͡° ͜ʖ ͡°)" },
    Command { name: "gif", args: "search", about: "Find a GIF" },
];

/// Emoji whose shortcode answers `query`: its start, then a word's start, then anywhere.
pub fn search(query: &str, limit: usize) -> Vec<(String, &'static str)> {
    let q = query.to_lowercase();
    let q_space = q.replace('_', " ");
    let mut ranked: Vec<(u8, &'static str, &'static str, bool)> = Vec::new();
    for &(code, emoji) in ALIASES {
        let rank = if code.starts_with(&q) {
            0
        } else if code.split('_').any(|w| w.starts_with(&q)) {
            1
        } else if code.contains(&q) {
            2
        } else {
            continue;
        };
        ranked.push((rank, code, emoji, false));
    }
    for &(emoji, name) in EMOJI {
        let rank = if name.starts_with(&q_space) {
            0
        } else if name.split(' ').any(|w| w.starts_with(&q_space)) {
            1
        } else if name.contains(&q_space) {
            2
        } else {
            continue;
        };
        ranked.push((rank, name, emoji, true));
    }
    ranked.sort_by_key(|(rank, _, _, _)| *rank);
    let mut out: Vec<(String, &'static str)> = Vec::with_capacity(limit);
    for (_, raw, emoji, has_spaces) in ranked {
        if out.len() == limit {
            break;
        }
        if !out.iter().any(|(_, e)| *e == emoji) {
            let code = if has_spaces { raw.replace(' ', "_") } else { raw.to_owned() };
            out.push((code, emoji));
        }
    }
    out
}

fn exact(code: &str) -> Option<&'static str> {
    let code = code.to_lowercase();
    if let Some(&(_, emoji)) = ALIASES.iter().find(|&&(c, _)| c == code) {
        return Some(emoji);
    }
    let spaced = code.replace('_', " ");
    EMOJI.iter().find(|&&(_, name)| name == spaced).map(|&(emoji, _)| emoji)
}

pub fn is_code_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '+' | '-')
}

/// Whether byte `at` of `text` sits inside a Markdown code span or block.
pub fn in_code(text: &str, at: usize) -> bool {
    let before = &text[..at];
    let fences = before.matches("```").count();
    fences % 2 == 1 || before.rsplit("```").next().is_some_and(|tail| tail.matches('`').count() % 2 == 1)
}

/// A `:code:` just closed at the end of `before`, as the range to swap and its emoji.
pub fn closed(before: &str) -> Option<(std::ops::Range<usize>, &'static str)> {
    let inner = before.strip_suffix(':')?;
    let open = inner.rfind(':')?;
    let code = &inner[open + 1..];
    let starts_word = inner[..open].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '(');
    if !starts_word || code.is_empty() || !code.chars().all(is_code_char) || in_code(before, open) {
        return None;
    }
    Some((open..before.len(), exact(code)?))
}

/// The commands whose name starts with `query`, until it is typed in full.
pub fn commands(query: &str) -> impl Iterator<Item = &'static Command> {
    let q = query.to_lowercase();
    COMMANDS.iter().filter(move |c| c.name.starts_with(&q) && c.name != q)
}

/// What a composer sends.
#[derive(Debug, PartialEq, Eq)]
pub enum Body {
    Text(String),
    Emote(String),
}

/// What `draft` sends, or the hint to show instead when it is a command that can't go.
pub fn parse(draft: &str) -> Result<Body, String> {
    let Some(rest) = draft.strip_prefix('/') else {
        return Ok(Body::Text(draft.to_owned()));
    };
    if rest.starts_with('/') {
        return Ok(Body::Text(rest.to_owned()));
    }
    let (word, arg) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let arg = arg.trim();
    let append =
        |face: &str| Ok(Body::Text(if arg.is_empty() { face.into() } else { format!("{arg} {face}") }));
    match word {
        "me" if arg.is_empty() => Err("Add what you're doing after /me".into()),
        "me" => Ok(Body::Emote(arg.to_owned())),
        "shrug" => append("¯\\\\\\_(ツ)\\_/¯"),
        "tableflip" => append("(╯°□°)╯︵ ┻━┻"),
        "lenny" => append("( ͡° ͜ʖ ͡°)"),
        "gif" => Ok(Body::Text(draft.to_owned())),
        _ => Err(format!("/{word} isn't a command. Start with // to send it as text.")),
    }
}

impl AppState {
    /// What a send from `field` should send, after its slash command; `None` shows a hint instead.
    pub fn command(&mut self, field: Field, draft: String) -> Option<Body> {
        if parse_gif_command(&draft).is_some() {
            return Some(Body::Text(draft));
        }
        match parse(draft.trim_start()) {
            Ok(body) => Some(body),
            Err(hint) => {
                self.mentions.hint = Some((field, hint));
                None
            }
        }
    }

    /// Turns a `:code:` just typed in `field` into its emoji.
    pub fn shortcode_typed(&mut self, field: &Field) {
        let Some(edit) = self.field_edit(field) else {
            return;
        };
        let (a, caret) = edit.range();
        if a != caret {
            return;
        }
        if let Some((range, emoji)) = closed(&edit.text[..caret]) {
            edit.set_selection(range.start, range.end);
            edit.insert(emoji);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;
    use rune::{Key, Mods};

    #[test]
    fn shortcodes_search_and_close() {
        assert_eq!(search("tad", 8)[0], ("tada".to_owned(), "🎉"));
        assert_eq!(search("popp", 8)[0].1, "🎉");
        assert!(search("zzzzq", 8).is_empty());
        assert_eq!(closed("yay :tada:"), Some((4..10, "🎉")));
        assert_eq!(closed(":party_popper:"), Some((0..14, "🎉")));
        assert_eq!(closed("at 10:30:"), None);
        assert_eq!(closed("see https://x.org:"), None);
        assert_eq!(closed("`:tada:"), None, "inside a code span");
        assert_eq!(closed("```\n:tada:"), None, "inside a code block");
        assert_eq!(closed("```a``` :tada:"), Some((8..14, "🎉")));
        assert_eq!(closed(":nope:"), None);
    }

    #[test]
    fn commands_send_what_they_say() {
        assert_eq!(parse("/me waves"), Ok(Body::Emote("waves".into())));
        assert!(parse("/me").is_err());
        assert_eq!(parse("/shrug ok"), Ok(Body::Text("ok ¯\\\\\\_(ツ)\\_/¯".into())));
        assert_eq!(parse("/lenny"), Ok(Body::Text("( ͡° ͜ʖ ͡°)".into())));
        assert_eq!(parse("//etc/hosts"), Ok(Body::Text("/etc/hosts".into())));
        assert!(parse("/frob it").is_err_and(|h| h.starts_with("/frob isn't")));
        assert_eq!(parse("a/b"), Ok(Body::Text("a/b".into())));
    }

    #[test]
    fn colon_and_letters_suggest_emoji_and_a_closing_colon_converts() {
        let mut rt = app_rt();
        rt.click("draft-input");
        type_text(&mut rt, "nice :t");
        assert!(rt.find("mentions").is_none(), "waits for two letters");
        type_text(&mut rt, "ad");
        assert!(rt.find("mention-0").is_some());
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.draft.text, "nice 🎉");
        type_text(&mut rt, " :fire:");
        assert_eq!(rt.state.draft.text, "nice 🎉 🔥");
        assert!(rt.find("mentions").is_none());
        type_text(&mut rt, " 10:30 `:fire:` ");
        assert_eq!(rt.state.draft.text, "nice 🎉 🔥 10:30 `:fire:` ");
    }

    #[test]
    fn slash_lists_commands_and_me_sends_an_emote() {
        let mut rt = app_rt();
        rt.click("thread-input");
        type_text(&mut rt, "/");
        assert!(rt.find(&format!("mention-{}", COMMANDS.len() - 1)).is_some(), "every command");
        type_text(&mut rt, "m");
        press(&mut rt, Key::Tab, Mods::NONE);
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.thread_draft.text, "/me ");
        type_text(&mut rt, "waves");
        press(&mut rt, Key::Enter, Mods::NONE);
        let sent = rt.state.snap.messages.last().unwrap();
        assert_eq!((sent.body.as_str(), &sent.kind), ("waves", &rixmat_sdk::MessageKind::Emote));
        assert!(sent.thread_root.is_some());
        assert!(rt.find(&format!("emote-{}", sent.id)).is_some());
    }

    #[test]
    fn an_unknown_command_hints_instead_of_sending() {
        let mut rt = app_rt();
        rt.click("draft-input");
        let before = rt.state.snap.messages.len();
        type_text(&mut rt, "/frob it");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.messages.len(), before);
        assert!(rt.find("command-hint").is_some());
        assert_eq!(rt.state.draft.text, "/frob it");
        type_text(&mut rt, "!");
        assert!(rt.find("command-hint").is_none(), "typing clears it");
        rt.state.draft.replace_text("");
        type_text(&mut rt, "//frob");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.messages.last().unwrap().body, "/frob");
        type_text(&mut rt, "/shrug fine");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.messages.last().unwrap().body, "fine ¯\\\\\\_(ツ)\\_/¯");
    }
}
