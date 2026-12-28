//! `uniclaviger-signer` binary: independent Signer Host with `serve`, `unlock`,
//! `lock` and `status` subcommands.

use std::path::PathBuf;

use uniclaviger_data::signer::{EvmAddress, EvmPublicKey, SignerKeySlot, SignerProvider};
use uniclaviger_data::write::{SignerPublicKey, SignerSocketPath, WriteErrorCode};
use uniclaviger_host_signer::{
    SignerHostConfig, SlotControlError, SlotControlResponse, lock_command, lock_slot_command,
    serve, signer_unlock_flow, status_command, status_slot_command, unlock_command,
    unlock_slot_command,
};
use uniclaviger_openssl_signer::ControlResponse;

fn fail(code: WriteErrorCode) -> ! {
    eprintln!("{}", code.as_str());
    std::process::exit(1);
}

fn print_usage() {
    println!(
        "uniclaviger-signer {}\n\n\
         USAGE:\n  \
         uniclaviger-signer serve --socket <path> --control-socket <path> --key <encrypted-pem> --public-key <base58> [--evm-key <encrypted-pem> --evm-public-key <0x-hex> --evm-address <0x-hex>] [--idle-timeout <secs>] [--provider openssl|hardware] [--openssl-path <path>] [--max-frame-bytes <n>] [--max-unlock-attempts <n>] [--cooldown-secs <n>] [--socket-timeout-secs <n>]\n  \
         uniclaviger-signer unlock --control-socket <path> [--passphrase-fd <n>] [--slot solana_ed25519|evm_ecdsa]\n  \
         uniclaviger-signer lock --control-socket <path> [--slot solana_ed25519|evm_ecdsa]\n  \
         uniclaviger-signer status --control-socket <path> [--slot solana_ed25519|evm_ecdsa]\n  \
         uniclaviger-signer --version",
        env!("CARGO_PKG_VERSION")
    );
}

fn parse_socket(value: &str) -> Result<SignerSocketPath, WriteErrorCode> {
    SignerSocketPath::parse(value).map_err(|_| WriteErrorCode::ContractViolation)
}

fn parse_public_key(value: &str) -> Result<SignerPublicKey, WriteErrorCode> {
    SignerPublicKey::parse(value).map_err(|_| WriteErrorCode::ContractViolation)
}

fn parse_evm_public_key(value: &str) -> Result<EvmPublicKey, WriteErrorCode> {
    EvmPublicKey::parse(value).map_err(|_| WriteErrorCode::ContractViolation)
}

fn parse_evm_address(value: &str) -> Result<EvmAddress, WriteErrorCode> {
    EvmAddress::parse(value).map_err(|_| WriteErrorCode::ContractViolation)
}

fn parse_slot(value: &str) -> Result<SignerKeySlot, WriteErrorCode> {
    match value {
        "solana_ed25519" => Ok(SignerKeySlot::SolanaEd25519),
        "evm_ecdsa" => Ok(SignerKeySlot::EvmEcdsa),
        _ => Err(WriteErrorCode::ContractViolation),
    }
}

fn exit_slot_error(error: SlotControlError) -> ! {
    eprintln!("{}", error.as_str());
    std::process::exit(1);
}

fn parse_u64(value: &str) -> Result<u64, WriteErrorCode> {
    value
        .parse::<u64>()
        .map_err(|_| WriteErrorCode::ContractViolation)
}

fn parse_u32(value: &str) -> Result<u32, WriteErrorCode> {
    value
        .parse::<u32>()
        .map_err(|_| WriteErrorCode::ContractViolation)
}

fn parse_i32_nonneg(value: &str) -> Result<i32, WriteErrorCode> {
    let parsed = value
        .parse::<i32>()
        .map_err(|_| WriteErrorCode::ContractViolation)?;
    if parsed < 0 {
        return Err(WriteErrorCode::ContractViolation);
    }
    Ok(parsed)
}

fn parse_provider(value: &str) -> Result<SignerProvider, WriteErrorCode> {
    match value {
        "openssl" => Ok(SignerProvider::OpenSsl),
        "hardware" => Ok(SignerProvider::Hardware),
        _ => Err(WriteErrorCode::SignerProviderUnsupported),
    }
}

fn parse_socket_flag(
    name: &str,
    args: &[String],
    index: &mut usize,
) -> Result<String, WriteErrorCode> {
    let flag = format!("--{name}");
    if args[*index] != flag {
        return Err(WriteErrorCode::ContractViolation);
    }
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or(WriteErrorCode::ContractViolation)
}

