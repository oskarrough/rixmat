use super::controls::{Look, button, field, icon_btn, search_field};
use super::widgets::error_bar;
use crate::avatar::{self, Shape};
use crate::state::AppState;
use crate::theme::Colors;
use crate::{reply_edit, room_prefs};
use rixmat_sdk::{Action, Member, Role};
use rune::tok::radius;
use rune::{El, GrowthSpec, ScrollSpec, TextEdit, Tx, col, hairline, row, spacer, text};
use std::rc::Rc;

#[derive(Default)]
pub(crate) struct Panel {
    pub open: bool,
    filter: TextEdit,
    editing: Option<Edit>,
    value: TextEdit,
    leaving: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    Name,
    Topic,
}

impl AppState {
    pub(crate) fn open_members(&mut self) {
        if self.snap.active_thread.is_some() {
            self.dispatch(Action::OpenThread(None));
        }
        self.pins_open = false;
        self.members.open = true;
    }

    pub(super) fn close_members(&mut self) {
        self.members = Panel::default();
        self.close_invite();
    }

    fn save_detail(&mut self) {
        let Some(room_id) = self.snap.active_room.clone() else { return };
        let value = self.members.value.text.trim().to_owned();
        let action = match self.members.editing {
            Some(Edit::Name) if !value.is_empty() => Action::RenameRoom { room_id, name: value },
            Some(Edit::Topic) => Action::SetTopic { room_id, topic: value },
            _ => return,
        };
        self.members.editing = None;
        self.dispatch(action);
    }
}

pub(super) fn pane(s: &AppState, beside: bool, t: Colors) -> El {
    let mut pane = col().key("members-pane").h_full().min_h(0.0).fill(t.card);
    pane = if beside { pane.w(super::THREAD_W) } else { pane.grow(1.0).shrink().children(error_bar(s, t)) };
    let close = button("members-close", if beside { "Close" } else { "← Back" }, Look::Ghost, t)
        .on_press(AppState::close_members);
    let label = text("Room details").font(t.title()).color(t.text);
    let mut top = row().w_full().h(46.0).px(14.0).center_y().gap(8.0);
    top = if beside { top.child(label).child(spacer()).child(close) } else { top.child(close).child(label) };
    pane = pane.child(top).child(hairline(t.card_border));
    let Some(room) = s.snap.active_room_info() else { return pane };
    let details = &s.snap.details;
    let mut name = detail(s, Edit::Name, &room.name, details.can_rename, t);
    if s.members.editing != Some(Edit::Name) || !details.can_rename {
        name = name.child(room_prefs::favourite_toggle(room, t));
    }
    let mut info = col().w_full().gap(6.0).px(14.0).py(10.0).child(name);
    if details.can_set_topic || !details.topic.is_empty() {
        info = info.child(detail(s, Edit::Topic, &details.topic, details.can_set_topic, t));
    }
    let members = row()
        .w_full()
        .min_h(30.0)
        .gap(6.0)
        .center_y()
        .child(text(format!("Members {}", details.members.len())).font(t.section()).color(t.text_secondary))
        .child(spacer())
        .child(invite(s, t));
    info = info
        .child(room_prefs::notifications(room, t).mt(4.0))
        .child(hairline(t.card_border).my(6.0))
        .child(members)
        .child(
            search_field(
                field(&s.members.filter, "member-filter", "Filter members", "Filter by name or ID".into(), t)
                    .on_edit(|s: &mut AppState| &mut s.members.filter),
                t,
            )
            .w_full(),
        );
    let leave = if s.members.leaving {
        leave_confirm(&room.id, "panel", t)
    } else {
        button("leave-room", "Leave room", Look::Danger, t)
            .on_press(|s: &mut AppState| s.members.leaving = true)
    };
    pane.child(
        col()
            .w_full()
            .min_h(0.0)
            .grow(1.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(info)
            .child(roster(s, t)),
    )
    .child(hairline(t.card_border))
    .child(row().w_full().px(14.0).py(8.0).center_y().child(leave))
}

fn invite(s: &AppState, t: Colors) -> El {
    if s.inviting {
        field(&s.invite, "invite-input", "Invite", "@user:server".into(), t)
            .w(200.0)
            .min_w(120.0)
            .shrink()
            .on_edit(|s: &mut AppState| &mut s.invite)
            .on_submit(|s: &mut AppState, _| s.invite())
            .on_escape(|s: &mut AppState, tx: &mut Tx| {
                s.close_invite();
                tx.return_focus("invite-open", false);
            })
            .on_focus_change(|s: &mut AppState, focused: bool, _: &mut Tx| {
                if !focused {
                    s.close_invite();
                }
            })
    } else {
        button("invite-open", "Invite", Look::Default, t).help("Invite someone to this room").on_press(
            |s: &mut AppState, tx: &mut Tx| {
                s.inviting = true;
                tx.focus("invite-input", false);
            },
        )
    }
}

fn detail(s: &AppState, edit: Edit, value: &str, allowed: bool, t: Colors) -> El {
    let (key, label) = match edit {
        Edit::Name => ("edit-name", "Room name"),
        Edit::Topic => ("edit-topic", "Topic"),
    };
    if allowed && s.members.editing == Some(edit) {
        return field(&s.members.value, "detail-input", label, label.into(), t)
            .w_full()
            .select_all_on_focus(true)
            .on_edit(|s: &mut AppState| &mut s.members.value)
            .on_submit(|s: &mut AppState, _| s.save_detail())
            .on_escape(move |s: &mut AppState, tx: &mut Tx| {
                s.members.editing = None;
                tx.return_focus(key, false);
            });
    }
    let line = match edit {
        Edit::Name => text(value.to_owned()).font(t.title()).color(t.text),
        Edit::Topic => text(if value.is_empty() { "Add a topic" } else { value }.to_owned())
            .font(t.body())
            .color(t.text_secondary),
    };
    let mut line = row().w_full().center_y().gap(6.0).child(line.grow(1.0).shrink().min_w(0.0).wrap());
    if allowed {
        let value = value.to_owned();
        line = line.child(
            icon_btn(key, &reply_edit::EDIT, None, &format!("Edit {}", label.to_lowercase()), false, t)
                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                    s.members.editing = Some(edit);
                    s.members.value.replace_text(&value);
                    tx.focus("detail-input", false);
                }),
        );
    }
    line
}

