// SPDX-License-Identifier: GPL-3.0-only
//! Slash commands: the ones usable in a channel (from its apps), and running one with a small
//! form for its options (text, numbers, yes/no, choices, people, channels, roles), sent as the web
//! client sends it (an interaction). Subcommands are listed as their own commands.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use cordcore::discord::model::{Command, CommandOption};
use cordcore::discord::snowflake::Id;
use serde_json::{Value, json};

use crate::client::Client;
use crate::i18n::{f, t};
use crate::ui::widgets;
use crate::ui::window::Window;

pub fn open(win: &Window, channel: Id) {
    let Some(c) = Client::current() else { return };
    let guild = c.store().channels.get(&channel).and_then(|x| x.guild_id);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.set_margin_start(20);
    body.set_margin_end(20);
    body.set_margin_bottom(24);
    body.append(&widgets::loading());
    let (page, _) = widgets::page(t("Slash commands"), &widgets::scroll(&body));
    win.push(&page);
    let (w, b) = (win.clone(), body.clone());
    crate::rt::spawn_local(async move {
        let r = c.call(move |r| async move { r.command_index(guild, channel).await }).await;
        widgets::clear(&b);
        match r {
            Ok(idx) if idx.application_commands.is_empty() => b.append(&widgets::empty("utilities-terminal-symbolic", t("No commands here"), None)),
            Ok(idx) => {
                for app in &idx.applications {
                    let cmds: Vec<&Command> = idx.application_commands.iter().filter(|c| c.application_id == app.id && c.kind == 1).collect();
                    if cmds.is_empty() {
                        continue;
                    }
                    b.append(&widgets::label(&app.name));
                    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
                    for cmd in cmds {
                        let (w2, cmd2, an) = (w.clone(), cmd.clone(), app.name.clone());
                        list.append(&widgets::nav_row(&format!("/{}", cmd.name), Some(&cmd.description), None, move || run_form(&w2, channel, &cmd2, &an)));
                    }
                    b.append(&list);
                }
            }
            Err(e) => b.append(&widgets::empty("dialog-warning-symbolic", t("Couldn't load this"), Some(&crate::ui::util::humanize(&e)))),
        }
    });
}

type Getter = Box<dyn Fn() -> Option<Value>>;

fn option_field(win: &Window, channel: Id, o: &CommandOption, list: &gtk::ListBox) -> Getter {
    let title = if o.required { format!("{} *", o.name) } else { o.name.clone() };
    if !o.choices.is_empty() {
        let opts: Vec<(String, String)> = o.choices.iter().map(|c| (c.value.to_string(), c.name.clone())).collect();
        let chosen: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let ch2 = chosen.clone();
        let mut all = vec![(String::new(), t("Not set").to_string())];
        all.extend(opts.clone());
        list.append(&widgets::choice_row(win, &title, None, all, String::new(), move |v| *ch2.borrow_mut() = Some(v).filter(|v| !v.is_empty())));
        let choices = o.choices.clone();
        return Box::new(move || chosen.borrow().as_ref().and_then(|v| choices.iter().find(|c| c.value.to_string() == *v).map(|c| c.value.clone())));
    }
    match o.kind {
        5 => {
            let r = adw::SwitchRow::builder().title(&title).subtitle(&o.description).build();
            list.append(&r);
            let touched = Rc::new(RefCell::new(false));
            let t2 = touched.clone();
            r.connect_active_notify(move |_| *t2.borrow_mut() = true);
            Box::new(move || touched.borrow().then(|| json!(r.is_active())))
        }
        6 | 7 | 8 | 9 => {
            let Some(c) = Client::current() else { return Box::new(|| None) };
            let guild = c.store().channels.get(&channel).and_then(|x| x.guild_id);
            let opts: Vec<(String, String)> = {
                let st = c.store();
                match o.kind {
                    7 => guild.map(|g| st.sections(g).into_iter().flat_map(|s| s.channels).map(|ch| (ch.id.to_string(), format!("#{}", ch.name.unwrap_or_default()))).collect()).unwrap_or_default(),
                    8 => guild.and_then(|g| st.guilds.get(&g).map(|x| x.roles.iter().filter(|r| r.id != g).map(|r| (r.id.to_string(), format!("@{}", r.name))).collect())).unwrap_or_default(),
                    _ => st.find_members(guild, channel, "", 50).into_iter().map(|u| (u.to_string(), st.display_name(guild, u))).collect(),
                }
            };
            let chosen: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
            let ch2 = chosen.clone();
            let mut all = vec![(String::new(), t("Not set").to_string())];
            all.extend(opts);
            list.append(&widgets::choice_row(win, &title, None, all, String::new(), move |v| *ch2.borrow_mut() = Some(v).filter(|v| !v.is_empty())));
            Box::new(move || chosen.borrow().clone().map(Value::String))
        }
        _ => {
            let r = adw::EntryRow::builder().title(&title).build();
            crate::ui::hint::fits(&r);
            if matches!(o.kind, 4 | 10) {
                r.set_input_purpose(gtk::InputPurpose::Number);
            }
            list.append(&r);
            let kind = o.kind;
            Box::new(move || {
                let s = r.text().to_string();
                if s.is_empty() {
                    return None;
                }
                match kind {
                    4 => s.trim().parse::<i64>().ok().map(|v| json!(v)),
                    10 => s.trim().parse::<f64>().ok().map(|v| json!(v)),
                    _ => Some(json!(s)),
                }
            })
        }
    }
}

