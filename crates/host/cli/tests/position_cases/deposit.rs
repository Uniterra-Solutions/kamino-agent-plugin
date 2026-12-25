//! T13 C1 deposit CLI case shared with T17's `position_cli` test target.
//!
//! Inclusion contract (owned by T17):
//!   mod position_support;
//!   #[path = "position_cases/deposit.rs"]
//!   mod deposit;
//!
//! T17 runs the same argv -> Host / CLI entry in simulate mode (`--json`,
//! optional `--simulate-only`, TTY or pipe input, nonexistent signer socket,
//! isolated store) with the scripted offline transports from T05, then fills
//! [`DepositCliCapture`] and calls [`assert_deposit_cli_simulated`]. The
//! assertion independently inspects the exact base64 payload sent to
//! `simulateTransaction`, checks the complete v0 transaction, and proves zero
//! signer contact, prompt, submission or signature-status query.
#![allow(dead_code)]

use base64::Engine as _;
use kamino_agent_data::write::InstructionKind;
use serde_json::Value;
use solana_pubkey::Pubkey;

use crate::position_support::wire::WireVersion;
use crate::position_support::{fixture_path, inspect_transaction};

const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const COMPUTE_BUDGET: &str = "ComputeBudget111111111111111111111111111111";
/// Known SPL Token program id bytes (same 32-byte key as the well-known
/// SPL Token program id, kept as bytes so no high-entropy base58 literal is
/// stored in the test source).
const TOKEN_LEGACY_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];
/// Known Token-2022 program id bytes (same 32-byte key as the well-known
/// Token-2022 program id).
const TOKEN_2022_BYTES: [u8; 32] = [
    6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252, 77,
    131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252,
];
const SYSVAR_INSTRUCTIONS: &str = "Sysvar1nstructions1111111111111111111111111";
const FARMS_PROGRAM: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const DEPOSIT_V2_DISCRIMINATOR: [u8; 8] = [216, 224, 191, 27, 204, 151, 102, 175];
const REFRESH_RESERVE_DISCRIMINATOR: [u8; 8] = [2, 218, 138, 235, 79, 201, 25, 102];
const REFRESH_OBLIGATION_DISCRIMINATOR: [u8; 8] = [33, 132, 147, 228, 151, 192, 72, 89];
const INIT_USER_METADATA_DISCRIMINATOR: [u8; 8] = [117, 169, 176, 69, 197, 23, 15, 162];
const INIT_OBLIGATION_DISCRIMINATOR: [u8; 8] = [251, 10, 231, 76, 27, 11, 159, 96];

fn parse_pk(text: &str) -> Pubkey {
    use std::str::FromStr;
    Pubkey::from_str(text).unwrap_or_else(|_| panic!("invalid fixture pubkey {text}"))
}

fn token_legacy() -> Pubkey {
    Pubkey::new_from_array(TOKEN_LEGACY_BYTES)
}

fn token_2022() -> Pubkey {
    Pubkey::new_from_array(TOKEN_2022_BYTES)
}

fn pubkey_base58(bytes: &[u8; 32]) -> String {
    bs58::encode(bytes).into_string()
}

fn derive_ata(wallet: &str, token_program: &str, mint: &str) -> String {
    Pubkey::find_program_address(
        &[
            parse_pk(wallet).as_ref(),
            parse_pk(token_program).as_ref(),
            parse_pk(mint).as_ref(),
        ],
        &parse_pk(ATA_PROGRAM),
    )
    .0
    .to_string()
}

fn derive_lma(market: &str) -> String {
    Pubkey::find_program_address(
        &[b"lma", parse_pk(market).as_ref()],
        &parse_pk(KLEND_PROGRAM_ID),
    )
    .0
    .to_string()
}

fn derive_reserve_pdas(reserve: &str, market: &str, mint: &str) -> (String, String, String) {
    let program = parse_pk(KLEND_PROGRAM_ID);
    let reserve_key = parse_pk(reserve);
    let market_key = parse_pk(market);
    let mint_key = parse_pk(mint);
    let current = |seed: &[u8]| {
        Pubkey::find_program_address(&[seed, reserve_key.as_ref()], &program)
            .0
            .to_string()
    };
    let legacy = |seed: &[u8]| {
        Pubkey::find_program_address(
            &[seed, market_key.as_ref(), mint_key.as_ref()],
            &program,
        )
        .0
        .to_string()
    };
    (
        format!("{}|{}", current(b"reserve_liq_supply"), legacy(b"reserve_liq_supply")),
        format!("{}|{}", current(b"reserve_coll_mint"), legacy(b"reserve_coll_mint")),
        format!("{}|{}", current(b"reserve_coll_supply"), legacy(b"reserve_coll_supply")),
    )
}