fn parse_control_socket_and_slot(
    args: &[String],
) -> Result<(SignerSocketPath, Option<SignerKeySlot>), WriteErrorCode> {
    let mut socket: Option<SignerSocketPath> = None;
    let mut slot: Option<SignerKeySlot> = None;
    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "--control-socket" => {
                if socket.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("control-socket", args, &mut index)?;
                socket = Some(parse_socket(&value)?);
            }
            "--slot" => {
                if slot.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("slot", args, &mut index)?;
                slot = Some(parse_slot(&value)?);
            }
            _ => return Err(WriteErrorCode::ContractViolation),
        }
        index += 1;
    }
    Ok((socket.ok_or(WriteErrorCode::ContractViolation)?, slot))
}

fn run_serve(args: &[String]) -> Result<(), WriteErrorCode> {
    let mut socket: Option<SignerSocketPath> = None;
    let mut control_socket: Option<SignerSocketPath> = None;
    let mut key: Option<PathBuf> = None;
    let mut public_key: Option<SignerPublicKey> = None;
    let mut evm_key: Option<PathBuf> = None;
    let mut evm_public_key: Option<EvmPublicKey> = None;
    let mut evm_address: Option<EvmAddress> = None;
    let mut idle_timeout = None;
    let mut provider = None;
    let mut openssl_path: Option<PathBuf> = None;
    let mut max_frame_bytes = None;
    let mut max_unlock_attempts = None;
    let mut cooldown_secs = None;
    let mut socket_timeout_secs = None;

    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "--socket" => {
                if socket.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("socket", args, &mut index)?;
                socket = Some(parse_socket(&value)?);
            }
            "--control-socket" => {
                if control_socket.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("control-socket", args, &mut index)?;
                control_socket = Some(parse_socket(&value)?);
            }
            "--key" => {
                if key.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("key", args, &mut index)?;
                key = Some(PathBuf::from(value));
            }
            "--public-key" => {
                if public_key.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("public-key", args, &mut index)?;
                public_key = Some(parse_public_key(&value)?);
            }
            "--evm-key" => {
                if evm_key.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("evm-key", args, &mut index)?;
                evm_key = Some(PathBuf::from(value));
            }
            "--evm-public-key" => {
                if evm_public_key.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("evm-public-key", args, &mut index)?;
                evm_public_key = Some(parse_evm_public_key(&value)?);
            }
            "--evm-address" => {
                if evm_address.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("evm-address", args, &mut index)?;
                evm_address = Some(parse_evm_address(&value)?);
            }
            "--idle-timeout" => {
                if idle_timeout.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("idle-timeout", args, &mut index)?;
                idle_timeout = Some(parse_u64(&value)?);
            }
            "--provider" => {
                if provider.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("provider", args, &mut index)?;
                provider = Some(parse_provider(&value)?);
            }
            "--openssl-path" => {
                if openssl_path.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("openssl-path", args, &mut index)?;
                openssl_path = Some(PathBuf::from(value));
            }
            "--max-frame-bytes" => {
                if max_frame_bytes.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("max-frame-bytes", args, &mut index)?;
                max_frame_bytes = Some(parse_u32(&value)?);
            }
            "--max-unlock-attempts" => {
                if max_unlock_attempts.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("max-unlock-attempts", args, &mut index)?;
                max_unlock_attempts = Some(parse_u32(&value)?);
            }
            "--cooldown-secs" => {
                if cooldown_secs.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("cooldown-secs", args, &mut index)?;
                cooldown_secs = Some(parse_u64(&value)?);
            }
            "--socket-timeout-secs" => {
                if socket_timeout_secs.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("socket-timeout-secs", args, &mut index)?;
                socket_timeout_secs = Some(parse_u64(&value)?);
            }
            _ => return Err(WriteErrorCode::ContractViolation),
        }
        index += 1;
    }

    let mut config = SignerHostConfig::new(
        socket.ok_or(WriteErrorCode::ContractViolation)?,
        control_socket.ok_or(WriteErrorCode::ContractViolation)?,
        key.ok_or(WriteErrorCode::ContractViolation)?,
        public_key.ok_or(WriteErrorCode::ContractViolation)?,
    );
    match (evm_key, evm_public_key, evm_address) {
        (Some(key_path), Some(public_key), Some(address)) => {
            config = config.with_evm_slot(key_path, public_key, address)?;
        }
        (None, None, None) => {}
        _ => return Err(WriteErrorCode::ContractViolation),
    }
    if let Some(seconds) = idle_timeout {
        config = config.with_idle_timeout_secs(seconds)?;
    }
    if let Some(value) = provider {
        config = config.with_provider(value)?;
    }
    if openssl_path.is_some() {
        config = config.with_openssl_path(openssl_path)?;
        if let Some(path) = config.openssl_path().and_then(|path| path.to_str()) {
            // OpenSSL is linked as EVP; an unsupported explicit path is not executed.
            if path.is_empty() || path.contains('\0') {
                return Err(WriteErrorCode::ContractViolation);
            }
        }
    }
    if let Some(bytes) = max_frame_bytes {
        config = config.with_max_frame_bytes(bytes)?;
    }
    if let Some(attempts) = max_unlock_attempts {
        config = config.with_max_unlock_attempts(attempts)?;
    }
    if let Some(seconds) = cooldown_secs {
        config = config.with_cooldown_secs(seconds)?;
    }
    if let Some(seconds) = socket_timeout_secs {
        config = config.with_socket_timeout_secs(seconds)?;
    }
    serve(config)
}