pub(super) fn leave_confirm(room: &str, source: &str, t: Colors) -> El {
    let room = room.to_owned();
    let cancel = |s: &mut AppState| {
        s.leave_menu = None;
        s.members.leaving = false;
    };
    row()
        .gap(6.0)
        .center_y()
        .child(text("Leave?").font(t.label()).color(t.danger))
        .child(button(&format!("{source}-leave-yes"), "Yes", Look::Danger, t).on_press(
            move |s: &mut AppState| {
                cancel(s);
                s.dispatch(Action::LeaveRoom(room.clone()));
            },
        ))
        .child(button(&format!("{source}-leave-cancel"), "Cancel", Look::Default, t).on_press(cancel))
}

pub(super) fn matches(m: &Member, query: &str) -> bool {
    query.is_empty() || m.name.to_lowercase().contains(query) || m.user_id.to_lowercase().contains(query)
}

fn roster(s: &AppState, t: Colors) -> El {
    let query = s.members.filter.text.trim().to_lowercase();
    let members = &s.snap.details.members;
    let indices: Rc<[_]> =
        members.iter().enumerate().filter(|(_, m)| matches(m, &query)).map(|(i, _)| i).collect();
    if indices.is_empty() {
        return text(if members.is_empty() { "Loading members…" } else { "No matches" })
            .px(14.0)
            .font(t.label())
            .color(t.text_secondary);
    }
    // Build avatars only for rows in view, even in rooms with thousands of people.
    let keys = indices.clone();
    col().key("member-list").w_full().growth(GrowthSpec::default()).virtual_rows(
        indices.len(),
        48.0,
        move |s: &AppState, i| s.snap.details.members[keys[i]].user_id.as_str().into(),
        move |s: &AppState, i| {
            let members = &s.snap.details.members;
            let m = &members[indices[i]];
            let mut item = col().w_full().px(8.0);
            if i == 0 || m.role != members[indices[i - 1]].role {
                let label = match m.role {
                    Role::Admin => "Admins",
                    Role::Moderator => "Moderators",
                    Role::Member => "Members",
                };
                item =
                    item.child(text(label).font(t.label()).color(t.text_secondary).px(6.0).pt(t.room_py()));
            }
            item.child(member(s, m, t))
        },
    )
}

fn member(s: &AppState, m: &Member, t: Colors) -> El {
    let id = m.user_id.clone();
    let mut line = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .px(6.0)
        .py(t.room_py())
        .child(avatar::avatar(
            s,
            &id,
            &m.name,
            crate::profile::person_avatar(
                s,
                s.snap.active_room.as_deref().unwrap_or_default(),
                &id,
                m.avatar_url.as_deref(),
            ),
            if t.compact() { 26.0 } else { 32.0 },
            Shape::Person,
            t,
        ))
        .child(
            col()
                .shrink()
                .grow(1.0)
                .min_w(0.0)
                .child(text(m.name.clone()).font(t.body()).color(t.text).truncate())
                .child(
                    text(id.clone())
                        .font(t.label())
                        .color(t.text_secondary)
                        .truncate()
                        .help_when_truncated(id.clone()),
                ),
        );
    if m.invited {
        line = line.child(text("Invited").font(t.label()).color(t.text_secondary));
    }
    let Some(room) = s.snap.active_room.as_deref() else { return line };
    crate::profile::Card::member(room, &id).trigger(line.label(id).radius(radius::SM).hover_fill(t.hover))
}

