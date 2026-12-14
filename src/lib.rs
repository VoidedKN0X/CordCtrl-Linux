// SPDX-License-Identifier: GPL-3.0-only
//! CordCtrl's core: Discord's REST API and Gateway, the state they build, Discord's markdown and the
//! rate limiter, without the GTK app around it (so it can be tested against a local mock).

pub mod discord;
