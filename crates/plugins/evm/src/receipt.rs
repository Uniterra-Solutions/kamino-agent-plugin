//! Strict EVM transaction receipt parsing.
//!
//! A receipt is accepted only with a canonical transaction hash, block number,
//! explicit status (0 reverted, 1 success), gas used and a complete log list.
//! Logs keep their emitter address, topics, data, index and removed flag so
//! event extraction can reject reorged or foreign-contract matches.

use serde_json::Value;
use uniclaviger_data::bridge::{EvmAddress, EvmTransactionHash};

use uniclaviger_kernel::machine;

use crate::EvmError;
use crate::encode::{decode_hex_data, parse_hex_quantity_u64};

/// One decoded EVM log entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvmLog {
    address: EvmAddress,
    topics: Vec<[u8; 32]>,
    data: Vec<u8>,
    log_index: u64,
    removed: bool,
}

impl EvmLog {
    pub fn address(&self) -> &EvmAddress {
        &self.address
    }

    pub fn topics(&self) -> &[[u8; 32]] {
        &self.topics
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn log_index(&self) -> u64 {
        self.log_index
    }

    pub fn removed(&self) -> bool {
        self.removed
    }
}

/// Receipt execution status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReceiptStatus {
    Success,
    Reverted,
}

/// One parsed transaction receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvmReceipt {
    transaction_hash: EvmTransactionHash,
    block_number: u64,
    block_hash: Option<[u8; 32]>,
    status: ReceiptStatus,
    gas_used: u64,
    logs: Vec<EvmLog>,
}

impl EvmReceipt {
    pub fn transaction_hash(&self) -> &EvmTransactionHash {
        &self.transaction_hash
    }

    pub fn block_number(&self) -> u64 {
        self.block_number
    }

    pub fn block_hash(&self) -> Option<[u8; 32]> {
        self.block_hash
    }

    pub fn status(&self) -> ReceiptStatus {
        self.status
    }

    pub fn gas_used(&self) -> u64 {
        self.gas_used
    }

    pub fn logs(&self) -> &[EvmLog] {
        &self.logs
    }
}

fn required_str<'a>(
    object: &'a serde_json::Map<String, Value>,
    field: &'static str,
) -> Result<&'a str, EvmError> {
    object
        .get(field)
        .and_then(Value::as_str)
        .ok_or(EvmError::MalformedResponse)
}

fn fixed_hex<const N: usize>(text: &str) -> Result<[u8; N], EvmError> {
    let bytes = decode_hex_data(text)?;
    bytes.try_into().map_err(|_| EvmError::MalformedResponse)
}

fn parse_log(value: &Value) -> Result<EvmLog, EvmError> {
    let object = value.as_object().ok_or(EvmError::MalformedResponse)?;
    let address = EvmAddress::parse(required_str(object, "address")?)
        .map_err(|_| EvmError::MalformedResponse)?;
    let topics_array = object
        .get("topics")
        .and_then(Value::as_array)
        .ok_or(EvmError::MalformedResponse)?;
    let mut topics = Vec::with_capacity(topics_array.len());
    for topic in topics_array {
        let text = topic.as_str().ok_or(EvmError::MalformedResponse)?;
        topics.push(fixed_hex::<32>(text)?);
    }
    let data = decode_hex_data(required_str(object, "data")?)?;
    let log_index = parse_hex_quantity_u64(required_str(object, "logIndex")?)?;
    let removed = match object.get("removed") {
        None => false,
        Some(value) => value.as_bool().ok_or(EvmError::MalformedResponse)?,
    };
    Ok(EvmLog {
        address,
        topics,
        data,
        log_index,
        removed,
    })
}

/// Parse the `result` object of one `eth_getTransactionReceipt` response.
fn parse_receipt(value: &Value) -> Result<EvmReceipt, EvmError> {
    if value.is_null() {
        return Err(EvmError::ReceiptNotFound);
    }
    let object = value.as_object().ok_or(EvmError::MalformedResponse)?;
    let transaction_hash = EvmTransactionHash::parse(required_str(object, "transactionHash")?)
        .map_err(|_| EvmError::MalformedResponse)?;
    let block_number = parse_hex_quantity_u64(required_str(object, "blockNumber")?)?;
    let block_hash = match object.get("blockHash") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let text = value.as_str().ok_or(EvmError::MalformedResponse)?;
            Some(fixed_hex::<32>(text)?)
        }
    };
    let status = match parse_hex_quantity_u64(required_str(object, "status")?)? {
        0 => ReceiptStatus::Reverted,
        1 => ReceiptStatus::Success,
        _ => return Err(EvmError::MalformedResponse),
    };
    let gas_used = parse_hex_quantity_u64(required_str(object, "gasUsed")?)?;
    let logs_array = object
        .get("logs")
        .and_then(Value::as_array)
        .ok_or(EvmError::MalformedResponse)?;
    let mut logs = Vec::with_capacity(logs_array.len());
    for log in logs_array {
        logs.push(parse_log(log)?);
    }
    Ok(EvmReceipt {
        transaction_hash,
        block_number,
        block_hash,
        status,
        gas_used,
        logs,
    })
}