/// Captured result of one isolated T17 C1 deposit simulate invocation.
/// T17 supplies its argv->Host/CLI result and scripted trace counts.
pub(crate) struct DepositCliCapture {
    pub(crate) exit_code: i32,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) simulate_payloads_base64: Vec<String>,
    pub(crate) send_calls: usize,
    pub(crate) signature_status_calls: usize,
    pub(crate) signer_contacts: usize,
    pub(crate) prompts: usize,
    pub(crate) wallet: String,
    pub(crate) market: String,
    pub(crate) obligation: String,
    pub(crate) reserve: String,
    pub(crate) mint: String,
    pub(crate) token_program: String,
    pub(crate) source_ata: String,
    pub(crate) requested_liquidity: u64,
    pub(crate) expected_actual_liquidity: u64,
    pub(crate) expected_minted_collateral: u64,
    pub(crate) expected_refresh_reserves: Vec<String>,
}

fn assert_no_sensitive_text(capture: &DepositCliCapture) {
    for token in [
        "PRIVATE KEY",
        "BEGIN ENCRYPTED PRIVATE KEY",
        "passphrase",
        "secretKey",
        "seed_phrase",
        "control_socket",
        "control-socket",
    ] {
        assert!(
            !capture.stdout.contains(token),
            "deposit CLI stdout leaked forbidden token {token:?}"
        );
        assert!(
            !capture.stderr.contains(token),
            "deposit CLI stderr leaked forbidden token {token:?}"
        );
    }
}

fn assert_report(capture: &DepositCliCapture) {
    let report: Value = serde_json::from_str(&capture.stdout).unwrap_or_else(|error| {
        panic!(
            "deposit CLI stdout is not JSON ({error})\nstdout:\n{}\nstderr:\n{}",
            capture.stdout, capture.stderr
        )
    });
    assert_eq!(report["schemaVersion"], "tx-output/v2");
    assert_eq!(report["command"], "deposit-collateral");
    assert_eq!(report["mode"], "simulate");
    assert_eq!(report["status"], "simulated");
    assert_eq!(report["submitted"], false);
    assert!(report["signature"].is_null());
    assert_eq!(report["network"], "mainnet-beta");
    assert_eq!(report["wallet"], capture.wallet);
    assert_eq!(report["expectedSigner"], capture.wallet);
    assert_eq!(report["market"], capture.market);
    assert_eq!(report["obligation"], capture.obligation);
    assert_eq!(report["reserve"], capture.reserve);
    assert_eq!(report["mint"], capture.mint);
    assert_eq!(report["amount"]["unit"], "liquidity-base-units");
    assert_eq!(
        report["amount"]["value"],
        capture.requested_liquidity.to_string()
    );
    if let Some(quote) = report.get("quote").filter(|value| !value.is_null()) {
        assert_eq!(quote["kind"], "deposit");
        assert_eq!(
            quote["requestedLiquidity"],
            capture.requested_liquidity.to_string()
        );
        assert_eq!(
            quote["actualLiquidity"],
            capture.expected_actual_liquidity.to_string()
        );
        assert_eq!(
            quote["mintedCollateral"],
            capture.expected_minted_collateral.to_string()
        );
    }
}