#[cfg(test)]
mod tests {
    use crate::test_support::*;

    #[test]
    fn members_share_the_thread_column_and_replace_the_room_when_narrow() {
        let mut rt = app_rt();
        rt.click("members-open");
        assert!(rt.find("members-pane").is_some() && rt.find("thread-pane").is_none());
        assert!(rt.state.snap.active_thread.is_none());
        rt.click("open-thread-m5");
        assert!(rt.find("thread-pane").is_some() && rt.find("members-pane").is_none());

        let mut rt = sized_rt(480.0, 400.0);
        rt.click("header-topic");
        assert!(rt.find("timeline-pane").is_none());
        rt.click("member-filter");
        type_text(&mut rt, "RIVERA");
        assert!(rt.find("member-@alex:matrix.org").is_some());
        assert!(rt.find("member-@maya:matrix.org").is_none());
        rt.click("members-close");
        assert!(rt.find("timeline-pane").is_some());
    }

    #[test]
    fn edit_details_only_with_permission_and_cancel_with_escape() {
        let mut rt = app_rt();
        rt.click("members-open");
        rt.click("edit-topic");
        assert_eq!(rt.presented_focus_key(), Some("detail-input"));
        let before = rt.state.snap.details.topic.clone();
        type_text(&mut rt, "oops");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert_eq!(rt.state.snap.details.topic, before);
        rt.click("edit-name");
        type_text(&mut rt, "Planning");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.active_room_info().unwrap().name, "Planning");
        rt.click("edit-topic");
        type_text(&mut rt, "Friday");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert_eq!(rt.state.snap.details.topic, "Friday");
        rt.click("room-r-design");
        assert!(rt.find("members-pane").is_none());
        rt.click("members-open");
        assert!(rt.find("edit-name").is_none() && rt.find("edit-topic").is_none());
        rt.click("member-@maya:matrix.org");
        assert!(rt.find("member-message").is_some() && rt.find("member-remove").is_none());
        rt.click("member-message");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-maya"));
    }

    #[test]
    fn invite_opens_from_the_button_and_closes_on_enter_escape_or_room_change() {
        let mut rt = app_rt();
        rt.click("members-open");
        assert!(rt.find("invite-input").is_none());
        rt.click("invite-open");
        assert_eq!(rt.presented_focus_key(), Some("invite-input"));
        assert!(rt.find("invite-open").is_none());
        type_text(&mut rt, "@bob:localhost");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.find("invite-input").is_none() && rt.find("invite-open").is_some());
        assert!(rt.state.invite.text.is_empty() && !rt.state.inviting);

        rt.click("invite-open");
        type_text(&mut rt, "@half");
        press(&mut rt, Key::Escape, Mods::NONE);
        assert!(rt.find("invite-input").is_none());
        assert!(rt.state.invite.text.is_empty());
        assert_eq!(rt.presented_focus_key(), Some("invite-open"));

        rt.click("invite-open");
        rt.state.open_room("r-design".into());
        open_settings(&mut rt);
        rt.click("settings-close");
        assert!(!rt.state.inviting && rt.find("invite-input").is_none());
    }

    #[test]
    fn room_menu_invites_from_the_details_panel() {
        let mut rt = app_rt();
        right_click_row(&mut rt, "room-r-design");
        pick(&mut rt, "invite");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-design"));
        assert!(rt.find("members-pane").is_some());
        assert_eq!(rt.presented_focus_key(), Some("invite-input"));
    }

    #[test]
    fn invite_filter_by_id_and_remove() {
        let mut rt = app_rt();
        rt.click("members-open");
        rt.click("invite-open");
        type_text(&mut rt, "@bob:localhost");
        press(&mut rt, Key::Enter, Mods::NONE);
        assert!(rt.state.snap.details.members.iter().any(|m| m.user_id == "@bob:localhost" && m.invited));
        rt.click("member-filter");
        type_text(&mut rt, ":localhost");
        rt.click("member-@bob:localhost");
        rt.click("member-remove");
        assert!(!rt.state.snap.details.members.iter().any(|m| m.user_id == "@bob:localhost"));
        assert!(rt.find("member-@bob:localhost").is_none());
    }

    #[test]
    fn panel_leave_confirms_then_moves_to_a_neighbour() {
        let mut rt = app_rt();
        rt.click("members-open");
        rt.click("leave-room");
        rt.click("panel-leave-cancel");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-general"));
        rt.click("leave-room");
        rt.click("panel-leave-yes");
        assert_eq!(rt.state.snap.active_room.as_deref(), Some("r-design"));
        assert!(rt.find("members-pane").is_none() && rt.find("room-r-general").is_none());
    }
}