machine! {
    /// ParseReceipt operation: strictly validate one `eth_getTransactionReceipt`
    /// result object (canonical hash, explicit status, gas used and complete
    /// log list). Every other cell is an explicit reject returning `None` with
    /// no self-loop.
    pub parse_receipt_flow {
        initial: Requested;
        states { Requested, Parsing, Finalizing }
        terminal { Parsed, ReceiptNotFound, MalformedResponse }
        events {
            Begin, Parsed, NotFound, Malformed,
            ReachParsed, ReachReceiptNotFound, ReachMalformedResponse
        }
        open {}
        transitions {
            Requested { Begin => Parsing }
            Parsing {
                Parsed => Finalizing,
                NotFound => Finalizing,
                Malformed => Finalizing,
            }
            Finalizing {
                ReachParsed => Parsed,
                ReachReceiptNotFound => ReceiptNotFound,
                ReachMalformedResponse => MalformedResponse,
            }
        }
        reject {
            Requested {
                Parsed, NotFound, Malformed,
                ReachParsed, ReachReceiptNotFound, ReachMalformedResponse
            }
            Parsing { Begin, ReachParsed, ReachReceiptNotFound, ReachMalformedResponse }
            Finalizing { Begin, Parsed, NotFound, Malformed }
        }
    }
}

/// Declared input for the ParseReceipt operation: one receipt result value.
#[derive(Debug, Clone, Copy)]
pub struct ParseReceiptInput<'a> {
    pub value: &'a Value,
}

/// ParseReceipt answer: one strictly validated receipt, or the original
/// ReceiptNotFound/MalformedResponse classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseReceiptOutcome {
    Parsed(EvmReceipt),
    ReceiptNotFound,
    MalformedResponse,
}

impl ParseReceiptOutcome {
    pub fn terminal_state(&self) -> parse_receipt_flow::State {
        match self {
            Self::Parsed(_) => parse_receipt_flow::State::Parsed,
            Self::ReceiptNotFound => parse_receipt_flow::State::ReceiptNotFound,
            Self::MalformedResponse => parse_receipt_flow::State::MalformedResponse,
        }
    }

    pub fn into_result(self) -> Result<EvmReceipt, EvmError> {
        match self {
            Self::Parsed(receipt) => Ok(receipt),
            Self::ReceiptNotFound => Err(EvmError::ReceiptNotFound),
            Self::MalformedResponse => Err(EvmError::MalformedResponse),
        }
    }
}

/// The single public ParseReceipt operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ParseReceiptTask;

impl ParseReceiptTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ParseReceiptInput<'_>) -> ParseReceiptOutcome {
        let mut state = parse_receipt_flow::State::Requested
            .step(parse_receipt_flow::Event::Begin)
            .expect("parse_receipt_flow accepts Begin from Requested");
        match parse_receipt(input.value) {
            Ok(receipt) => {
                state = state
                    .step(parse_receipt_flow::Event::Parsed)
                    .expect("parse_receipt_flow declares parsed receipt");
                let terminal = state
                    .step(parse_receipt_flow::Event::ReachParsed)
                    .expect("parse_receipt_flow reaches Parsed");
                debug_assert_eq!(terminal, parse_receipt_flow::State::Parsed);
                ParseReceiptOutcome::Parsed(receipt)
            }
            Err(EvmError::ReceiptNotFound) => {
                state = state
                    .step(parse_receipt_flow::Event::NotFound)
                    .expect("parse_receipt_flow declares missing receipt");
                let terminal = state
                    .step(parse_receipt_flow::Event::ReachReceiptNotFound)
                    .expect("parse_receipt_flow reaches ReceiptNotFound");
                debug_assert_eq!(terminal, parse_receipt_flow::State::ReceiptNotFound);
                ParseReceiptOutcome::ReceiptNotFound
            }
            Err(_) => {
                state = state
                    .step(parse_receipt_flow::Event::Malformed)
                    .expect("parse_receipt_flow declares malformed receipt");
                let terminal = state
                    .step(parse_receipt_flow::Event::ReachMalformedResponse)
                    .expect("parse_receipt_flow reaches MalformedResponse");
                debug_assert_eq!(terminal, parse_receipt_flow::State::MalformedResponse);
                ParseReceiptOutcome::MalformedResponse
            }
        }
    }
}
