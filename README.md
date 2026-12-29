# CordCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/CordCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/CordCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/CordCtrl-Linux?label=release)](https://github.com/VoidedKN0X/CordCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

A native Discord client for Linux phones (postmarketOS / Phosh, aarch64 Alpine), written in Rust
with GTK4/libadwaita, in the Ctrl series' "Ctrl Tonal" look (its own colour is stone, #A8A29E;
"Colour from wallpaper" uses the phone's accent colour instead, on by default). No web view for the
app itself, no Electron: the web view is only used for Discord's own sign-in page and CAPTCHAs.

> **Discord's terms don't allow third-party clients.** Accounts using them can (rarely) be
> flagged. CordCtrl is built to behave like Discord's own web app (see "How it talks to Discord")
> and never automates anything, but using it is at your own risk. CordCtrl is not made by or
> affiliated with Discord.

## Screenshots

<p>
  <img src="data/screenshots/1-channel.png" width="200" alt="A channel with reactions, polls, replies and threads">
  <img src="data/screenshots/2-server.png" width="200" alt="A server&#x27;s channels, threads and voice channels">
  <img src="data/screenshots/3-messages.png" width="200" alt="Direct and group messages">
</p>

## Features

- **Sign in** on Discord's own login page in a browser view (CAPTCHAs, two-factor codes and
  new-location checks are handled by Discord's page), or with a **QR code** scanned by the Discord
  app on another phone (Discord's remote auth). CordCtrl never sees your password. The token is
  kept only in the keyring (gnome-keyring), and with the app lock on it is encrypted there with the
  lock's key, so it can't be read before CordCtrl was unlocked (after a restart of the phone,
  notifications start again at the first unlock); **Sign out** asks Discord to revoke it and removes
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
  components (text, sections, galleries, containers). Pictures in embeds only ever load from
  Discord's own media proxy and CDN, never from the linked site, so that site doesn't learn your
  address or that you read the message.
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
  "Reply" (opens the chat with the message quoted) and "Mark as read" on it, taken away when you read the channel here or elsewhere; incoming DM calls
  are announced. Change those Discord settings from the server, channel and DM screens.
- **Background mode**: CordCtrl keeps its Gateway connection open with the window closed and starts
  at login (an XDG autostart entry, only while "Run in the background" is on). Its only
  regular wake-up is Discord's heartbeat (about every 41 s).
- Series features: app lock (PIN with PBKDF2 and a keyring pepper, fingerprint through fprintd,
  lock timeout), theme System/Light/Dark/Black, Colour from wallpaper, Reduce transparency, compact
  messages, 24-hour clock, pictures always / not on mobile data / on tap, link previews on/off,
  Enter sends, settings backup and restore (JSON), You page, default app for `discord://` links,
  English, Dutch, French and German.
- **Short vibrations** when you switch tabs, flip a switch, react to a message or type your PIN; a
  firmer one when you hold a message and after a wrong PIN. They follow the phone's own feedback
  setting (feedbackd): on silent nothing vibrates. The app has no switch of its own for them.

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

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add cordctrl
```

It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

```
sudo apk add gtk4.0 libadwaita gnome-keyring webkit2gtk-6.0 gst-plugins-good gst-libav
tar xzf CordCtrl-Linux-<version>-aarch64-alpine.tar.gz
cd CordCtrl-Linux-<version>-aarch64-alpine
sh install.sh            # sh install.sh --uninstall to remove
```

## Built by GitHub

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum CordCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify CordCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/CordCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Privacy

CordCtrl has no server of its own and no analytics. It only talks to:

- **Discord**: its site, API, Gateway and picture servers
- **hCaptcha**, only when Discord asks for a CAPTCHA, to show it

Pictures in link previews come through Discord, never from the linked site. The links on the You page
and the links you tap open in your browser.

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/CordCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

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

Building from source and testing: see [DEVELOPMENT.md](DEVELOPMENT.md).

## Support the project

CordCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/CordCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| ArrCtrl | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| AuthCtrl | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
| BeamCtrl | TV remote for phones with an IR blaster | [BeamCtrl](https://github.com/VoidedKN0X/BeamCtrl) | – |
| BinCtrl | Waste collection calendar for Belgium, with reminders | [BinCtrl](https://github.com/VoidedKN0X/BinCtrl) | [BinCtrl-Linux](https://github.com/VoidedKN0X/BinCtrl-Linux) |
| CallCtrl | Phone app: dialer, call history and in-call screen | [CallCtrl](https://github.com/VoidedKN0X/CallCtrl) | – |
| CameraCtrl | Private camera with RAW (DNG) on every lens | [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) | [CameraCtrl-Linux](https://github.com/VoidedKN0X/CameraCtrl-Linux) |
| ChatCtrl | Matrix chat client for matrix.org and self-hosted Synapse | [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) | [ChatCtrl-Linux](https://github.com/VoidedKN0X/ChatCtrl-Linux) |
| ClockCtrl | Alarms, timers, stopwatch and world clock | [ClockCtrl](https://github.com/VoidedKN0X/ClockCtrl) | [ClockCtrl-Linux](https://github.com/VoidedKN0X/ClockCtrl-Linux) |
| ContactCtrl | Contacts: browse, edit, import and export | [ContactCtrl](https://github.com/VoidedKN0X/ContactCtrl) | – |
| **CordCtrl** (this app) | Unofficial, native Discord client | [CordCtrl](https://github.com/VoidedKN0X/CordCtrl) | [CordCtrl-Linux](https://github.com/VoidedKN0X/CordCtrl-Linux) |
| CraftyCtrl | Manage Minecraft servers on Crafty Controller | [CraftyCtrl](https://github.com/VoidedKN0X/CraftyCtrl) | [CraftyCtrl-Linux](https://github.com/VoidedKN0X/CraftyCtrl-Linux) |
| DateCtrl | Calendar for the calendars on your phone and your accounts | [DateCtrl](https://github.com/VoidedKN0X/DateCtrl) | [DateCtrl-Linux](https://github.com/VoidedKN0X/DateCtrl-Linux) |
| DiagCtrl | Offline phone tests and reports | [DiagCtrl](https://github.com/VoidedKN0X/DiagCtrl) | – |
| DocCtrl | Private, offline viewer for PDFs, e-books and comics | [DocCtrl](https://github.com/VoidedKN0X/DocCtrl) | [DocCtrl-Linux](https://github.com/VoidedKN0X/DocCtrl-Linux) |
| FilesCtrl | File manager with NFS, SMB, SFTP, FTP and WebDAV | [FilesCtrl](https://github.com/VoidedKN0X/FilesCtrl) | [FilesCtrl-Linux](https://github.com/VoidedKN0X/FilesCtrl-Linux) |
| FluxCtrl | Native Fluxer chat client with voice and video calls | [FluxCtrl](https://github.com/VoidedKN0X/FluxCtrl) | [FluxCtrl-Linux](https://github.com/VoidedKN0X/FluxCtrl-Linux) |
| FrigateCtrl | Watch and review your Frigate NVR cameras | [FrigateCtrl](https://github.com/VoidedKN0X/FrigateCtrl) | [FrigateCtrl-Linux](https://github.com/VoidedKN0X/FrigateCtrl-Linux) |
| GalleryCtrl | Private, offline gallery with an encrypted vault | [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl) | [GalleryCtrl-Linux](https://github.com/VoidedKN0X/GalleryCtrl-Linux) |
| HomeCtrl | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
| ImmichCtrl | Photos and backup for your Immich server | [ImmichCtrl](https://github.com/VoidedKN0X/ImmichCtrl) | [ImmichCtrl-Linux](https://github.com/VoidedKN0X/ImmichCtrl-Linux) |
| JellyCtrl | Movies, shows, music and Live TV from Jellyfin | [JellyCtrl](https://github.com/VoidedKN0X/JellyCtrl) | [JellyCtrl-Linux](https://github.com/VoidedKN0X/JellyCtrl-Linux) |
| LijnCtrl | Live De Lijn bus and tram departures | [LijnCtrl](https://github.com/VoidedKN0X/LijnCtrl) | [LijnCtrl-Linux](https://github.com/VoidedKN0X/LijnCtrl-Linux) |
| LinkCtrl | Connect your phone and computer (KDE Connect) | [LinkCtrl](https://github.com/VoidedKN0X/LinkCtrl) | [LinkCtrl-Linux](https://github.com/VoidedKN0X/LinkCtrl-Linux) |
| LumenCtrl | Private, offline photo and video editor | [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) | [LumenCtrl-Linux](https://github.com/VoidedKN0X/LumenCtrl-Linux) |
| MailCtrl | Email for Gmail and Proton Mail | [MailCtrl](https://github.com/VoidedKN0X/MailCtrl) | [MailCtrl-Linux](https://github.com/VoidedKN0X/MailCtrl-Linux) |
| MapsCtrl | Private, offline maps and navigation | [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl) | [MapsCtrl-Linux](https://github.com/VoidedKN0X/MapsCtrl-Linux) |
| MemoCtrl | Notes on your Memos server | [MemoCtrl](https://github.com/VoidedKN0X/MemoCtrl) | [MemoCtrl-Linux](https://github.com/VoidedKN0X/MemoCtrl-Linux) |
| NaviCtrl | Music player for Navidrome servers | [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl) | [NaviCtrl-Linux](https://github.com/VoidedKN0X/NaviCtrl-Linux) |
| NtfyCtrl | Shared ntfy push service for the Ctrl apps, with topics and history | – | [NtfyCtrl-Linux](https://github.com/VoidedKN0X/NtfyCtrl-Linux) |
| PaperCtrl | Scan and browse documents on Paperless-ngx | [PaperCtrl](https://github.com/VoidedKN0X/PaperCtrl) | [PaperCtrl-Linux](https://github.com/VoidedKN0X/PaperCtrl-Linux) |
| PrintCtrl | Bambu Lab printers through Bambuddy, and Spoolman spools | [PrintCtrl](https://github.com/VoidedKN0X/PrintCtrl) | [PrintCtrl-Linux](https://github.com/VoidedKN0X/PrintCtrl-Linux) |
| ProxCtrl | Manage your Proxmox VE server | [ProxCtrl](https://github.com/VoidedKN0X/ProxCtrl) | [ProxCtrl-Linux](https://github.com/VoidedKN0X/ProxCtrl-Linux) |
| RecorderCtrl | Private, offline voice recorder | [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) | [RecorderCtrl-Linux](https://github.com/VoidedKN0X/RecorderCtrl-Linux) |
| ReelCtrl | Video and music player for the files on your phone and network streams | [ReelCtrl](https://github.com/VoidedKN0X/ReelCtrl) | [ReelCtrl-Linux](https://github.com/VoidedKN0X/ReelCtrl-Linux) |
| RideCtrl | Offline maintenance, fuel and mod log for your vehicles | [RideCtrl](https://github.com/VoidedKN0X/RideCtrl) | [RideCtrl-Linux](https://github.com/VoidedKN0X/RideCtrl-Linux) |
| SeerrCtrl | Request movies and shows on Seerr / Jellyseerr | [SeerrCtrl](https://github.com/VoidedKN0X/SeerrCtrl) | [SeerrCtrl-Linux](https://github.com/VoidedKN0X/SeerrCtrl-Linux) |
| SendCtrl | Send files and text to nearby devices with LocalSend | [SendCtrl](https://github.com/VoidedKN0X/SendCtrl) | [SendCtrl-Linux](https://github.com/VoidedKN0X/SendCtrl-Linux) |
| ShutterCtrl | Remote control and photo transfer for Canon cameras | [ShutterCtrl](https://github.com/VoidedKN0X/ShutterCtrl) | – |
| SkyCtrl | Weather, air quality, pollen and warnings for your places | [SkyCtrl](https://github.com/VoidedKN0X/SkyCtrl) | [SkyCtrl-Linux](https://github.com/VoidedKN0X/SkyCtrl-Linux) |
| SoundCtrl | JBL headphones and speakers, without the account | [SoundCtrl](https://github.com/VoidedKN0X/SoundCtrl) | – |
| SumCtrl | Offline calculator, unit converter and work tools | [SumCtrl](https://github.com/VoidedKN0X/SumCtrl) | [SumCtrl-Linux](https://github.com/VoidedKN0X/SumCtrl-Linux) |
| SynapseCtrl | Administer your Matrix Synapse server | [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl) | [SynapseCtrl-Linux](https://github.com/VoidedKN0X/SynapseCtrl-Linux) |
| TalkCtrl | Cardo intercom settings, radio and updates | [TalkCtrl](https://github.com/VoidedKN0X/TalkCtrl) | – |
| TapoCtrl | Tapo plugs, bulbs and cameras on your home network | [TapoCtrl](https://github.com/VoidedKN0X/TapoCtrl) | [TapoCtrl-Linux](https://github.com/VoidedKN0X/TapoCtrl-Linux) |
| TextCtrl | Private SMS and MMS messaging | [TextCtrl](https://github.com/VoidedKN0X/TextCtrl) | – |
| TrueCtrl | Monitor and manage your TrueNAS server | [TrueCtrl](https://github.com/VoidedKN0X/TrueCtrl) | [TrueCtrl-Linux](https://github.com/VoidedKN0X/TrueCtrl-Linux) |
| TubeCtrl | YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow | [TubeCtrl](https://github.com/VoidedKN0X/TubeCtrl) | [TubeCtrl-Linux](https://github.com/VoidedKN0X/TubeCtrl-Linux) |
| VaultCtrl | Bitwarden and Vaultwarden password manager | [VaultCtrl](https://github.com/VoidedKN0X/VaultCtrl) | [VaultCtrl-Linux](https://github.com/VoidedKN0X/VaultCtrl-Linux) |
| WakeCtrl | Keep the screen awake, per app or while charging | [WakeCtrl](https://github.com/VoidedKN0X/WakeCtrl) | – |
| WrtCtrl | Manage your OpenWrt router | [WrtCtrl](https://github.com/VoidedKN0X/WrtCtrl) | [WrtCtrl-Linux](https://github.com/VoidedKN0X/WrtCtrl-Linux) |

## License

GPL-3.0-only.
