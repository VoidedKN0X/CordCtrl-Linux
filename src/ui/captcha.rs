// SPDX-License-Identifier: GPL-3.0-only
//! CAPTCHAs Discord asks for (when sending to someone new, for instance): Discord's hCaptcha in a
//! browser view, solved by you; the answer goes back with the request, as the web client does.

use cordcore::discord::rest::Captcha;

#[cfg(feature = "webview")]
use adw::prelude::*;
#[cfg(feature = "webview")]
use webkit6::prelude::*;

#[cfg(not(feature = "webview"))]
pub async fn solve(_c: Captcha) -> Option<String> {
    if let Some(w) = crate::ui::window::Window::current() {
        w.toast(crate::i18n::t("Discord wanted a CAPTCHA solved first."));
    }
    None
}

#[cfg(feature = "webview")]
fn page_html(c: &Captcha) -> String {
    let sitekey = serde_json::to_string(&c.sitekey).unwrap_or_default();
    let rqdata = serde_json::to_string(&c.rqdata.clone().unwrap_or_default()).unwrap_or_default();
    let dark = crate::theme::palette().dark;
    format!(
        r#"<!DOCTYPE html><html><head><meta name="viewport" content="width=device-width, initial-scale=1">
<style>body{{margin:0;display:flex;align-items:center;justify-content:center;min-height:100vh;background:{bg}}}</style>
<script>
function go(){{
  var id = hcaptcha.render('box', {{ sitekey: {sitekey}, theme: '{theme}', callback: function(t){{ window.webkit.messageHandlers.cord.postMessage(t); }} }});
  var rq = {rqdata};
  if (rq) {{ hcaptcha.setData(id, {{ rqdata: rq }}); }}
}}
</script>
<script src="https://js.hcaptcha.com/1/api.js?render=explicit&onload=go" async defer></script>
</head><body><div id="box"></div></body></html>"#,
        bg = if dark { "#111215" } else { "#F3F4F7" },
        theme = if dark { "dark" } else { "light" },
    )
}

/// Shows the CAPTCHA; the answer, or None when closed or not supported.
#[cfg(feature = "webview")]
pub async fn solve(c: Captcha) -> Option<String> {
    use crate::i18n::t;
    let win = crate::ui::window::Window::current()?;
    if c.service != "hcaptcha" || c.sitekey.is_empty() {
        win.toast(t("Discord wants a CAPTCHA CordCtrl can't show: do this in the Discord app."));
        return None;
    }
    let (tx, rx) = async_channel::bounded::<Option<String>>(1);
    let ucm = webkit6::UserContentManager::new();
    ucm.register_script_message_handler("cord", None);
    let tx2 = tx.clone();
    ucm.connect_script_message_received(Some("cord"), move |_, v| {
        let _ = tx2.try_send(Some(v.to_str().to_string()));
    });
    let session = webkit6::NetworkSession::new_ephemeral();
    let view = webkit6::WebView::builder().network_session(&session).user_content_manager(&ucm).vexpand(true).hexpand(true).build();
    view.set_size_request(320, 480);
    view.load_html(&page_html(&c), Some(&format!("{}/", crate::client::endpoints().web)));
    let d = adw::Dialog::builder().title(t("Are you human?")).content_width(400).content_height(620).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    col.append(&gtk::Label::builder().label(t("Discord wants this solved before it goes on.")).wrap(true).margin_start(16).margin_end(16).css_classes(["dim-label"]).build());
    col.append(&view);
    tv.set_content(Some(&col));
    d.set_child(Some(&tv));
    let tx3 = tx.clone();
    d.connect_closed(move |_| {
        let _ = tx3.try_send(None);
    });
    d.present(Some(win.widget()));
    let answer = rx.recv().await.ok().flatten();
    d.close();
    answer
}