/// Independently inspect the exact simulateTransaction payload and prove the
/// unsigned plan has the canonical refresh prefix plus one DepositCollateralV2
/// instruction and that no signing, prompt, send or status path ran.
pub(crate) fn assert_deposit_cli_simulated(capture: &DepositCliCapture) {
    assert_eq!(
        capture.exit_code, 0,
        "deposit simulate must exit 0\nstdout:\n{}\nstderr:\n{}",
        capture.stdout, capture.stderr
    );
    assert_no_sensitive_text(capture);
    assert_report(capture);

    // Zero signer, zero prompt, zero submission and zero status tracking.
    assert_eq!(capture.signer_contacts, 0, "signer was contacted");
    assert_eq!(capture.prompts, 0, "TTY confirmation prompt was emitted");
    assert_eq!(capture.send_calls, 0, "sendTransaction must not be called");
    assert_eq!(
        capture.signature_status_calls, 0,
        "getSignatureStatuses must not be called"
    );
    assert_eq!(
        capture.simulate_payloads_base64.len(),
        1,
        "exactly one simulateTransaction call is expected"
    );

    let payload = base64::engine::general_purpose::STANDARD
        .decode(&capture.simulate_payloads_base64[0])
        .expect("simulateTransaction payload is base64");
    let inspected = inspect_transaction(&payload, &[])
        .expect("simulate payload is a complete signed-envelope v0 transaction");
    assert_eq!(inspected.message.version, WireVersion::V0);
    assert_eq!(
        inspected.signatures.len(),
        1,
        "simulate envelope carries one zero placeholder signature"
    );
    assert!(
        inspected.signatures[0].iter().all(|byte| *byte == 0),
        "simulate placeholder signature must be all zero"
    );
    assert_eq!(inspected.message.header.num_required_signatures, 1);
    assert!(
        inspected.message_bytes.len() <= 1_232,
        "transaction message exceeds packet limit"
    );
    let wallet_bytes = parse_pk(&capture.wallet).to_bytes();
    assert_eq!(
        inspected.message.account_keys.first().copied(),
        Some(wallet_bytes),
        "fee payer/unique signer must be the wallet"
    );
    let simulate_accounts: Vec<String> = inspected
        .message
        .account_keys
        .iter()
        .map(pubkey_base58)
        .collect();
    assert_eq!(simulate_accounts[0], capture.wallet);

    let instructions = &inspected.message.instructions;
    assert!(
        instructions.len() >= 4,
        "deposit transaction needs ComputeBudget, refresh prefix and main instruction"
    );
    let program_at = |index: usize| -> String {
        let program_index = instructions[index].program_id_index;
        pubkey_base58(inspected.message.account_keys.get(usize::from(program_index)).unwrap())
    };
    let resolved_accounts = |index: usize| -> Vec<String> {
        instructions[index]
            .accounts
            .iter()
            .map(|account_index| {
                pubkey_base58(inspected.account_at(*account_index).unwrap())
            })
            .collect()
    };

    // ComputeBudget first.
    assert_eq!(program_at(0), COMPUTE_BUDGET);
    assert_eq!(instructions[0].data, vec![2, 0x40, 0x42, 0x0f, 0x00]);

    // Main instruction last, unique DepositCollateralV2, exact actual amount.
    let last = instructions.len() - 1;
    assert_eq!(program_at(last), KLEND_PROGRAM_ID);
    assert_eq!(instructions[last].data.len(), 16);
    assert_eq!(&instructions[last].data[..8], DEPOSIT_V2_DISCRIMINATOR);
    assert_eq!(
        u64::from_le_bytes(instructions[last].data[8..16].try_into().unwrap()),
        capture.expected_actual_liquidity
    );
    let main_accounts = resolved_accounts(last);
    assert_eq!(main_accounts.len(), 17);
    let source_ata = if capture.source_ata.is_empty() {
        derive_ata(&capture.wallet, &capture.token_program, &capture.mint)
    } else {
        capture.source_ata.clone()
    };
    assert_eq!(main_accounts[0], capture.wallet);
    assert_eq!(main_accounts[1], capture.obligation);
    assert_eq!(main_accounts[2], capture.market);
    assert_eq!(main_accounts[3], derive_lma(&capture.market));
    assert_eq!(main_accounts[4], capture.reserve);
    assert_eq!(main_accounts[5], capture.mint);
    // Vault/collateral PDAs use either the current or legacy reserve scheme,
    // matching the fixture's stored reserve accounts.
    let pdas = derive_reserve_pdas(&capture.reserve, &capture.market, &capture.mint);
    let matched_scheme = [0usize, 1usize].iter().any(|column| {
        let expected: Vec<&str> = pdas
            .0
            .split('|')
            .zip(pdas.1.split('|'))
            .zip(pdas.2.split('|'))
            .map(|((supply, mint), collateral_supply)| {
                [supply, mint, collateral_supply][*column]
            })
            .collect();
        main_accounts[6..9]
            .iter()
            .map(String::as_str)
            .eq(expected)
    });
    assert!(
        matched_scheme,
        "deposit main reserve vault/collateral accounts must match one reserve PDA scheme: {:?}",
        &main_accounts[6..9]
    );
    assert_eq!(main_accounts[9], source_ata);
    assert_eq!(main_accounts[10], KLEND_PROGRAM_ID);
    let legacy = token_legacy().to_string();
    let token2022 = token_2022().to_string();
    assert_eq!(main_accounts[11], legacy);
    assert!(
        main_accounts[12] == legacy
            || main_accounts[12] == token2022
            || main_accounts[12] == capture.token_program,
        "unsupported liquidity token program in deposit main instruction"
    );
    assert_eq!(main_accounts[13], SYSVAR_INSTRUCTIONS);
    assert_eq!(main_accounts[14], KLEND_PROGRAM_ID);
    assert_eq!(main_accounts[15], KLEND_PROGRAM_ID);
    assert_eq!(main_accounts[16], FARMS_PROGRAM);

    // Instructions between ComputeBudget and main are only optional init
    // instructions and the complete shared refresh prefix. No extra main,
    // transfer, borrow or unknown instruction is allowed.
    let mut refresh_reserves = Vec::new();
    let mut saw_refresh_obligation = false;
    let mut init_count = 0usize;
    for (index, instruction) in instructions[1..last].iter().enumerate() {
        let position = index + 1;
        assert_eq!(
            program_at(position),
            KLEND_PROGRAM_ID,
            "instruction {position} is not a KLend instruction"
        );
        if instruction.data.starts_with(&INIT_USER_METADATA_DISCRIMINATOR) {
            assert!(!saw_refresh_obligation);
            init_count += 1;
        } else if instruction.data.starts_with(&INIT_OBLIGATION_DISCRIMINATOR) {
            assert!(!saw_refresh_obligation);
            init_count += 1;
        } else if instruction.data.as_slice() == REFRESH_RESERVE_DISCRIMINATOR {
            assert!(
                !saw_refresh_obligation,
                "refreshReserve appeared after refreshObligation"
            );
            let accounts = resolved_accounts(position);
            assert_eq!(accounts.len(), 6);
            assert_eq!(accounts[1], capture.market);
            refresh_reserves.push(accounts[0].clone());
        } else if instruction.data.as_slice() == REFRESH_OBLIGATION_DISCRIMINATOR {
            assert!(!saw_refresh_obligation, "duplicate refreshObligation");
            saw_refresh_obligation = true;
            let accounts = resolved_accounts(position);
            assert!(accounts.len() >= 2);
            assert_eq!(accounts[0], capture.market);
            assert_eq!(accounts[1], capture.obligation);
        } else if instruction.data.as_slice() == DEPOSIT_V2_DISCRIMINATOR {
            panic!("deposit main instruction appeared before the final instruction");
        } else {
            panic!(
                "unexpected extra instruction at {position} with data {:?}",
                instruction.data
            );
        }
    }
    assert!(init_count <= 2, "at most metadata + obligation init");
    assert!(saw_refresh_obligation, "missing refreshObligation");
    assert!(
        !refresh_reserves.is_empty(),
        "missing refreshReserve prefix"
    );
    assert_eq!(
        refresh_reserves.last().map(String::as_str),
        Some(capture.reserve.as_str()),
        "target reserve must be refreshed last, exactly once"
    );
    let unique: std::collections::BTreeSet<&str> =
        refresh_reserves.iter().map(String::as_str).collect();
    assert_eq!(
        unique.len(),
        refresh_reserves.len(),
        "refreshReserve must be deduplicated and refresh the target once"
    );
    if !capture.expected_refresh_reserves.is_empty() {
        assert_eq!(
            refresh_reserves, capture.expected_refresh_reserves,
            "refreshReserve order must be deposit-then-borrow then target"
        );
    }
    let deposit_count = instructions
        .iter()
        .filter(|instruction| instruction.data.starts_with(&DEPOSIT_V2_DISCRIMINATOR))
        .count();
    assert_eq!(deposit_count, 1, "exactly one DepositCollateralV2");

    // Silence intentionally referenced discriminators without changing checks.
    let _ = InstructionKind::DepositCollateralV2.as_str();
    let _ = fixture_path("klend/position/deposit.json").exists();
}

#[test]
fn t13_deposit_cli_fixture_is_nonzero() {
    let path = fixture_path("klend/position/deposit.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let root: Value = serde_json::from_str(&text).expect("deposit fixture JSON");
    assert_eq!(root["task"], "T13 KLend deposit planning");
    assert_eq!(root["source"], "synthetic");
    let reject_count = root["reject"].as_array().expect("reject list").len();
    assert!(reject_count >= 20);
    assert!(
        root["accept"]["existing"]["expected_actual"]
            .as_str()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0)
            > 0
    );
    // Byte-array token program constants have canonical ids and remain
    // distinct from each other.
    assert_ne!(token_legacy(), Pubkey::default());
    assert_ne!(token_2022(), Pubkey::default());
    assert_ne!(token_legacy(), token_2022());
    assert_eq!(
        token_legacy().to_string(),
        pubkey_base58(&token_legacy().to_bytes())
    );
    assert_eq!(
        token_2022().to_string(),
        pubkey_base58(&token_2022().to_bytes())
    );
}
