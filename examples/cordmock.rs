// SPDX-License-Identifier: GPL-3.0-only
//! The local Discord stand-in on its own, for trying CordCtrl without an account:
//!   cordmock [port] [--chatter]     (then CORDCTRL_TEST=1 CORDCTRL_MOCK=http://127.0.0.1:<port>
//!                                     CORDCTRL_TEST_TOKEN=mock-token.for-tests-only.0000 cordctrl)

#[path = "../tests/mock/mod.rs"]
mod mock;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let port = args.iter().skip(1).find_map(|a| a.parse().ok()).unwrap_or(47811);
    let chatter = args.iter().any(|a| a == "--chatter");
    let m = mock::start(mock::Options { port, chatter, approve_after: std::time::Duration::from_secs(4), ..Default::default() }).await;
    println!("mock Discord at {} (token {})", m.base, mock::TOKEN);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
    }
}
