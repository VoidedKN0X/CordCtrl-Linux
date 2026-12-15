# CordCtrl for Linux phones: development

Notes for building and testing CordCtrl. For what the app does and how to install it, see README.md.

## Build

On a PC (never on the phone): `scripts/make-sysroot.sh` once (the phone's libraries, Alpine
aarch64, in `~/.cache/chatctrl-linux/sysroot-aarch64`), then `scripts/make-release.sh` for the
tarball, or `PHONE=user@phone scripts/install-phone.sh`. `cargo test --no-default-features` runs
the unit tests (markdown, rate limiter, permissions, settings protobuf, state and notification
rules, zlib stream…) and the protocol tests against a local mock of Discord (`tests/mock`, made-up
data only; `cargo run --example cordmock` runs it on its own).

Test hooks exist only in builds with the `testhooks` feature (`scripts/build-phone.sh --release --features testhooks`); release builds never have them. They work only with `CORDCTRL_TEST=1` (which uses its own app ID, folders and keyring items):
`CORDCTRL_MOCK=http://127.0.0.1:<port>` (the mock), `CORDCTRL_TEST_TOKEN`, `CORDCTRL_TEST_KEYS_DIR`,
`CORDCTRL_TAB=servers|dms|mentions`, `CORDCTRL_PAGE=<target>` (`guild/<id>`, `channel/<id>[/<msg>]`,
`members/…`, `pins/…`, `search/…`, `profile/<user>[/<guild>]`, `notify/<guild>`, `threads/…`,
`forum`/`new-post/…`, `you`, `status`, `settings`, `signin-web`, `signin-qr`…),
`CORDCTRL_THEME`, `CORDCTRL_CHAT_TEST=send:<text>|reply:<text>|type:<text>|actions|viewer|react`,
`CORDCTRL_CHAT_SCROLL`, `CORDCTRL_TEST_CLOSE`, `CORDCTRL_TEST_QUIT`, `CORDCTRL_SIGNIN_UA`.

Emoji names come from GitHub's gemoji list (MIT licence).

Blur (blurbar.rs, shared by every Ctrl app) in test builds: `CORDCTRL_TEST_FRAMES=<s>[,<s>]` scrolls the biggest list under the floating bar and prints frame times; `CTRL_BLUR=0` (no blur), `CTRL_BLUR_RADIUS=<dp>`, `CTRL_BLUR_DOWNSCALE=<n>`.

`CORDCTRL_TEST_SOAK=<s>` steps through the screens every <s> seconds for long runs (memory, threads, file descriptors; `CORDCTRL_TEST_SOAK_ONLY=a,b` for some of them) and `CTRL_TEST_RELEASE=1` reports whether each closed screen was freed (shared `src/ui/soak.rs` and `src/ui/release.rs`). `CORDCTRL_TEST_FONT=1.25` (or `CTRL_FONT_SCALE=1.25`) makes the text as large as the phone's 1.25 text size and reports what sticks out of the window. `CORDCTRL_TEST_AUTOSTART=1` lets a test instance write its autostart entry (temporary HOME only).

## Releases

Releases are built by GitHub Actions, not on the PC (`.github/workflows/ci.yml`): bump `version` in
`Cargo.toml`, write the release note as the commit message's body, push to main. The tests run first;
then `scripts/make-release.sh` builds the tarball natively on aarch64 in Alpine edge, and the release is
published with the tarball, its SHA-256 and a build attestation.