fn run_unlock(args: &[String]) -> Result<(), WriteErrorCode> {
    let mut control_socket: Option<SignerSocketPath> = None;
    let mut passphrase_fd: Option<i32> = None;
    let mut slot: Option<SignerKeySlot> = None;
    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "--control-socket" => {
                if control_socket.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("control-socket", args, &mut index)?;
                control_socket = Some(parse_socket(&value)?);
            }
            "--passphrase-fd" => {
                if passphrase_fd.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("passphrase-fd", args, &mut index)?;
                passphrase_fd = Some(parse_i32_nonneg(&value)?);
            }
            "--slot" => {
                if slot.is_some() {
                    return Err(WriteErrorCode::ContractViolation);
                }
                let value = parse_socket_flag("slot", args, &mut index)?;
                slot = Some(parse_slot(&value)?);
            }
            _ => return Err(WriteErrorCode::ContractViolation),
        }
        index += 1;
    }
    let socket = control_socket.ok_or(WriteErrorCode::ContractViolation)?;
    if let Some(slot) = slot {
        match unlock_slot_command(&socket, slot, passphrase_fd)? {
            SlotControlResponse::Unlocked(_) => {
                println!("unlocked");
                Ok(())
            }
            SlotControlResponse::Error(SlotControlError::Write(code)) => Err(code),
            SlotControlResponse::Error(error) => exit_slot_error(error),
            _ => Err(WriteErrorCode::ContractViolation),
        }
    } else {
        match unlock_command(&socket, passphrase_fd)? {
            ControlResponse::Unlocked => {
                println!("unlocked");
                Ok(())
            }
            ControlResponse::Error(code) => Err(code),
            _ => Err(WriteErrorCode::ContractViolation),
        }
    }
}

fn run_lock(args: &[String]) -> Result<(), WriteErrorCode> {
    let (socket, slot) = parse_control_socket_and_slot(args)?;
    if let Some(slot) = slot {
        match lock_slot_command(&socket, slot)? {
            SlotControlResponse::Locked(_) => {
                println!("locked");
                Ok(())
            }
            SlotControlResponse::Error(SlotControlError::Write(code)) => Err(code),
            SlotControlResponse::Error(error) => exit_slot_error(error),
            _ => Err(WriteErrorCode::ContractViolation),
        }
    } else {
        match lock_command(&socket)? {
            ControlResponse::Locked => {
                println!("locked");
                Ok(())
            }
            ControlResponse::Error(code) => Err(code),
            _ => Err(WriteErrorCode::ContractViolation),
        }
    }
}

fn run_status(args: &[String]) -> Result<(), WriteErrorCode> {
    let (socket, slot) = parse_control_socket_and_slot(args)?;
    if let Some(slot) = slot {
        match status_slot_command(&socket, slot)? {
            SlotControlResponse::Status(identity) => {
                let encoded = serde_json::to_string(&identity)
                    .map_err(|_| WriteErrorCode::ContractViolation)?;
                println!("{encoded}");
                Ok(())
            }
            SlotControlResponse::Error(SlotControlError::Write(code)) => Err(code),
            SlotControlResponse::Error(error) => exit_slot_error(error),
            _ => Err(WriteErrorCode::ContractViolation),
        }
    } else {
        match status_command(&socket)? {
            ControlResponse::Status { locked } => {
                println!("{}", if locked { "locked" } else { "unlocked" });
                Ok(())
            }
            ControlResponse::Error(code) => Err(code),
            _ => Err(WriteErrorCode::ContractViolation),
        }
    }
}

fn run() -> Result<(), WriteErrorCode> {
    let raw: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| {
            argument
                .into_string()
                .map_err(|_| WriteErrorCode::ContractViolation)
        })
        .collect::<Result<_, _>>()?;
    if raw.is_empty() {
        print_usage();
        return Ok(());
    }
    if raw.iter().any(|argument| argument == "--version") {
        println!(
            "uniclaviger-signer {} ({})",
            env!("CARGO_PKG_VERSION"),
            signer_unlock_flow::NAME
        );
        return Ok(());
    }
    if raw
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        print_usage();
        return Ok(());
    }
    let command = raw[0].as_str();
    let rest = &raw[1..];
    match command {
        "serve" => run_serve(rest),
        "unlock" => run_unlock(rest),
        "lock" => run_lock(rest),
        "status" => run_status(rest),
        _ => Err(WriteErrorCode::ContractViolation),
    }
}

fn main() {
    if let Err(code) = run() {
        fail(code);
    }
}
