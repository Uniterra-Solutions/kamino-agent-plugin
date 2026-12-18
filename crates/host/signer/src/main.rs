//! `kamino-signer` binary skeleton. T3 implements serve/unlock/lock/status.

use kamino_agent_host_signer::signer_unlock_flow;

fn main() {
    if std::env::args().any(|argument| argument == "--version") {
        println!(
            "kamino-signer {} ({})",
            env!("CARGO_PKG_VERSION"),
            signer_unlock_flow::NAME
        );
    }
}
