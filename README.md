# CordCtrl for Linux phones

A native Discord client for Linux phones (postmarketOS / Phosh, aarch64 Alpine), written in Rust
with GTK4/libadwaita, in the Ctrl series' "Ctrl Tonal" look (its own colour is stone, #A8A29E;
"Colour from wallpaper" uses the phone's accent colour instead, on by default). No web view for the
app itself, no Electron: the web view is only used for Discord's own sign-in page and CAPTCHAs.

> **Discord's terms don't allow third-party clients.** Accounts using them can (rarely) be
> flagged. CordCtrl is built to behave like Discord's own web app (see "How it talks to Discord")
> and never automates anything, but using it is at your own risk. CordCtrl is not made by or
> affiliated with Discord.

## Features

- **Sign in** on Discord's own login page in a browser view (CAPTCHAs, two-factor codes and
  new-location checks are handled by Discord's page), or with a **QR code** scanned by the Discord
  app on another phone (Discord's remote auth). CordCtrl never sees your password. The token is
  kept only in the keyring (gnome-keyring); **Sign out** asks Discord to revoke it and removes
  everything about the account from the phone.
- **Servers** in your folders' order (folders open and close), unread (bold), mention counts, muted
  servers dimmed; long-press for "Mark as read" and notification settings.
- **Channel lists** with categories (open/close), text, announcement, forum, media, stage and voice
  channels, who's in voice channels, active threads under their channel, unread/mention/muted
  state; channels you can't see are hidden (permissions worked out like Discord does).
- **DMs and group DMs**, most recent first, with status and custom status; start a DM from your
  friends list or someone's profile.
- **Messages** with Discord markdown: bold, italics, underline, strikethrough, spoilers (tap to
  reveal), inline code and code blocks, quotes, headings, subtext, lists, masked and bare links,
  user/role/channel mentions, @everyone/@here, custom emoji (big when a message is only emoji),
  timestamps (`<t:…:R>` etc.), slash command mentions; edited marks, system messages (joins,
  pins, calls, boosts, threads…), forwarded messages, replies (tap to jump), "used /command" lines.
- **Attachments**: pictures and videos (full-screen viewer with swipe, pinch/double-tap zoom, save,
  open in browser), voice messages and audio (play in place), files (save); sending files (several,
  optionally as spoilers) through Discord's cloud upload like the web client.
- **Embeds** (link previews, bot embeds with fields, images, thumbnails, footers), GIFs (gifv),
  **stickers**, **polls** (vote, results), **buttons and select menus** of bots, newer layout
  components (text, sections, galleries, containers).
- **Reactions**: tap to add/remove, long-press to see who reacted, quick reactions and a full emoji
  picker (your servers' custom emoji and every Unicode emoji by category, with search).
- **Writing**: replies (ping the author or not), edit your messages (also Up in an empty field),
  delete, copy text or link, pin/unpin (with permission), mark unread, typing indicators both ways,
  suggestions for @people, roles, @everyone/@here, #channels, :emoji: and /commands, `:shortcodes:`
  turned into emoji, slow mode respected, messages that failed can be retried or deleted.
- **Slash commands**: listed per channel and runnable with a form for their options (text, numbers,
  yes/no, choices, people, channels, roles, subcommands).
- **Threads and forums**: forum posts with tags, first message and counts (active and archived), a
  channel's threads, new forum posts.
- **Member list** (as Discord sends it: hoisted roles, online, offline), **profiles** (banner colour,
  pronouns, bio, roles, member since, mutual servers, activity), **pinned messages**, **search**
  (server, channel or DM), **Mentions** tab (Discord's inbox).
- **Presence**: set your status (online, idle, do not disturb, invisible) and custom status (with
  emoji and clear time); you go idle after 10 minutes away, as with the web client.
- **Notifications** that follow your Discord notification settings (per server, channel and DM:
  all/mentions/nothing, mutes with end times, suppressed @everyone and role mentions, Do Not
  Disturb, @silent messages, blocked users), one notification per channel with its latest lines,
  "Mark as read" on it, taken away when you read the channel here or elsewhere; incoming DM calls
  are announced. Change those Discord settings from the server, channel and DM screens.
- **Background mode**: CordCtrl keeps its Gateway connection open with the window closed and starts
  at login (an XDG autostart entry, only while "Keep running in the background" is on). Its only
  regular wake-up is Discord's heartbeat (about every 41 s).
- Series features: app lock (PIN with PBKDF2 and a keyring pepper, fingerprint through fprintd,
  lock timeout), theme System/Light/Dark/Black, Colour from wallpaper, Reduce transparency, compact
  messages, 24-hour clock, pictures always / not on mobile data / on tap, link previews on/off,
  Enter sends, settings backup and restore (JSON), You page, default app for `discord://` links,
  English, Dutch, French and German.

## How it talks to Discord

CordCtrl presents itself exactly as Discord's web client does in the browser it signed in with
(WebKitGTK, i.e. Safari's engine on Linux): the same user agent, client properties
(`X-Super-Properties` with the web client's current build number, read from discord.com's app page
once a day), `X-Discord-Locale`, `X-Discord-Timezone`, `Origin`/`Referer`, cookies; API v9; the
Gateway with zlib-stream compression, the documented capabilities the web client enables (30717), `client_state`, resume
after drops and Discord's close codes; op 37 subscriptions for the server on screen (member list,
typing) and op 8 for missing members at most once per server per 30 s; read states acknowledged
when you read; REST rate limits obeyed per bucket (`X-RateLimit-*`, `retry_after`, global limits);
CAPTCHAs shown to you in Discord's hCaptcha and answered with the `X-Captcha-*` headers. Nothing
runs unless you do something (or to keep the connection alive). There is no push service Discord
offers to third-party apps, which is why the background connection exists; NtfyCtrl can't carry
Discord notifications.

## Install on the phone

```
sudo apk add gtk4.0 libadwaita gnome-keyring webkit2gtk-6.0 gst-plugins-good gst-libav
tar xzf CordCtrl-Linux-1.0.0-aarch64-alpine.tar.gz
cd CordCtrl-Linux-1.0.0-aarch64-alpine
sh install.sh            # sh install.sh --uninstall to remove
```

## Build

On a PC (never on the phone): `scripts/make-sysroot.sh` once (the phone's libraries, Alpine
aarch64, in `~/.cache/chatctrl-linux/sysroot-aarch64`), then `scripts/make-release.sh` for the
tarball, or `PHONE=user@phone scripts/install-phone.sh`. `cargo test --no-default-features` runs
the unit tests (markdown, rate limiter, permissions, settings protobuf, state and notification
rules, zlib stream…) and the protocol tests against a local mock of Discord (`tests/mock`, made-up
data only; `cargo run --example cordmock` runs it on its own).

Test hooks (only with `CORDCTRL_TEST=1`, which uses its own app ID, folders and keyring items):
`CORDCTRL_MOCK=http://127.0.0.1:<port>` (the mock), `CORDCTRL_TEST_TOKEN`, `CORDCTRL_TEST_KEYS_DIR`,
`CORDCTRL_TAB=servers|dms|mentions`, `CORDCTRL_PAGE=<target>` (`guild/<id>`, `channel/<id>[/<msg>]`,
`members/…`, `pins/…`, `search/…`, `profile/<user>[/<guild>]`, `notify/<guild>`, `threads/…`,
`forum`/`new-post/…`, `you`, `status`, `settings`, `signin-web`, `signin-qr`…),
`CORDCTRL_THEME`, `CORDCTRL_CHAT_TEST=send:<text>|reply:<text>|type:<text>|actions|viewer|react`,
`CORDCTRL_CHAT_SCROLL`, `CORDCTRL_TEST_CLOSE`, `CORDCTRL_TEST_QUIT`, `CORDCTRL_SIGNIN_UA`.

Emoji names come from GitHub's gemoji list (MIT licence).

## Licence

GPL-3.0-only.

## Not possible on Phosh (or not in CordCtrl)

**Voice and video**: joining voice channels, stage channels, DM calls, screen share and Go Live are
not in CordCtrl; voice channels show who's there, and incoming DM calls are announced so you can
answer in the Discord app. Discord voice needs its own UDP media protocol with Opus and, since
2025, end-to-end encryption (DAVE, MLS-based) on every call; a native implementation is possible in
principle but can't be verified without using a real account against Discord's servers, so it isn't
shipped half-working. **Push notifications** as the official app gets them (Firebase) don't exist
for third-party apps, so notifications come from CordCtrl's own background connection (and stop if
the phone kills it or loses the network). Account management (registration, password, 2FA setup,
Nitro, server administration, friend requests) is left to Discord's own apps; Nitro features
(other servers' emoji, bigger uploads) work as far as Discord allows them for your account but
CordCtrl can't tell in advance. Lottie (animated vector) stickers show as their name. Android-only
behaviour (hiding from screenshots and recents, app shortcuts beyond the .desktop actions
"Messages" and "Mentions") isn't available on Phosh.