/// The form for a command's options, then running it.
pub fn run_form(win: &Window, channel: Id, cmd: &Command, app_name: &str) {
    // A command with subcommands: pick one first.
    let subs: Vec<CommandOption> = cmd.options.iter().filter(|o| o.kind == 1 || o.kind == 2).cloned().collect();
    if !subs.is_empty() {
        let mut flat: Vec<(Vec<String>, CommandOption)> = vec![];
        for s in subs {
            if s.kind == 2 {
                for x in s.options.iter().filter(|x| x.kind == 1) {
                    flat.push((vec![s.name.clone(), x.name.clone()], x.clone()));
                }
            } else {
                flat.push((vec![s.name.clone()], s));
            }
        }
        let opts: Vec<(usize, String)> = flat.iter().enumerate().map(|(i, (path, o))| (i, format!("/{} {} — {}", cmd.name, path.join(" "), o.description))).collect();
        let (w, cmd2, app) = (win.clone(), cmd.clone(), app_name.to_string());
        widgets::choose(win, &format!("/{}", cmd.name), None, opts, None, move |i| {
            let (path, sub) = flat[i].clone();
            form(&w, channel, &cmd2, &app, path, sub.options.clone());
        });
        return;
    }
    form(win, channel, cmd, app_name, vec![], cmd.options.clone());
}

fn form(win: &Window, channel: Id, cmd: &Command, app_name: &str, path: Vec<String>, options: Vec<CommandOption>) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(16);
    body.set_margin_end(16);
    body.set_margin_bottom(18);
    body.append(&widgets::text(&format!("{} · {app_name}", cmd.description), &["dim-label"]));
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let mut getters: Vec<(CommandOption, Getter)> = vec![];
    for o in options.iter().filter(|o| o.kind != 11) {
        getters.push((o.clone(), option_field(win, channel, o, &list)));
    }
    if !getters.is_empty() {
        body.append(&list);
    }
    if options.iter().any(|o| o.kind == 11) {
        body.append(&widgets::text(t("Options with files can't be filled in here."), &["dim-label", "caption"]));
    }
    let title = format!("/{} {}", cmd.name, path.join(" "));
    let d = widgets::sheet(win, title.trim(), &body);
    let cmd = cmd.clone();
    let run = widgets::cta(t("Run"), Some("media-playback-start-symbolic"), {
        let (w, d) = (win.clone(), d.clone());
        move |_| {
            let Some(c) = Client::current() else { return };
            let mut opts = vec![];
            for (o, get) in &getters {
                match get() {
                    Some(v) => opts.push(json!({ "type": o.kind, "name": o.name, "value": v })),
                    None if o.required => {
                        w.toast(&f("Fill in {a0}", &[("a0", &o.name)]));
                        return;
                    }
                    None => {}
                }
            }
            // Subcommands wrap the options.
            let mut options = Value::Array(opts);
            for (i, name) in path.iter().enumerate().rev() {
                let kind = if i == path.len() - 1 { 1 } else { 2 };
                options = json!([{ "type": kind, "name": name, "options": options }]);
            }
            let (session, guild) = {
                let st = c.store();
                (st.session_id.clone(), st.channels.get(&channel).and_then(|x| x.guild_id))
            };
            let mut payload = json!({
                "type": 2,
                "application_id": cmd.application_id.to_string(),
                "channel_id": channel.to_string(),
                "session_id": session,
                "data": {
                    "version": cmd.version.to_string(),
                    "id": cmd.id.to_string(),
                    "name": cmd.name,
                    "type": 1,
                    "options": options,
                    "application_command": serde_json::to_value(&cmd).unwrap_or_default(),
                    "attachments": [],
                },
                "nonce": cordcore::discord::snowflake::nonce(),
                "analytics_location": "slash_ui",
            });
            if let Some(g) = guild {
                payload["guild_id"] = json!(g.to_string());
            }
            d.close();
            let w = w.clone();
            crate::rt::spawn_local(async move {
                if let Err(e) = c.call(move |r| async move { r.interact(payload).await }).await {
                    w.toast(&crate::ui::util::humanize(&e));
                }
            });
        }
    });
    body.append(&run);
}
