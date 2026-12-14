// SPDX-License-Identifier: GPL-3.0-only
//! Permissions, worked out like Discord does: the server owner and administrators may do
//! everything; otherwise @everyone's and your roles' permissions, then the channel's overwrites for
//! @everyone, your roles (together) and you. Channels you can't see are hidden, and what you
//! can't do (send, attach, react, pin, delete others' messages) isn't offered.

use super::model::{Overwrite, Role};
use super::snowflake::Id;

pub const ADD_REACTIONS: u64 = 1 << 6;
pub const ADMINISTRATOR: u64 = 1 << 3;
pub const VIEW_CHANNEL: u64 = 1 << 10;
pub const SEND_MESSAGES: u64 = 1 << 11;
pub const MANAGE_MESSAGES: u64 = 1 << 13;
pub const EMBED_LINKS: u64 = 1 << 14;
pub const ATTACH_FILES: u64 = 1 << 15;
pub const READ_MESSAGE_HISTORY: u64 = 1 << 16;
pub const MENTION_EVERYONE: u64 = 1 << 17;
pub const USE_EXTERNAL_EMOJIS: u64 = 1 << 18;
pub const CONNECT: u64 = 1 << 20;
pub const USE_APPLICATION_COMMANDS: u64 = 1 << 31;
pub const SEND_MESSAGES_IN_THREADS: u64 = 1 << 38;
pub const PIN_MESSAGES: u64 = 1 << 51;
pub const ALL: u64 = u64::MAX;

/// The server-wide permissions of a member with `roles` (the @everyone role's ID is the server's).
pub fn base(guild: Id, owner: Option<Id>, me: Id, my_roles: &[Id], roles: &[Role]) -> u64 {
    if owner == Some(me) {
        return ALL;
    }
    let mut p = roles.iter().find(|r| r.id == guild).map(|r| r.permissions).unwrap_or(0);
    for r in roles.iter().filter(|r| my_roles.contains(&r.id)) {
        p |= r.permissions;
    }
    if p & ADMINISTRATOR != 0 { ALL } else { p }
}

/// The permissions in a channel with `overwrites`, from the server-wide ones.
pub fn channel(base: u64, guild: Id, me: Id, my_roles: &[Id], overwrites: &[Overwrite]) -> u64 {
    if base & ADMINISTRATOR != 0 || base == ALL {
        return ALL;
    }
    let mut p = base;
    if let Some(o) = overwrites.iter().find(|o| o.id == guild && o.kind == 0) {
        p = (p & !o.deny) | o.allow;
    }
    let (mut allow, mut deny) = (0u64, 0u64);
    for o in overwrites.iter().filter(|o| o.kind == 0 && o.id != guild && my_roles.contains(&o.id)) {
        allow |= o.allow;
        deny |= o.deny;
    }
    p = (p & !deny) | allow;
    if let Some(o) = overwrites.iter().find(|o| o.kind == 1 && o.id == me) {
        p = (p & !o.deny) | o.allow;
    }
    // Without seeing the channel, nothing else in it counts.
    if p & VIEW_CHANNEL == 0 { 0 } else { p }
}

/// A timed-out member may only read.
pub fn timed_out(p: u64) -> u64 {
    if p == ALL { p } else { p & (VIEW_CHANNEL | READ_MESSAGE_HISTORY) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role(id: Id, perms: u64) -> Role {
        Role { id, permissions: perms, ..Default::default() }
    }

    #[test]
    fn overwrites_in_order() {
        let g = 100;
        let roles = vec![role(g, VIEW_CHANNEL | SEND_MESSAGES), role(1, ATTACH_FILES), role(2, 0)];
        let b = base(g, Some(9), 5, &[1], &roles);
        assert_eq!(b, VIEW_CHANNEL | SEND_MESSAGES | ATTACH_FILES);
        // @everyone can't see it, role 1 can: visible.
        let ow = vec![Overwrite { id: g, kind: 0, allow: 0, deny: VIEW_CHANNEL }, Overwrite { id: 1, kind: 0, allow: VIEW_CHANNEL, deny: 0 }];
        assert!(channel(b, g, 5, &[1], &ow) & VIEW_CHANNEL != 0);
        // Without role 1: hidden, so nothing.
        assert_eq!(channel(b, g, 5, &[], &ow), 0);
        // A member overwrite wins over roles.
        let ow2 = vec![Overwrite { id: 5, kind: 1, allow: 0, deny: SEND_MESSAGES }];
        assert_eq!(channel(b, g, 5, &[1], &ow2) & SEND_MESSAGES, 0);
    }

    #[test]
    fn owner_and_admin() {
        let g = 100;
        let roles = vec![role(g, 0), role(3, ADMINISTRATOR)];
        assert_eq!(base(g, Some(5), 5, &[], &roles), ALL);
        assert_eq!(base(g, None, 5, &[3], &roles), ALL);
        let ow = vec![Overwrite { id: g, kind: 0, allow: 0, deny: VIEW_CHANNEL }];
        assert_eq!(channel(ALL, g, 5, &[3], &ow), ALL);
        assert_eq!(timed_out(VIEW_CHANNEL | SEND_MESSAGES), VIEW_CHANNEL);
    }
}
