//! Read-only bridge Host commands: routes, quote, prepare, status, resume and
//! reattest. These paths never construct a signer request, never claim a
//! preview and never broadcast.

use std::collections::BTreeMap;

use base64::Engine as _;
use solana_pubkey::Pubkey;
use uniclaviger_cctp::IrisAttestationOutcome;
use uniclaviger_cctp::{
    CctpErrorCode, CctpMessageTask, CctpProtocolTask, CctpQuoteInput, CctpQuoteTask,
    CctpUsdcAllowance, IrisAttestationRequest, IrisAttestationResultClass, IrisAttestationTask,
};
use uniclaviger_component_bridge_transfer::{
    BridgeResumeAction, BridgeResumePlan, BridgeTransferTask, CheckProtocolAmountInput,
    CheckProtocolAmountTask, ListRoutesInput, ListRoutesOutcome, ListRoutesTask,
    PrepareRecipientFact, PrepareTransferAllowanceFact, PrepareTransferApproval,
    PrepareTransferOutcome, PrepareTransferQuoteFact, PrepareTransferRecipientInput,
    PrepareTransferStep, PrepareTransferTask, QuoteTransferCosts, QuoteTransferFailure,
    QuoteTransferInput, QuoteTransferStep, QuoteTransferTask,
};
use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{AccountId, MintId, Revision, Timestamp, WalletAddress};
use uniclaviger_data::write::MessageDigest;
use uniclaviger_evm::{
    DecideApprovalInput, DecideApprovalOutcome, DecideApprovalTask, EstimateGasTask, EvmError,
    EvmProfile, EvmTask, ReadAllowanceTask, ReadFeeQuoteTask, ReadNonceTask, ReceiptStatus,
    VerifyNetworkTask, extract_burn_message,
};
use uniclaviger_rpc::{
    ReadAccountRequest, ReadAccountResultClass, ReadAccountTask, ReadTransactionError,
    ReadTransactionRequest, ReadTransactionResultClass, ReadTransactionTask,
};
use uniclaviger_solana_cctp::{ObservedSolanaAccount, SolanaCctpTask, SolanaFeeQuote};
use uniclaviger_store::{BridgePreviewTask, BridgeRecordTask};
use uniclaviger_terminal::{BridgeCommandInput, BridgeTransferLookup, ParsedBridgeCommand};
use uniclaviger_tx_submit::{
    Commitment, QuoteFeeOutcome, QuoteRentOutcome, QuoteRentRequest, QuoteRentTask, SendOutcome,
    SignatureStatus, SignatureStatuses, TxSubmitConfig, TxSubmitTask,
};

use super::bridge_write::verify_solana_attested_template;
use super::{
    BridgeDependencies, BridgeRunConfig, EvmOutcomeInfo, EvmResultOutcome, ReportParts,
    RuntimeNow, bridge_error, evm_error, from_safe_result, parts_from_record,
    record_with_attested_message_fact, retry_evm_outcome, retry_solana_outcome, seal_report,
    tx_error,
};

pub(crate) const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
pub(crate) const TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub(crate) const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
pub(crate) const TOKEN_MESSENGER_PROGRAM: &str = "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe";
pub(crate) const MESSAGE_TRANSMITTER_PROGRAM: &str = "CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC";
pub(crate) const CURRENT_SLOT_FALLBACK: u64 = 1;

fn unknown_reason(code: UnknownReasonCode, message: &'static str) -> UnknownReason {
    UnknownReason::new(code, message).expect("static unknown reason is valid")
}

pub(crate) fn solana_tx_config(
    deps: &BridgeDependencies<'_>,
) -> Result<TxSubmitConfig, BridgeError> {
    TxSubmitConfig::new(
        uniclaviger_data::shapes::Network::MainnetBeta,
        deps.solana_rpc_url.clone(),
        Commitment::Confirmed,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Resolve,
            false,
            "fix the Solana mainnet RPC endpoint",
        )
    })
}

fn evm_transport<'a>(
    deps: &'a BridgeDependencies<'_>,
    chain: BridgeChain,
) -> Result<&'a dyn uniclaviger_evm::EvmRpcTransport, BridgeError> {
    match chain {
        BridgeChain::EthereumMainnet => Ok(deps.ethereum_transport),
        BridgeChain::ArbitrumOne => Ok(deps.arbitrum_transport),
        BridgeChain::SolanaMainnetBeta => Err(bridge_error(
            BridgeErrorCode::UnsupportedRoute,
            BridgeStage::Resolve,
            false,
            "select an approved EVM profile",
        )),
    }
}

pub(crate) fn evm_task<'a>(
    deps: &'a BridgeDependencies<'_>,
    chain: BridgeChain,
) -> Result<(EvmTask<'a>, &'static EvmProfile), BridgeError> {
    let profile =
        EvmProfile::select(chain).map_err(|error| evm_error(error, BridgeStage::Resolve))?;
    let endpoint = deps.endpoints.evm(chain)?.clone();
    let transport = evm_transport(deps, chain)?;
    let task = EvmTask::new(transport, profile, endpoint)
        .map_err(|error| evm_error(error, BridgeStage::Resolve))?;
    Ok((task, profile))
}

pub(crate) fn read_allowance_task<'a>(
    deps: &'a BridgeDependencies<'_>,
    chain: BridgeChain,
) -> Result<ReadAllowanceTask<'a>, BridgeError> {
    let profile =
        EvmProfile::select(chain).map_err(|error| evm_error(error, BridgeStage::Resolve))?;
    let endpoint = deps.endpoints.evm(chain)?.clone();
    let transport = evm_transport(deps, chain)?;
    ReadAllowanceTask::new(transport, profile, endpoint)
        .map_err(|error| evm_error(error, BridgeStage::Resolve))
}

pub(crate) fn verify_network_task<'a>(
    deps: &'a BridgeDependencies<'_>,
    chain: BridgeChain,
) -> Result<VerifyNetworkTask<'a>, BridgeError> {
    let profile =
        EvmProfile::select(chain).map_err(|error| evm_error(error, BridgeStage::Resolve))?;
    let endpoint = deps.endpoints.evm(chain)?.clone();
    let transport = evm_transport(deps, chain)?;
    VerifyNetworkTask::new(transport, profile, endpoint)
        .map_err(|error| evm_error(error, BridgeStage::Resolve))
}

pub(crate) fn read_nonce_task<'a>(
    deps: &'a BridgeDependencies<'_>,
    chain: BridgeChain,
) -> Result<ReadNonceTask<'a>, BridgeError> {
    let profile =
        EvmProfile::select(chain).map_err(|error| evm_error(error, BridgeStage::Resolve))?;
    let endpoint = deps.endpoints.evm(chain)?.clone();
    let transport = evm_transport(deps, chain)?;
    ReadNonceTask::new(transport, profile, endpoint)
        .map_err(|error| evm_error(error, BridgeStage::Resolve))
}

pub(crate) fn read_fee_quote_task<'a>(
    deps: &'a BridgeDependencies<'_>,
    chain: BridgeChain,
) -> Result<ReadFeeQuoteTask<'a>, BridgeError> {
    let profile =
        EvmProfile::select(chain).map_err(|error| evm_error(error, BridgeStage::Resolve))?;
    let endpoint = deps.endpoints.evm(chain)?.clone();
    let transport = evm_transport(deps, chain)?;
    ReadFeeQuoteTask::new(transport, profile, endpoint)
        .map_err(|error| evm_error(error, BridgeStage::Resolve))
}

pub(crate) fn estimate_gas_task<'a>(
    deps: &'a BridgeDependencies<'_>,
    chain: BridgeChain,
) -> Result<EstimateGasTask<'a>, BridgeError> {
    let profile =
        EvmProfile::select(chain).map_err(|error| evm_error(error, BridgeStage::Resolve))?;
    let endpoint = deps.endpoints.evm(chain)?.clone();
    let transport = evm_transport(deps, chain)?;
    EstimateGasTask::new(transport, profile, endpoint)
        .map_err(|error| evm_error(error, BridgeStage::Resolve))
}

fn evm_outcome<O: EvmResultOutcome>(
    outcome: O,
    stage: BridgeStage,
) -> Result<O::Output, BridgeError> {
    outcome
        .into_evm_result()
        .map_err(|error| evm_error(error, stage))
}

pub(crate) fn retry_evm<O: EvmOutcomeInfo>(
    deps: &BridgeDependencies<'_>,
    mut call: impl FnMut() -> O,
) -> O {
    let mut attempt = 0usize;
    loop {
        let outcome = call();
        if !retry_evm_outcome(outcome.evm_result_class()).retries()
            || attempt + 1 >= deps.config.retry_policy.max_attempts()
        {
            return outcome;
        }
        attempt += 1;
        deps.sleeper
            .sleep(retry_delay(&deps.config, attempt.saturating_sub(1)));
    }
}

/// Read one pending EVM account nonce for the transaction configured in the
/// same simulation round through the Host retry table. Callers configure the
/// returned nonce unchanged into exactly one transaction.
pub(crate) fn read_evm_transaction_nonce(
    deps: &BridgeDependencies<'_>,
    task: &ReadNonceTask<'_>,
    owner: &EvmAddress,
) -> uniclaviger_evm::ReadNonceOutcome {
    retry_evm(deps, || task.run(owner))
}

pub(crate) trait SolanaOutcomeClass {
    fn result_class(&self) -> uniclaviger_tx_submit::TxSubmitResultClass;
}

impl<T> SolanaOutcomeClass for uniclaviger_tx_submit::TxSubmitOutcome<T> {
    fn result_class(&self) -> uniclaviger_tx_submit::TxSubmitResultClass {
        self.result_class
    }
}

impl SolanaOutcomeClass for uniclaviger_tx_submit::ReadBlockhashOutcome {
    fn result_class(&self) -> uniclaviger_tx_submit::TxSubmitResultClass {
        self.result_class
    }
}

impl SolanaOutcomeClass for QuoteFeeOutcome {
    fn result_class(&self) -> uniclaviger_tx_submit::TxSubmitResultClass {
        self.result_class
    }
}

impl SolanaOutcomeClass for QuoteRentOutcome {
    fn result_class(&self) -> uniclaviger_tx_submit::TxSubmitResultClass {
        self.result_class
    }
}

pub(crate) fn retry_solana<O: SolanaOutcomeClass>(
    deps: &BridgeDependencies<'_>,
    mut call: impl FnMut() -> O,
) -> O {
    let mut attempt = 0usize;
    loop {
        let outcome = call();
        if !retry_solana_outcome(outcome.result_class()).retries()
            || attempt + 1 >= deps.config.retry_policy.max_attempts()
        {
            return outcome;
        }
        attempt += 1;
        deps.sleeper
            .sleep(retry_delay(&deps.config, attempt.saturating_sub(1)));
    }
}

pub(crate) fn read_solana_account(
    deps: &BridgeDependencies<'_>,
    address: &WalletAddress,
) -> Result<ObservedSolanaAccount, BridgeError> {
    let task = ReadAccountTask::new(deps.solana_read_transport);
    let request = ReadAccountRequest {
        url: deps.solana_rpc_url.clone(),
        address: AccountId::new(address.as_str()),
        confirmed: false,
    };
    let outcome = task.run(&request);
    if outcome.result_class != ReadAccountResultClass::Complete {
        return Err(bridge_error(
            BridgeErrorCode::SourceUnavailable,
            BridgeStage::Precheck,
            true,
            "re-read the Solana account from the same endpoint",
        ));
    }
    match outcome.account {
        None => Ok(ObservedSolanaAccount {
            address: address.clone(),
            owner_program: None,
            exists: false,
            data: None,
        }),
        Some(account) => Ok(ObservedSolanaAccount {
            address: address.clone(),
            owner_program: WalletAddress::parse(account.owner.as_str()).ok(),
            exists: true,
            data: Some(account.data),
        }),
    }
}

pub(crate) fn derive_usdc_ata(owner: &WalletAddress) -> Result<WalletAddress, BridgeError> {
    let owner_key = Pubkey::new_from_array(owner.bytes());
    let mint = Pubkey::try_from(USDC_MINT).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "native USDC mint constant is invalid",
        )
    })?;
    let token_program = Pubkey::try_from(TOKEN_PROGRAM).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "SPL token program constant is invalid",
        )
    })?;
    let ata_program = Pubkey::try_from(ATA_PROGRAM).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "associated token program constant is invalid",
        )
    })?;
    let (ata, _) = Pubkey::find_program_address(
        &[owner_key.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    );
    Ok(WalletAddress::from_bytes(ata.to_bytes()))
}

pub(crate) fn read_mint_account(
    deps: &BridgeDependencies<'_>,
) -> Result<ObservedSolanaAccount, BridgeError> {
    let mint = WalletAddress::parse(USDC_MINT).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "native USDC mint constant is invalid",
        )
    })?;
    let account = read_solana_account(deps, &mint)?;
    if !account.exists {
        return Err(bridge_error(
            BridgeErrorCode::MissingAta,
            BridgeStage::Precheck,
            false,
            "native USDC mint account is unavailable on Solana",
        ));
    }
    Ok(account)
}

pub(crate) fn read_solana_recipient(
    deps: &BridgeDependencies<'_>,
    owner: &WalletAddress,
) -> Result<SolanaUsdcRecipient, BridgeError> {
    let ata = derive_usdc_ata(owner)?;
    let account = read_solana_account(deps, &ata)?;
    if !account.exists {
        return Err(bridge_error(
            BridgeErrorCode::MissingAta,
            BridgeStage::Precheck,
            false,
            "create the Solana native USDC token account before burning",
        ));
    }
    let token_program = WalletAddress::parse(TOKEN_PROGRAM).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "SPL token program constant is invalid",
        )
    })?;
    if account.owner_program.as_ref() != Some(&token_program) {
        return Err(bridge_error(
            BridgeErrorCode::WrongOwner,
            BridgeStage::Precheck,
            false,
            "Solana USDC token account owner program is not the SPL token program",
        ));
    }
    let data = account.data.as_deref().ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::MissingAta,
            BridgeStage::Precheck,
            false,
            "Solana USDC token account data is unavailable",
        )
    })?;
    if data.len() != 165 || data[108] != 1 {
        return Err(bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Precheck,
            false,
            "Solana USDC token account is not an initialized SPL token account",
        ));
    }
    let mut mint_bytes = [0u8; 32];
    mint_bytes.copy_from_slice(&data[0..32]);
    let mint_wallet = WalletAddress::parse(USDC_MINT).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "native USDC mint constant is invalid",
        )
    })?;
    if mint_bytes != mint_wallet.bytes() {
        return Err(bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Precheck,
            false,
            "Solana token account mint is not native USDC",
        ));
    }
    let mut owner_bytes = [0u8; 32];
    owner_bytes.copy_from_slice(&data[32..64]);
    if owner_bytes != owner.bytes() {
        return Err(bridge_error(
            BridgeErrorCode::WrongOwner,
            BridgeStage::Precheck,
            false,
            "Solana token account owner does not match the recipient",
        ));
    }
    let mint_id = MintId(USDC_MINT.to_string());
    SolanaUsdcRecipient::new(owner.clone(), mint_id.clone(), ata, mint_id, owner.clone()).map_err(
        |_| {
            bridge_error(
                BridgeErrorCode::InvalidAddress,
                BridgeStage::Precheck,
                false,
                "Solana USDC recipient token account binding is invalid",
            )
        },
    )
}

pub(crate) fn recipient_from_input(
    deps: &BridgeDependencies<'_>,
    route: BridgeRoute,
    recipient: &ChainAccountAddress,
) -> Result<BridgeRecipient, BridgeError> {
    if recipient.chain() != route.destination() {
        return Err(bridge_error(
            BridgeErrorCode::WrongChain,
            BridgeStage::Precheck,
            false,
            "use a recipient address on the route destination chain",
        ));
    }
    match (route.destination(), recipient.address()) {
        (BridgeChain::SolanaMainnetBeta, ChainAddress::Solana(wallet)) => {
            let usdc_recipient = read_solana_recipient(deps, wallet)?;
            BridgeRecipient::solana(usdc_recipient).map_err(|_| {
                bridge_error(
                    BridgeErrorCode::InvalidAddress,
                    BridgeStage::Precheck,
                    false,
                    "Solana recipient binding is invalid",
                )
            })
        }
        (destination, ChainAddress::Evm(address))
            if matches!(
                destination,
                BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne
            ) =>
        {
            BridgeRecipient::evm(destination, address.clone()).map_err(|_| {
                bridge_error(
                    BridgeErrorCode::InvalidAddress,
                    BridgeStage::Precheck,
                    false,
                    "EVM recipient address is invalid",
                )
            })
        }
        _ => Err(bridge_error(
            BridgeErrorCode::InvalidAddress,
            BridgeStage::Precheck,
            false,
            "recipient address family does not match the route destination",
        )),
    }
}

pub(crate) fn native_usdc_asset(chain: BridgeChain) -> NativeUsdcAsset {
    CctpProtocolTask::new().native_usdc(chain)
}

pub(crate) fn retry_delay(config: &BridgeRunConfig, attempt: usize) -> std::time::Duration {
    let shift = u32::try_from(attempt.min(31)).unwrap_or(31);
    config
        .retry_policy
        .initial_backoff()
        .checked_mul(1u32.checked_shl(shift).unwrap_or(u32::MAX))
        .unwrap_or_else(|| config.retry_policy.max_backoff())
        .min(config.retry_policy.max_backoff())
}

fn iris_fee_facts(
    deps: &BridgeDependencies<'_>,
    route: BridgeRoute,
    mode: BridgeMode,
) -> (
    Fact<uniclaviger_cctp::CctpFeeBps>,
    Fact<CctpUsdcAllowance>,
    Option<u64>,
) {
    let config = deps.endpoints.iris().clone();
    let mut retry_after = None;
    let mut attempts = 0usize;
    let schedule = loop {
        let task = IrisAttestationTask::new(deps.iris_transport, config.clone());
        let outcome = task.query_fees(route);
        if let Some(retry) = outcome.retry_after_seconds {
            retry_after = Some(retry);
        }
        if outcome.schedule.is_some() || attempts + 1 >= deps.config.retry_policy.max_attempts() {
            break outcome;
        }
        attempts += 1;
        deps.sleeper
            .sleep(retry_delay(&deps.config, attempts.saturating_sub(1)));
    };
    let fee_bps = match schedule.schedule {
        Some(entry) => Fact::Known(if mode == BridgeMode::Fast {
            entry.fast_fee_bps
        } else {
            entry.standard_fee_bps
        }),
        None => Fact::Unknown(schedule.reason.unwrap_or_else(|| {
            unknown_reason(
                UnknownReasonCode::SourceUnavailable,
                "Iris fee schedule is unavailable",
            )
        })),
    };
    let allowance = if mode == BridgeMode::Fast {
        let mut attempts = 0usize;
        loop {
            let task = IrisAttestationTask::new(deps.iris_transport, config.clone());
            let outcome = task.query_fast_allowance();
            if let Some(retry) = outcome.retry_after_seconds {
                retry_after = Some(retry);
            }
            if outcome.allowance.is_some()
                || attempts + 1 >= deps.config.retry_policy.max_attempts()
            {
                break match outcome.allowance {
                    Some(value) => Fact::Known(value),
                    None => Fact::Unknown(outcome.reason.unwrap_or_else(|| {
                        unknown_reason(
                            UnknownReasonCode::SourceUnavailable,
                            "Iris Fast allowance is unavailable",
                        )
                    })),
                };
            }
            attempts += 1;
            deps.sleeper
                .sleep(retry_delay(&deps.config, attempts.saturating_sub(1)));
        }
    } else {
        Fact::Unknown(unknown_reason(
            UnknownReasonCode::NotApplicable,
            "Standard mode does not use the Fast allowance",
        ))
    };
    (fee_bps, allowance, retry_after)
}

pub(crate) fn evm_native_fee(
    deps: &BridgeDependencies<'_>,
    chain: BridgeChain,
    gas_units: u64,
) -> Fact<NativeFee> {
    let Ok(verify_task) = verify_network_task(deps, chain) else {
        return Fact::Unknown(unknown_reason(
            UnknownReasonCode::SourceUnavailable,
            "EVM profile endpoint is unavailable for fee estimation",
        ));
    };
    if evm_outcome(
        retry_evm(deps, || verify_task.run()),
        BridgeStage::Quote,
    )
    .is_err()
    {
        return Fact::Unknown(unknown_reason(
            UnknownReasonCode::InsufficientData,
            "EVM RPC chain id does not match the selected profile",
        ));
    }
    let Ok(fee_task) = read_fee_quote_task(deps, chain) else {
        return Fact::Unknown(unknown_reason(
            UnknownReasonCode::SourceUnavailable,
            "EVM profile endpoint is unavailable for fee estimation",
        ));
    };
    match evm_outcome(retry_evm(deps, || fee_task.run()), BridgeStage::Quote) {
        Ok(quote) => match quote.estimated_total_fee_wei(gas_units) {
            Ok(base_units) => match NativeFee::new(chain, NativeCurrency::Eth, base_units) {
                Ok(fee) => Fact::Known(fee),
                Err(_) => Fact::Unknown(unknown_reason(
                    UnknownReasonCode::InsufficientData,
                    "EVM native fee estimate is invalid",
                )),
            },
            Err(EvmError::FeeUnavailable) => Fact::Unknown(unknown_reason(
                UnknownReasonCode::UnsupportedFormat,
                "EVM gas quote is zero",
            )),
            Err(_) => Fact::Unknown(unknown_reason(
                UnknownReasonCode::InsufficientData,
                "EVM native fee estimate is out of range",
            )),
        },
        Err(_) => Fact::Unknown(unknown_reason(
            UnknownReasonCode::SourceUnavailable,
            "EVM gas price is unavailable from the selected endpoint",
        )),
    }
}

pub(crate) fn solana_rent_fact(
    deps: &BridgeDependencies<'_>,
    account_bytes: u64,
) -> Fact<SolanaRentEstimate> {
    let Ok(config) = solana_tx_config(deps) else {
        return Fact::Unknown(unknown_reason(
            UnknownReasonCode::SourceUnavailable,
            "Solana RPC endpoint is invalid",
        ));
    };
    let task = QuoteRentTask::new(deps.solana_transport, &config);
    let bytes = u32::try_from(account_bytes).unwrap_or(u32::MAX);
    match retry_solana(deps, || task.run(&QuoteRentRequest::new(bytes))) {
        QuoteRentOutcome {
            rent: Some(rent), ..
        } => match SolanaRentEstimate::new(account_bytes, rent.lamports) {
            Ok(value) => Fact::Known(value),
            Err(_) => Fact::Unknown(unknown_reason(
                UnknownReasonCode::UnsupportedFormat,
                "Solana rent quote is invalid",
            )),
        },
        _ => Fact::Unknown(unknown_reason(
            UnknownReasonCode::SourceUnavailable,
            "Solana rent exemption quote is unavailable",
        )),
    }
}

fn quote_transfer_error(failure: QuoteTransferFailure) -> BridgeError {
    match failure {
        QuoteTransferFailure::InvalidFee
        | QuoteTransferFailure::AmountOutOfBounds
        | QuoteTransferFailure::NetAmountNotPositive
        | QuoteTransferFailure::InvalidFeeBound => bridge_error(
            failure.error_code(),
            BridgeStage::Quote,
            false,
            "fix the CCTP input or re-query the same endpoint",
        ),
        QuoteTransferFailure::MaxDebitExceeded => bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Quote,
            false,
            "rebuild the quote with consistent checked amounts",
        ),
        QuoteTransferFailure::ProtocolFeeUnknown => bridge_error(
            BridgeErrorCode::FeeUnknown,
            BridgeStage::Quote,
            true,
            "re-quote after fixing the fee, allowance or amount input",
        ),
        QuoteTransferFailure::FastAllowanceUnknown => bridge_error(
            BridgeErrorCode::QuoteUnavailable,
            BridgeStage::Quote,
            true,
            "re-quote after fixing the fee, allowance or amount input",
        ),
        QuoteTransferFailure::CapacityInsufficient => bridge_error(
            BridgeErrorCode::FeeExceeded,
            BridgeStage::Quote,
            false,
            "re-quote after fixing the fee, allowance or amount input",
        ),
    }
}

/// Read fee facts and build one checked bridge quote for an exact request.
pub(crate) fn quote_for_request(
    deps: &BridgeDependencies<'_>,
    route: BridgeRoute,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_cap: Option<UsdcFee>,
    now: Timestamp,
) -> Result<BridgeQuote, BridgeError> {
    let route_outcome = ListRoutesTask::new().list_routes(ListRoutesInput::Route {
        source: route.source(),
        destination: route.destination(),
    });
    if route_outcome == ListRoutesOutcome::UnsupportedRoute {
        return Err(bridge_error(
            BridgeErrorCode::UnsupportedRoute,
            BridgeStage::Precheck,
            false,
            "use one of the four approved bidirectional native USDC routes",
        ));
    }
    let (fee_bps, fast_allowance, _retry_after) = iris_fee_facts(deps, route, mode);
    let cctp = CctpQuoteTask::new().quote(&CctpQuoteInput { amount, fee_bps });
    let fast_allowance_base_units = match fast_allowance {
        Fact::Known(value) => Fact::Known(value.base_units()),
        Fact::Unknown(reason) => Fact::Unknown(reason),
    };
    let quote_task = QuoteTransferTask::new();
    let costs_request = match quote_task.terms(QuoteTransferInput {
        route,
        amount,
        mode,
        fee_cap,
        protocol_fee: cctp.protocol_fee,
        protocol_fee_invalid: cctp.terminal == uniclaviger_cctp::cctp_quote_flow::State::InvalidFee,
        fast_allowance_base_units,
        quoted_at: now,
    }) {
        QuoteTransferStep::NeedsCosts(request) => request,
        QuoteTransferStep::Complete(outcome) => {
            return Err(quote_transfer_error(
                outcome
                    .failure
                    .expect("early QuoteTransfer outcome carries a failure"),
            ));
        }
    };
    let source_native_fee = match route.source() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            evm_native_fee(deps, route.source(), 100_000)
        }
        BridgeChain::SolanaMainnetBeta => Fact::Unknown(unknown_reason(
            UnknownReasonCode::MissingEvidence,
            "Solana network fee is quoted from the compiled step transaction",
        )),
    };
    let destination_native_fee = match route.destination() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            evm_native_fee(deps, route.destination(), 120_000)
        }
        BridgeChain::SolanaMainnetBeta => Fact::Unknown(unknown_reason(
            UnknownReasonCode::MissingEvidence,
            "Solana network fee is quoted from the compiled step transaction",
        )),
    };
    let approve_cost = match route.source() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            evm_native_fee(deps, route.source(), 50_000)
        }
        BridgeChain::SolanaMainnetBeta => Fact::Unknown(unknown_reason(
            UnknownReasonCode::NotApplicable,
            "Solana source needs no token approval",
        )),
    };
    let solana_rent = if route.source() == BridgeChain::SolanaMainnetBeta
        || route.destination() == BridgeChain::SolanaMainnetBeta
    {
        solana_rent_fact(deps, 165)
    } else {
        Fact::Unknown(unknown_reason(
            UnknownReasonCode::NotApplicable,
            "route does not touch Solana",
        ))
    };
    let outcome = quote_task.costs(
        costs_request,
        QuoteTransferCosts {
            source_native_fee,
            destination_native_fee,
            approve_cost,
            solana_rent,
        },
    );
    if let Some(failure) = outcome.failure {
        return Err(quote_transfer_error(failure));
    }
    let costs = outcome.costs.clone().ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Quote,
            false,
            "rebuild the quote with consistent checked amounts",
        )
    })?;
    let fee_bound = outcome.fee_bound.ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::QuoteUnavailable,
            BridgeStage::Quote,
            true,
            "re-quote until a fee bound is available",
        )
    })?;
    let checked_amount = |units: Option<u64>| -> Result<UsdcAmount, BridgeError> {
        units
            .and_then(|value| UsdcAmount::new(value).ok())
            .ok_or_else(|| {
                bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Quote,
                    false,
                    "rebuild the quote with consistent checked amounts",
                )
            })
    };
    let max_debit = checked_amount(outcome.max_debit_base_units)?;
    let min_received = checked_amount(outcome.min_received_base_units)?;
    BridgeQuote::new(
        route,
        amount,
        mode,
        outcome.protocol_fee,
        fee_bound,
        max_debit,
        min_received,
        costs.source_native_fee,
        costs.destination_native_fee,
        costs.approve_cost,
        costs.solana_rent,
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Quote,
            false,
            "rebuild the quote with consistent checked amounts",
        )
    })
}

fn route_command_report(
    route: Option<BridgeRoute>,
    mode: Option<BridgeMode>,
    now: Timestamp,
) -> Result<BridgeReport, BridgeError> {
    let list_task = ListRoutesTask::new();
    let routes = match route {
        Some(selected) => match list_task.list_routes(ListRoutesInput::Route {
            source: selected.source(),
            destination: selected.destination(),
        }) {
            ListRoutesOutcome::Routes(routes) => routes,
            ListRoutesOutcome::UnsupportedRoute => {
                return Err(bridge_error(
                    BridgeErrorCode::UnsupportedRoute,
                    BridgeStage::Precheck,
                    false,
                    "use one of the four approved bidirectional native USDC routes",
                ));
            }
        },
        None => match list_task.list_routes(ListRoutesInput::All) {
            ListRoutesOutcome::Routes(routes) => routes,
            ListRoutesOutcome::UnsupportedRoute => {
                return Err(bridge_error(
                    BridgeErrorCode::UnsupportedRoute,
                    BridgeStage::Precheck,
                    false,
                    "use one of the four approved bidirectional native USDC routes",
                ));
            }
        },
    };
    let supported_routes = routes
        .iter()
        .filter(|route| route.source().evm_chain_id().is_some())
        .map(|route| format!("{}<->{}", route.source(), route.destination()))
        .collect::<Vec<_>>()
        .join(" and ");
    let mut parts = ReportParts::new(
        BridgeCommand::Routes,
        BridgeStepResult::Completed,
        SubmittedState::False,
        BridgeTransferStatus::Quoted,
        now,
    );
    parts.route = route;
    parts.mode = Some(mode.unwrap_or(BridgeMode::Standard));
    parts.next_step = Some(BridgeNextStep::Quote);
    parts.warnings = vec![
        format!("supported routes: {supported_routes}; modes: standard (default), fast"),
        "public RPC can see address and transaction intent before simulation".to_string(),
    ];
    if route.is_none() {
        parts.missing.push((
            "route",
            "routes lists all approved routes unless --source and --destination select one",
        ));
    }
    seal_report(parts)
}

fn quote_command_report(
    parsed: &ParsedBridgeCommand,
    deps: &BridgeDependencies<'_>,
    now: Timestamp,
    route: BridgeRoute,
    amount: UsdcAmount,
    mode: BridgeMode,
) -> Result<BridgeReport, BridgeError> {
    let quote = quote_for_request(deps, route, amount, mode, None, now)?;
    let mut parts = ReportParts::new(
        parsed.command(),
        BridgeStepResult::Completed,
        SubmittedState::False,
        BridgeTransferStatus::Quoted,
        now,
    );
    parts.route = Some(route);
    parts.mode = Some(mode);
    parts.amount = Some(amount);
    parts.quote = Some(quote);
    parts.next_step = Some(BridgeNextStep::Precheck);
    parts.warnings =
        vec!["public RPC can see address and transaction intent before simulation".to_string()];
    seal_report(parts)
}

fn prepare_outcome_error(outcome: PrepareTransferOutcome) -> Result<PrepareTransferOutcome, BridgeError> {
    if let Some(error) = outcome.error.clone() {
        return Err(error);
    }
    Ok(outcome)
}

fn prepare_report_from_outcome(
    parsed: &ParsedBridgeCommand,
    outcome: PrepareTransferOutcome,
    now: Timestamp,
) -> Result<BridgeReport, BridgeError> {
    let outcome = prepare_outcome_error(outcome)?;
    let quote = outcome.quote.clone().ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "fix the prepare input",
        )
    })?;
    let mut warnings =
        vec!["public RPC can see address and transaction intent before simulation".to_string()];
    let next_step = match outcome.route.source() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => match outcome.approval {
            PrepareTransferApproval::Required { .. } => {
                warnings.push(
                    "approval required: current native USDC allowance is below the transfer amount"
                        .to_string(),
                );
                BridgeNextStep::Approve
            }
            PrepareTransferApproval::NotRequired => {
                warnings.push(
                    "approval not required: allowance already covers the transfer amount"
                        .to_string(),
                );
                BridgeNextStep::Burn
            }
            _ => {
                return Err(bridge_error(
                    BridgeErrorCode::QuoteUnavailable,
                    BridgeStage::Precheck,
                    true,
                    "re-read the source allowance before preparing the transfer",
                ));
            }
        },
        BridgeChain::SolanaMainnetBeta => {
            warnings.push(
                "destination proof is not available before burn; destination receive is not simulated yet"
                    .to_string(),
            );
            BridgeNextStep::Burn
        }
    };
    let mut parts = ReportParts::new(
        parsed.command(),
        BridgeStepResult::Completed,
        SubmittedState::False,
        BridgeTransferStatus::ApproveNeeded,
        now,
    );
    parts.route = Some(outcome.route);
    parts.mode = Some(outcome.mode);
    parts.amount = Some(outcome.amount);
    parts.quote = Some(quote);
    parts.next_step = Some(next_step);
    if next_step == BridgeNextStep::Burn {
        parts.transfer_status = BridgeTransferStatus::ApproveSkipped;
    }
    parts.warnings = warnings;
    seal_report(parts)
}

fn prepare_command_report(
    parsed: &ParsedBridgeCommand,
    deps: &BridgeDependencies<'_>,
    now: Timestamp,
    route: BridgeRoute,
    payer: ChainAccountAddress,
    recipient: ChainAccountAddress,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
) -> Result<BridgeReport, BridgeError> {
    let prepare = PrepareTransferTask::new();
    let recipient_fact = match recipient_from_input(deps, route, &recipient) {
        Ok(resolved) => PrepareRecipientFact::Resolved(resolved),
        Err(error) => PrepareRecipientFact::Unavailable(error),
    };
    let quote_request = match prepare.recipient(PrepareTransferRecipientInput {
        route,
        payer: payer.clone(),
        recipient: recipient_fact,
        amount,
        mode,
        fee_bound,
    }) {
        PrepareTransferStep::NeedsQuote(request) => request,
        PrepareTransferStep::Complete(outcome) => {
            return Err(outcome.error.unwrap_or_else(|| {
                bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Precheck,
                    false,
                    "fix the prepare input",
                )
            }));
        }
        PrepareTransferStep::NeedsAllowance(_) => {
            return Err(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Precheck,
                false,
                "fix the prepare input",
            ));
        }
    };
    let quote_fact = match quote_for_request(deps, route, amount, mode, Some(fee_bound), now) {
        Ok(quote) => PrepareTransferQuoteFact::Quoted(quote),
        Err(error) => PrepareTransferQuoteFact::Unavailable(error),
    };
    let allowance_request = match prepare.quote(quote_request, quote_fact) {
        PrepareTransferStep::NeedsAllowance(request) => request,
        PrepareTransferStep::Complete(outcome) => {
            if outcome.error.is_some() && outcome.quote.is_some() {
                return Err(bridge_error(
                    BridgeErrorCode::FeeExceeded,
                    BridgeStage::Quote,
                    false,
                    "provide a fee bound at or above the quoted protocol fee",
                ));
            }
            return prepare_report_from_outcome(parsed, outcome, now);
        }
        PrepareTransferStep::NeedsQuote(_) => {
            return Err(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Precheck,
                false,
                "fix the prepare input",
            ));
        }
    };
    let profile = EvmProfile::select(route.source())
        .map_err(|error| evm_error(error, BridgeStage::Precheck))?;
    let spender = profile.token_messenger_v2();
    let verify_task = verify_network_task(deps, route.source())?;
    let owner = match payer.address() {
        ChainAddress::Evm(address) => address.clone(),
        ChainAddress::Solana(_) => {
            return Err(bridge_error(
                BridgeErrorCode::WrongChain,
                BridgeStage::Precheck,
                false,
                "use an EVM payer address on the source chain",
            ));
        }
    };
    let _ = evm_outcome(
        retry_evm(deps, || verify_task.run()),
        BridgeStage::Precheck,
    )?;
    let allowance_task = read_allowance_task(deps, route.source())?;
    let allowance_fact = match retry_evm(deps, || allowance_task.run(&owner, &spender))
        .into_result()
        .map_err(|error| evm_error(error, BridgeStage::Precheck))
    {
        Ok(observation) => match DecideApprovalTask::new().run(DecideApprovalInput {
            source: route.source(),
            owner: owner.clone(),
            spender: spender.clone(),
            required: amount,
            current: observation.allowance(),
        }) {
            DecideApprovalOutcome::Skip { .. } => PrepareTransferAllowanceFact::NotRequired,
            DecideApprovalOutcome::ExactAmount { spender, amount, .. } => {
                PrepareTransferAllowanceFact::Required { spender, amount }
            }
            DecideApprovalOutcome::UnsupportedSource => PrepareTransferAllowanceFact::Unavailable(
                evm_error(
                    uniclaviger_evm::EvmError::UnsupportedNetwork,
                    BridgeStage::Precheck,
                ),
            ),
            DecideApprovalOutcome::WrongSpender => PrepareTransferAllowanceFact::Unavailable(
                evm_error(
                    uniclaviger_evm::EvmError::SpenderNotAllowed,
                    BridgeStage::Precheck,
                ),
            ),
        },
        Err(error) => PrepareTransferAllowanceFact::Unavailable(error),
    };
    let outcome = prepare.allowance(allowance_request, allowance_fact);
    prepare_report_from_outcome(parsed, outcome, now)
}

// ---- durable record and source observation helpers ----

pub(crate) fn load_record_by_id(
    deps: &BridgeDependencies<'_>,
    transfer_id: &BridgeTransferId,
    now: Timestamp,
) -> Result<(Revision, BridgeTransferRecord), BridgeError> {
    let task = BridgeRecordTask::new(&deps.store);
    from_safe_result(task.load(transfer_id, now), BridgeStage::Status).map_err(|_| {
        bridge_error(
            BridgeErrorCode::StoreUnavailable,
            BridgeStage::Status,
            false,
            "use an existing durable bridge transfer id; missing records are never reconstructed",
        )
    })
}

pub(crate) fn persist_record(
    deps: &BridgeDependencies<'_>,
    expected_revision: Revision,
    record: BridgeTransferRecord,
    now: Timestamp,
) -> Result<(Revision, BridgeTransferRecord), BridgeError> {
    let stored = from_safe_result(
        BridgeRecordTask::new(&deps.store).run(record.clone(), expected_revision, now),
        BridgeStage::Store,
    )?;
    Ok((expected_revision.next(), stored))
}

fn record_content_eq(left: &BridgeTransferRecord, right: &BridgeTransferRecord) -> bool {
    left.schema_version() == right.schema_version()
        && left.transfer_id() == right.transfer_id()
        && left.route() == right.route()
        && left.source_request_id() == right.source_request_id()
        && left.payer() == right.payer()
        && left.recipient() == right.recipient()
        && left.amount() == right.amount()
        && left.mode() == right.mode()
        && left.fee_bound() == right.fee_bound()
        && left.status() == right.status()
        && left.next_step() == right.next_step()
        && left.burn_tx() == right.burn_tx()
        && left.message_id() == right.message_id()
        && left.verified() == right.verified()
        && left.approve() == right.approve()
        && left.burn() == right.burn()
        && left.receive() == right.receive()
        && left.last_known() == right.last_known()
}

fn persist_record_if_changed(
    deps: &BridgeDependencies<'_>,
    expected_revision: Option<Revision>,
    current: &BridgeTransferRecord,
    proposed: BridgeTransferRecord,
    now: Timestamp,
) -> (Option<Revision>, BridgeTransferRecord) {
    if record_content_eq(current, &proposed) {
        return (expected_revision, current.clone());
    }
    match expected_revision {
        Some(revision) => match persist_record(deps, revision, proposed.clone(), now) {
            Ok((new_revision, stored)) => (Some(new_revision), stored),
            Err(_) => (expected_revision, proposed),
        },
        None => (None, proposed),
    }
}

fn chain_tx_from_last_known(
    chain: BridgeChain,
    record: &BridgeTransferRecord,
    keys: &[&str],
) -> Option<BridgeTransactionIdentity> {
    for fact in record.last_known() {
        if keys.contains(&fact.key()) {
            if chain.evm_chain_id().is_some() {
                if let Ok(hash) = EvmTransactionHash::parse(fact.value()) {
                    if let Ok(tx) = BridgeTransactionIdentity::evm(chain, hash) {
                        return Some(tx);
                    }
                }
            } else if let Ok(signature) =
                uniclaviger_data::write::SignatureBytes::parse_base58(fact.value())
            {
                return Some(BridgeTransactionIdentity::solana(signature));
            }
        }
    }
    None
}

pub(crate) fn fact_value<'a>(record: &'a BridgeTransferRecord, key: &str) -> Option<&'a str> {
    record
        .last_known()
        .iter()
        .find(|fact| fact.key() == key)
        .map(LastKnownFact::value)
}

pub(crate) fn effective_message_id(record: &BridgeTransferRecord) -> Option<MessageId> {
    fact_value(record, "attestedMessageId")
        .and_then(|text| MessageId::parse_hex(text).ok())
        .or_else(|| record.message_id())
}

pub(crate) fn tx_lookup_string(tx: &BridgeTransactionIdentity) -> Option<String> {
    match tx.kind() {
        BridgeTransactionKind::EvmHash(hash) => Some(hash.as_str().to_string()),
        BridgeTransactionKind::SolanaSignature(signature) => Some(signature.to_base58()),
    }
}

pub(crate) struct SourceObservation {
    pub state: SourceQueryState,
    pub block_number: Option<u64>,
    pub message: Option<Vec<u8>>,
    pub message_id: Option<MessageId>,
    pub verified: Option<VerifiedTransferFacts>,
    pub receipt_error: Option<BridgeError>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceQueryState {
    Pending,
    Confirmed,
    Failed,
    Unknown,
}

fn decode_abi_bytes(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 64 || data.len() % 32 != 0 {
        return None;
    }
    let offset = usize::try_from(u64::from_be_bytes(data[24..32].try_into().ok()?)).ok()?;
    if offset != 32 {
        return None;
    }
    let length = usize::try_from(u64::from_be_bytes(data.get(56..64)?.try_into().ok()?)).ok()?;
    if length > MAX_BRIDGE_TRANSACTION_BYTES {
        return None;
    }
    let padded = length.checked_add(31)? / 32 * 32;
    let end = 64usize.checked_add(padded)?;
    if end != data.len() || data[64 + length..end].iter().any(|byte| *byte != 0) {
        return None;
    }
    Some(data[64..64 + length].to_vec())
}

fn evm_message_candidates(
    profile: &EvmProfile,
    receipt: &uniclaviger_evm::EvmReceipt,
) -> Vec<(MessageId, Vec<u8>)> {
    let emitter = profile.message_transmitter_v2();
    let mut out = Vec::new();
    for log in receipt.logs() {
        if log.removed() || log.address() != &emitter {
            continue;
        }
        if log.topics().first().copied() != Some(uniclaviger_evm::MESSAGE_SENT_TOPIC) {
            continue;
        }
        let Some(raw) = decode_abi_bytes(log.data()) else {
            continue;
        };
        let Ok(message_id) = MessageId::from_bytes(uniclaviger_evm::keccak256(&raw)) else {
            continue;
        };
        out.push((message_id, raw));
    }
    out
}

/// Derive the deterministic approve transfer id from one successful EVM
/// receipt's native-USDC Approval log so source-tx lookup can reconcile an
/// approve_unknown record without scanning the local store.
fn evm_approve_transfer_id(
    profile: &EvmProfile,
    receipt: &uniclaviger_evm::EvmReceipt,
) -> Option<BridgeTransferId> {
    let topic = uniclaviger_evm::keccak256(b"Approval(address,address,uint256)");
    let native = profile.native_usdc();
    let expected_spender = profile.token_messenger_v2();
    for log in receipt.logs() {
        if log.removed() || log.address() != &native {
            continue;
        }
        let topics = log.topics();
        if topics.len() != 3 || topics[0] != topic {
            continue;
        }
        let data = log.data();
        if data.len() != 32 || data[..24].iter().any(|byte| *byte != 0) {
            continue;
        }
        let Ok(value_bytes) = data[24..32].try_into() else {
            continue;
        };
        let value = u64::from_be_bytes(value_bytes);
        let Ok(amount) = UsdcAmount::new(value) else {
            continue;
        };
        let Ok(owner_bytes) = topics[1][12..32].try_into() else {
            continue;
        };
        let Ok(spender_bytes) = topics[2][12..32].try_into() else {
            continue;
        };
        let Ok(owner) = EvmAddress::from_bytes(owner_bytes) else {
            continue;
        };
        let Ok(spender) = EvmAddress::from_bytes(spender_bytes) else {
            continue;
        };
        if spender != expected_spender {
            continue;
        }
        let Ok(payer) = ChainAccountAddress::evm(profile.chain(), owner) else {
            continue;
        };
        let route = BridgeRoute::new(profile.chain(), BridgeChain::SolanaMainnetBeta);
        return Some(RuntimeNow::approve_transfer_id(
            route, &payer, &native, &spender, amount,
        ));
    }
    None
}

pub(crate) fn solana_transaction_candidates(
    deps: &BridgeDependencies<'_>,
    signature: &uniclaviger_data::write::SignatureBytes,
) -> Result<Vec<(MessageId, Vec<u8>)>, BridgeError> {
    let outcome =
        ReadTransactionTask::new(deps.solana_read_transport).run(&ReadTransactionRequest {
            url: deps.solana_rpc_url.clone(),
            signature: *signature,
        });
    if outcome.result_class != ReadTransactionResultClass::Complete {
        return Err(match outcome.error {
            Some(ReadTransactionError::MetadataUnavailable) => bridge_error(
                BridgeErrorCode::SourceUnavailable,
                BridgeStage::Status,
                true,
                "source transaction metadata is unavailable",
            ),
            Some(ReadTransactionError::MessageUnavailable) => bridge_error(
                BridgeErrorCode::NoMatchingTransfer,
                BridgeStage::Status,
                false,
                "source transaction message is unavailable",
            ),
            _ => bridge_error(
                BridgeErrorCode::SourceUnavailable,
                BridgeStage::Status,
                true,
                "re-read the source transaction from the same Solana endpoint",
            ),
        });
    }
    let Some(transaction) = outcome.transaction else {
        return Err(bridge_error(
            BridgeErrorCode::NoMatchingTransfer,
            BridgeStage::Status,
            false,
            "source transaction is not available on the Solana endpoint",
        ));
    };
    if transaction.failed {
        return Ok(Vec::new());
    }
    let mut candidates = Vec::new();
    for instruction in &transaction.instructions {
        let Some(program_id) = transaction
            .account_keys
            .get(instruction.program_id_index as usize)
        else {
            continue;
        };
        if program_id != TOKEN_MESSENGER_PROGRAM {
            continue;
        }
        let Some(event_index) = instruction.accounts.get(11).and_then(|index| *index) else {
            continue;
        };
        let Some(event_address) = transaction.account_keys.get(event_index as usize) else {
            continue;
        };
        let Ok(event_wallet) = WalletAddress::parse(event_address) else {
            continue;
        };
        let Ok(account) = read_solana_account(deps, &event_wallet) else {
            continue;
        };
        if !account.exists {
            continue;
        }
        let owner = WalletAddress::parse(MESSAGE_TRANSMITTER_PROGRAM)
            .map_err(|_| unsupported_stage(BridgeStage::Status))?;
        let Some(data) = account.data else {
            continue;
        };
        if let Ok(event) = SolanaCctpTask::new().extract_message_sent_event(&owner, &data) {
            if let Ok(message_id) =
                MessageId::from_bytes(uniclaviger_evm::keccak256(&event.message))
            {
                candidates.push((message_id, event.message));
            }
        }
    }
    Ok(candidates)
}

fn unsupported_stage(stage: BridgeStage) -> BridgeError {
    bridge_error(
        BridgeErrorCode::InvalidInput,
        stage,
        false,
        "fix the bridge status request before retrying",
    )
}

pub(crate) fn observe_source_tx(
    deps: &BridgeDependencies<'_>,
    route: BridgeRoute,
    step: BridgeWriteStep,
    tx: &BridgeTransactionIdentity,
    expected: Option<&VerifiedTransferFacts>,
    expected_message_id: Option<MessageId>,
) -> SourceObservation {
    match (route.source(), tx.kind()) {
        (
            BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne,
            BridgeTransactionKind::EvmHash(hash),
        ) => {
            let Ok((task, profile)) = evm_task(deps, route.source()) else {
                return SourceObservation {
                    state: SourceQueryState::Unknown,
                    block_number: None,
                    message: None,
                    message_id: None,
                    verified: None,
                    receipt_error: Some(bridge_error(
                        BridgeErrorCode::SourceUnavailable,
                        BridgeStage::Status,
                        true,
                        "re-read the source transaction from the same EVM endpoint",
                    )),
                };
            };
            match evm_outcome(task.transaction_receipt(hash), BridgeStage::Status) {
                Ok(receipt) => {
                    let block = Some(receipt.block_number());
                    if receipt.status() == uniclaviger_evm::ReceiptStatus::Reverted {
                        return SourceObservation {
                            state: SourceQueryState::Failed,
                            block_number: block,
                            message: None,
                            message_id: None,
                            verified: None,
                            receipt_error: Some(bridge_error(
                                BridgeErrorCode::SimulationFailed,
                                BridgeStage::Status,
                                false,
                                if step == BridgeWriteStep::Approve {
                                    "the source approve transaction reverted on-chain; only an explicit new confirmation may retry"
                                } else {
                                    "the source burn transaction reverted; only an explicit new confirmation may retry"
                                },
                            )),
                        };
                    }
                    if step == BridgeWriteStep::Approve {
                        return SourceObservation {
                            state: SourceQueryState::Confirmed,
                            block_number: block,
                            message: None,
                            message_id: None,
                            verified: None,
                            receipt_error: None,
                        };
                    }
                    let candidates = evm_message_candidates(profile, &receipt);
                    let selected = if candidates.len() > 1 {
                        expected_message_id.and_then(|wanted| {
                            candidates.iter().find(|(id, _)| *id == wanted).cloned()
                        })
                    } else {
                        candidates.first().cloned()
                    };
                    match selected {
                        Some((message_id, raw)) => {
                            let verified = source_verified_from_raw(deps, route, &raw, expected);
                            SourceObservation {
                                state: SourceQueryState::Confirmed,
                                block_number: block,
                                message: Some(raw),
                                message_id: Some(message_id),
                                verified,
                                receipt_error: None,
                            }
                        }
                        None => SourceObservation {
                            state: SourceQueryState::Unknown,
                            block_number: block,
                            message: None,
                            message_id: None,
                            verified: None,
                            receipt_error: Some(if candidates.len() > 1 {
                                bridge_error(
                                    BridgeErrorCode::MultipleCandidates,
                                    BridgeStage::Status,
                                    false,
                                    "pass --message-id to select one source message candidate explicitly",
                                )
                            } else {
                                bridge_error(
                                    BridgeErrorCode::NoMatchingTransfer,
                                    BridgeStage::Status,
                                    false,
                                    "decodable source burn message was not found in the receipt",
                                )
                            }),
                        },
                    }
                }
                Err(error) if error.code() == BridgeErrorCode::SubmitUnknown => SourceObservation {
                    state: SourceQueryState::Pending,
                    block_number: None,
                    message: None,
                    message_id: None,
                    verified: None,
                    receipt_error: None,
                },
                Err(error) => SourceObservation {
                    state: SourceQueryState::Unknown,
                    block_number: None,
                    message: None,
                    message_id: None,
                    verified: None,
                    receipt_error: Some(error),
                },
            }
        }
        (BridgeChain::SolanaMainnetBeta, BridgeTransactionKind::SolanaSignature(signature)) => {
            let Ok(config) = solana_tx_config(deps) else {
                return SourceObservation {
                    state: SourceQueryState::Unknown,
                    block_number: None,
                    message: None,
                    message_id: None,
                    verified: None,
                    receipt_error: Some(bridge_error(
                        BridgeErrorCode::SourceUnavailable,
                        BridgeStage::Status,
                        true,
                        "re-read the source signature status from the same endpoint",
                    )),
                };
            };
            let task = TxSubmitTask::new(deps.solana_transport, &config);
            let outcome = task.get_signature_statuses(&[*signature]);
            let status = outcome
                .result
                .and_then(|statuses: SignatureStatuses| statuses.statuses.into_iter().next());
            match status {
                Some(SignatureStatus::Confirmed { .. } | SignatureStatus::Finalized { .. }) => {
                    SourceObservation {
                        state: SourceQueryState::Confirmed,
                        block_number: None,
                        message: None,
                        message_id: None,
                        verified: None,
                        receipt_error: None,
                    }
                }
                Some(SignatureStatus::Failed { .. }) => SourceObservation {
                    state: SourceQueryState::Failed,
                    block_number: None,
                    message: None,
                    message_id: None,
                    verified: None,
                    receipt_error: Some(bridge_error(
                        BridgeErrorCode::SimulationFailed,
                        BridgeStage::Status,
                        false,
                        "the source burn transaction failed on-chain",
                    )),
                },
                Some(SignatureStatus::Processed { .. }) => SourceObservation {
                    state: SourceQueryState::Pending,
                    block_number: None,
                    message: None,
                    message_id: None,
                    verified: None,
                    receipt_error: None,
                },
                Some(SignatureStatus::NotFound) => SourceObservation {
                    state: SourceQueryState::Pending,
                    block_number: None,
                    message: None,
                    message_id: None,
                    verified: None,
                    receipt_error: None,
                },
                Some(SignatureStatus::Unknown { .. }) | None => {
                    let error = outcome
                        .error
                        .map(|error| tx_error(error, BridgeStage::Status));
                    SourceObservation {
                        state: SourceQueryState::Unknown,
                        block_number: None,
                        message: None,
                        message_id: None,
                        verified: None,
                        receipt_error: error.or_else(|| {
                            Some(bridge_error(
                                BridgeErrorCode::SubmitUnknown,
                                BridgeStage::Status,
                                true,
                                "query the source signature status again; never automatically re-burn",
                            ))
                        }),
                    }
                }
            }
        }
        _ => SourceObservation {
            state: SourceQueryState::Unknown,
            block_number: None,
            message: None,
            message_id: None,
            verified: None,
            receipt_error: Some(bridge_error(
                BridgeErrorCode::WrongChain,
                BridgeStage::Status,
                false,
                "source transaction identity does not match the source chain",
            )),
        },
    }
}

fn record_verified_expected(record: &BridgeTransferRecord) -> Option<VerifiedTransferFacts> {
    VerifiedTransferFacts::new(
        record.route().source_domain(),
        record.route().destination_domain(),
        native_usdc_asset(record.route().source()),
        record.amount(),
        record.recipient().clone(),
    )
    .ok()
}

fn source_verified_from_raw(
    deps: &BridgeDependencies<'_>,
    route: BridgeRoute,
    raw: &[u8],
    expected: Option<&VerifiedTransferFacts>,
) -> Option<VerifiedTransferFacts> {
    let parsed = SolanaCctpTask::new().parse_message(raw).ok()?;
    if parsed.source_domain != route.source_domain()
        || parsed.destination_domain != route.destination_domain()
    {
        return None;
    }
    let amount = UsdcAmount::new(parsed.amount_base_units).ok()?;
    let asset = native_usdc_asset(route.source());
    let recipient = match route.destination() {
        BridgeChain::SolanaMainnetBeta => {
            let ata = WalletAddress::from_bytes(parsed.mint_recipient);
            if let Some(expected) = expected {
                match expected.recipient().address() {
                    BridgeRecipientAddress::Solana(recorded) if recorded.ata() == &ata => {
                        expected.recipient().clone()
                    }
                    _ => return None,
                }
            } else {
                let account = read_solana_account(deps, &ata).ok()?;
                let data = account.data?;
                if data.len() != 165 {
                    return None;
                }
                let mut owner_bytes = [0u8; 32];
                owner_bytes.copy_from_slice(&data[32..64]);
                let owner = WalletAddress::from_bytes(owner_bytes);
                let mint_id = MintId(USDC_MINT.to_string());
                let solana =
                    SolanaUsdcRecipient::new(owner.clone(), mint_id.clone(), ata, mint_id, owner)
                        .ok()?;
                BridgeRecipient::solana(solana).ok()?
            }
        }
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            let mut address = [0u8; 20];
            address.copy_from_slice(&parsed.mint_recipient[12..32]);
            let address = EvmAddress::from_bytes(address).ok()?;
            BridgeRecipient::evm(route.destination(), address).ok()?
        }
    };
    let verified = VerifiedTransferFacts::new(
        route.source_domain(),
        route.destination_domain(),
        asset,
        amount,
        recipient,
    )
    .ok()?;
    if let Some(expected) = expected {
        if expected != &verified {
            return None;
        }
    }
    Some(verified)
}

fn source_facts_from_raw(
    deps: &BridgeDependencies<'_>,
    route: BridgeRoute,
    raw: &[u8],
    tx: &BridgeTransactionIdentity,
) -> Option<BridgeTransferRecord> {
    let parsed = SolanaCctpTask::new().parse_message(raw).ok()?;
    if parsed.source_domain != route.source_domain()
        || parsed.destination_domain != route.destination_domain()
    {
        return None;
    }
    let amount = UsdcAmount::new(parsed.amount_base_units).ok()?;
    let mode = if parsed.min_finality_threshold == 1000 {
        BridgeMode::Fast
    } else {
        BridgeMode::Standard
    };
    let fee_bound = UsdcFee::new(parsed.max_fee_base_units).ok()?;
    if CheckProtocolAmountTask::new()
        .check(CheckProtocolAmountInput::Terms {
            amount,
            fee_bound,
        })
        .error_code
        .is_some()
    {
        return None;
    }
    let verified = source_verified_from_raw(deps, route, raw, None)?;
    let payer = match route.source() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            let mut address = [0u8; 20];
            address.copy_from_slice(&parsed.message_sender[12..32]);
            let address = EvmAddress::from_bytes(address).ok()?;
            ChainAccountAddress::evm(route.source(), address).ok()?
        }
        BridgeChain::SolanaMainnetBeta => {
            ChainAccountAddress::solana(WalletAddress::from_bytes(parsed.message_sender))
        }
    };
    let transfer_id = RuntimeNow::bridge_transfer_id(
        route,
        &payer,
        verified.recipient(),
        amount,
        mode,
        fee_bound,
    );
    let source_request_id = RuntimeNow::bridge_source_request_id("source", transfer_id.as_str());
    let message_id = MessageId::from_bytes(uniclaviger_evm::keccak256(raw)).ok()?;
    let approve_state = BridgeStepState::Skipped;
    let approve =
        BridgeStepRecord::new(BridgeWriteStep::Approve, approve_state, None, None).ok()?;
    let burn = BridgeStepRecord::new(
        BridgeWriteStep::Burn,
        BridgeStepState::Confirmed,
        Some(tx.clone()),
        None,
    )
    .ok()?;
    let receive = BridgeStepRecord::new(
        BridgeWriteStep::Receive,
        BridgeStepState::NotStarted,
        None,
        None,
    )
    .ok()?;
    BridgeTransferRecord::new(
        transfer_id,
        route,
        source_request_id,
        payer,
        verified.recipient().clone(),
        amount,
        mode,
        fee_bound,
        BridgeTransferStatus::BurnConfirmed,
        BridgeNextStep::WaitForAttestation,
        Some(tx.clone()),
        Some(message_id),
        Some(verified),
        approve,
        burn,
        receive,
        Vec::new(),
        Timestamp::from_millis(1),
    )
    .ok()
}

fn resolve_lookup(
    deps: &BridgeDependencies<'_>,
    lookup: &BridgeTransferLookup,
    message_id: Option<MessageId>,
    now: Timestamp,
) -> Result<(Option<Revision>, BridgeTransferRecord, Vec<MessageId>), BridgeError> {
    match lookup {
        BridgeTransferLookup::TransferId { transfer_id } => {
            let (revision, record) = load_record_by_id(deps, transfer_id, now)?;
            let candidates = record.message_id().into_iter().collect();
            Ok((Some(revision), record, candidates))
        }
        BridgeTransferLookup::SourceTransaction {
            source,
            destination,
            transaction,
        } => {
            if transaction.chain() != *source {
                return Err(bridge_error(
                    BridgeErrorCode::WrongChain,
                    BridgeStage::Status,
                    false,
                    "source transaction identity does not match the source chain",
                ));
            }
            let candidates: Vec<(MessageId, Vec<u8>)> = match transaction.kind() {
                BridgeTransactionKind::EvmHash(hash) => {
                    let (task, profile) = evm_task(deps, *source)?;
                    let outcome = task.transaction_receipt(hash);
                    let complete =
                        outcome.result_class == uniclaviger_evm::EvmResultClass::Complete;
                    let receipt = match &outcome.result {
                        Some(receipt)
                            if complete
                                && receipt.status() != uniclaviger_evm::ReceiptStatus::Reverted =>
                        {
                            receipt.clone()
                        }
                        Some(_) if complete => {
                            if let ProcessResult::Completed(Some((revision, record))) =
                                BridgeRecordTask::new(&deps.store)
                                    .find_by_source_transaction(transaction, now)
                            {
                                let ids = candidates_ids(&record);
                                return Ok((Some(revision), record, ids));
                            }
                            return Err(bridge_error(
                                BridgeErrorCode::SimulationFailed,
                                BridgeStage::Status,
                                false,
                                "source transaction reverted on-chain",
                            ));
                        }
                        _ => {
                            if let ProcessResult::Completed(Some((revision, record))) =
                                BridgeRecordTask::new(&deps.store)
                                    .find_by_source_transaction(transaction, now)
                            {
                                let ids = candidates_ids(&record);
                                return Ok((Some(revision), record, ids));
                            }
                            evm_outcome(outcome, BridgeStage::Status)?
                        }
                    };
                    let candidates = evm_message_candidates(profile, &receipt);
                    if candidates.is_empty() {
                        if let ProcessResult::Completed(Some((revision, record))) =
                            BridgeRecordTask::new(&deps.store)
                                .find_by_source_transaction(transaction, now)
                        {
                            let ids = candidates_ids(&record);
                            return Ok((Some(revision), record, ids));
                        }
                        if let Some(approve_id) = evm_approve_transfer_id(profile, &receipt)
                            && let Ok((revision, record)) =
                                load_record_by_id(deps, &approve_id, now)
                        {
                            let ids = candidates_ids(&record);
                            return Ok((Some(revision), record, ids));
                        }
                    }
                    candidates
                }
                BridgeTransactionKind::SolanaSignature(signature) => {
                    solana_transaction_candidates(deps, signature)?
                }
            };
            let ids: Vec<MessageId> = candidates.iter().map(|(id, _)| *id).collect();
            let selection =
                uniclaviger_component_bridge_transfer::BridgeCandidateSelection::new(ids);
            let selected = match selection.select(message_id) {
                Ok(selected) => selected,
                Err(error) => {
                    if let Some(requested) = message_id
                        && error.code() == BridgeErrorCode::NoMatchingTransfer
                        && let ProcessResult::Completed(Some((revision, persisted))) =
                            BridgeRecordTask::new(&deps.store)
                                .find_by_source_transaction(transaction, now)
                        && effective_message_id(&persisted) == Some(requested)
                    {
                        let ids = candidates_ids(&persisted);
                        return Ok((Some(revision), persisted, ids));
                    }
                    return Err(error);
                }
            };
            let raw = candidates
                .into_iter()
                .find(|(id, _)| *id == selected)
                .map(|(_, raw)| raw)
                .ok_or_else(|| {
                    bridge_error(
                        BridgeErrorCode::NoMatchingTransfer,
                        BridgeStage::Status,
                        false,
                        "selected message candidate is unavailable",
                    )
                })?;
            let parsed = SolanaCctpTask::new().parse_message(&raw).map_err(|_| {
                bridge_error(
                    BridgeErrorCode::NoMatchingTransfer,
                    BridgeStage::Status,
                    false,
                    "source message is not a canonical CCTP V2 burn message",
                )
            })?;
            let inferred_destination = parsed.destination_domain.chain();
            if let Some(expected_destination) = destination {
                if *expected_destination != inferred_destination {
                    return Err(bridge_error(
                        BridgeErrorCode::WrongChain,
                        BridgeStage::Status,
                        false,
                        "source message destination does not match the selected destination chain",
                    ));
                }
            }
            let route = BridgeRoute::new(*source, inferred_destination);
            if ListRoutesTask::new().list_routes(ListRoutesInput::Route {
                source: route.source(),
                destination: route.destination(),
            }) == ListRoutesOutcome::UnsupportedRoute
            {
                return Err(bridge_error(
                    BridgeErrorCode::UnsupportedRoute,
                    BridgeStage::Status,
                    false,
                    "use one of the four approved bidirectional routes",
                ));
            }
            if let Some(record) = source_facts_from_raw(deps, route, &raw, transaction) {
                if let Ok((revision, persisted)) =
                    load_record_by_id(deps, record.transfer_id(), now)
                {
                    return Ok((Some(revision), persisted, candidates_ids(&record)));
                }
                return Ok((None, record, candidates_ids_from_selected(selected)));
            }
            Err(bridge_error(
                BridgeErrorCode::NoMatchingTransfer,
                BridgeStage::Status,
                false,
                "source transaction burn message does not match the route",
            ))
        }
    }
}

fn candidates_ids(record: &BridgeTransferRecord) -> Vec<MessageId> {
    record.message_id().into_iter().collect()
}

fn candidates_ids_from_selected(selected: MessageId) -> Vec<MessageId> {
    vec![selected]
}

fn verify_evm_attested_template(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    source_template: Option<&[u8]>,
    message_id: MessageId,
    canonical_raw: &[u8],
) -> bool {
    let Some(template) = source_template else {
        return false;
    };
    let Ok(computed) = MessageId::from_bytes(uniclaviger_evm::keccak256(canonical_raw)) else {
        return false;
    };
    if computed != message_id {
        return false;
    }
    if !super::solana_event_message_matches_template(canonical_raw, template) {
        return false;
    }
    let Ok(expected) = VerifiedTransferFacts::new(
        record.route().source_domain(),
        record.route().destination_domain(),
        native_usdc_asset(record.route().source()),
        record.amount(),
        record.recipient().clone(),
    ) else {
        return false;
    };
    source_verified_from_raw(deps, record.route(), canonical_raw, Some(&expected)).is_some()
}

struct AttestationQuery {
    outcome: uniclaviger_cctp::IrisAttestationOutcome,
    observed_at: Timestamp,
    rebound_message_id: Option<MessageId>,
}

fn query_attestation_with_wait(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    transaction: &BridgeTransactionIdentity,
    message_id: MessageId,
    source_template: Option<&[u8]>,
    observed_block: Option<u64>,
    start: Timestamp,
) -> AttestationQuery {
    let source_chain = record.route().source();
    let Some(tx_text) = tx_lookup_string(transaction) else {
        return AttestationQuery {
            outcome: IrisAttestationOutcomeUnavailable::build(message_id, start),
            observed_at: start,
            rebound_message_id: None,
        };
    };
    let config = deps.endpoints.iris().clone();
    let request = IrisAttestationRequest {
        source_domain: source_chain.domain(),
        transaction_hash: tx_text,
        expected_message_id: Some(message_id),
    };
    let mut last = AttestationQuery {
        outcome: IrisAttestationOutcomeUnavailable::build(message_id, start),
        observed_at: start,
        rebound_message_id: None,
    };
    let runtime = RuntimeNow::new(deps.clock);
    let mut observed_now = runtime.now();
    loop {
        let effective_now = if observed_now.as_millis() >= start.as_millis() {
            observed_now
        } else {
            start
        };
        let task = IrisAttestationTask::new(deps.iris_transport, config.clone());
        let mut outcome = task.query_attestation(&request, effective_now, observed_block);
        let mut rebound_message_id = None;
        if outcome.result_class == IrisAttestationResultClass::Refused
            && outcome.error_code == Some(CctpErrorCode::MessageMismatch)
            && matches!(
                source_chain,
                BridgeChain::SolanaMainnetBeta
                    | BridgeChain::EthereumMainnet
                    | BridgeChain::ArbitrumOne
            )
        {
            let fallback = IrisAttestationRequest {
                source_domain: request.source_domain,
                transaction_hash: request.transaction_hash.clone(),
                expected_message_id: None,
            };
            let candidate = task.query_attestation(&fallback, effective_now, observed_block);
            let accepted = match candidate.result_class {
                IrisAttestationResultClass::Pending => true,
                IrisAttestationResultClass::Ready
                | IrisAttestationResultClass::Expired
                | IrisAttestationResultClass::FastExpired => {
                    match (candidate.message_id, candidate.raw_message.as_deref()) {
                        (Some(canonical_id), Some(raw))
                            if source_chain == BridgeChain::SolanaMainnetBeta =>
                        {
                            verify_solana_attested_template(deps, record, canonical_id, raw).is_ok()
                        }
                        (Some(canonical_id), Some(raw)) => verify_evm_attested_template(
                            deps,
                            record,
                            source_template,
                            canonical_id,
                            raw,
                        ),
                        _ => false,
                    }
                }
                _ => false,
            };
            if accepted {
                if candidate.result_class != IrisAttestationResultClass::Pending {
                    rebound_message_id = candidate.message_id;
                }
                outcome = candidate;
            }
        }
        last = AttestationQuery {
            outcome,
            observed_at: effective_now,
            rebound_message_id,
        };
        let class = last.outcome.result_class;
        let pending = matches!(
            class,
            IrisAttestationResultClass::Pending | IrisAttestationResultClass::RateLimited
        );
        let waited = effective_now.as_millis().saturating_sub(start.as_millis());
        if !pending || waited >= deps.config.iris_max_wait_ms || deps.config.iris_max_wait_ms <= 0 {
            return last;
        }
        deps.sleeper.sleep(deps.config.iris_poll_interval);
        let after = runtime.now();
        if after.as_millis() <= effective_now.as_millis() {
            return last;
        }
        observed_now = after;
    }
}

struct IrisAttestationOutcomeUnavailable;

impl IrisAttestationOutcomeUnavailable {
    fn build(message_id: MessageId, now: Timestamp) -> uniclaviger_cctp::IrisAttestationOutcome {
        let reason = unknown_reason(
            UnknownReasonCode::UnsupportedFormat,
            "source transaction identity cannot be queried on Iris",
        );
        let attestation = IrisAttestation::new(
            message_id,
            IrisAttestationStatus::Unavailable,
            None,
            now,
            Some(reason.clone()),
        )
        .ok();
        uniclaviger_cctp::IrisAttestationOutcome {
            terminal: uniclaviger_cctp::iris_attestation_flow::State::Unavailable,
            result_class: IrisAttestationResultClass::Unavailable,
            attestation,
            error_code: Some(CctpErrorCode::InvalidInput),
            reason: Some(reason),
            retry_after_seconds: None,
            message_id: Some(message_id),
            raw_message: None,
            reattest_allowed: false,
            no_reburn: false,
            preserve_progress: false,
            next_action: None,
            diagnostic: None,
        }
    }
}

fn attestation_status_from_outcome(
    outcome: &uniclaviger_cctp::IrisAttestationOutcome,
) -> (BridgeTransferStatus, BridgeNextStep, Option<BridgeError>) {
    match outcome.result_class {
        IrisAttestationResultClass::Ready => (
            BridgeTransferStatus::AttestationReady,
            BridgeNextStep::Receive,
            None,
        ),
        IrisAttestationResultClass::Pending => (
            BridgeTransferStatus::AttestationPending,
            BridgeNextStep::WaitForAttestation,
            None,
        ),
        IrisAttestationResultClass::Expired | IrisAttestationResultClass::FastExpired => (
            BridgeTransferStatus::AttestationExpired,
            BridgeNextStep::RequestReattestation,
            None,
        ),
        IrisAttestationResultClass::RateLimited => (
            BridgeTransferStatus::AttestationPending,
            BridgeNextStep::WaitForAttestation,
            Some(bridge_error(
                BridgeErrorCode::AttestationRateLimited,
                BridgeStage::Status,
                true,
                "wait for Iris rate limiting to clear; keep the burn record and retry",
            )),
        ),
        IrisAttestationResultClass::Unavailable => (
            BridgeTransferStatus::ManualIntervention,
            BridgeNextStep::ManualIntervention,
            Some(bridge_error(
                BridgeErrorCode::ManualIntervention,
                BridgeStage::Status,
                true,
                "inspect the Iris endpoint and source facts manually; progress is preserved",
            )),
        ),
        IrisAttestationResultClass::Refused => (
            BridgeTransferStatus::ManualIntervention,
            BridgeNextStep::ManualIntervention,
            Some(bridge_error(
                BridgeErrorCode::InvalidAttestation,
                BridgeStage::Status,
                false,
                "fix the attestation request or message binding before retrying",
            )),
        ),
    }
}

fn build_status_report(
    command: BridgeCommand,
    deps: &BridgeDependencies<'_>,
    lookup: &BridgeTransferLookup,
    requested_message_id: Option<MessageId>,
    now: Timestamp,
    resume: bool,
) -> Result<BridgeReport, BridgeError> {
    let (revision, record, candidates) = resolve_lookup(deps, lookup, requested_message_id, now)?;
    if let Some(selected) = requested_message_id {
        if let Some(recorded) = effective_message_id(&record) {
            if recorded != selected && record.message_id() != Some(selected) {
                return Err(bridge_error(
                    BridgeErrorCode::MessageMismatch,
                    BridgeStage::Status,
                    false,
                    "select the message identity recorded for this transfer",
                ));
            }
        } else if record.burn().state() == BridgeStepState::Confirmed {
            return Err(bridge_error(
                BridgeErrorCode::MessageMismatch,
                BridgeStage::Status,
                false,
                "select the exact recorded message identity",
            ));
        }
    }
    if candidates.len() > 1 && requested_message_id.is_none() {
        return Err(bridge_error(
            BridgeErrorCode::MultipleCandidates,
            BridgeStage::Status,
            false,
            "pass --message-id to select one recorded candidate explicitly",
        ));
    }
    let mut record = record;
    let mut current_revision = revision;
    let mut warnings = Vec::new();
    let mut error: Option<BridgeError> = None;
    let persisted_burn_tx = record
        .burn_tx()
        .cloned()
        .or_else(|| record.burn().tx().cloned());
    let persisted_approve_tx = record.approve().tx().cloned();
    let (source_step, mut source_tx) = if let Some(tx) = persisted_burn_tx.clone() {
        (Some(BridgeWriteStep::Burn), Some(tx))
    } else if let Some(tx) = persisted_approve_tx.clone() {
        (Some(BridgeWriteStep::Approve), Some(tx))
    } else {
        (None, None)
    };
    let mut destination_tx = record.receive().tx().cloned();
    let mut attestation_field: Option<IrisAttestation> = None;
    let mut attestation_diagnostics = None;
    let mut next_step = record.next_step();
    let mut step_result = BridgeStepResult::Pending;
    let mut submitted = SubmittedState::False;
    let mut report_status = record.status();
    let mut destination_pending_resolved = false;
    let mut approve_failed_reconciled = false;

    // Latest source transaction observation. Both approve and burn reconcile
    // from the persisted per-step transaction identity, not only the
    // top-level burnTx field, and share the same receipt/status path.
    let expected_source_facts = record
        .verified()
        .cloned()
        .or_else(|| record_verified_expected(&record));
    let source_observation = match (source_step.as_ref(), source_tx.as_ref()) {
        (Some(step), Some(tx)) => Some(observe_source_tx(
            deps,
            record.route(),
            *step,
            tx,
            expected_source_facts.as_ref(),
            record.message_id(),
        )),
        _ => None,
    };
    if let (Some(step), Some(observation)) = (source_step, source_observation.as_ref()) {
        match step {
            BridgeWriteStep::Approve => match observation.state {
                SourceQueryState::Confirmed => {
                    if let Some(tx) = source_tx.clone() {
                        let needs_reconcile = record.approve().state()
                            != BridgeStepState::Confirmed
                            || record.approve().tx() != Some(&tx)
                            || record.status() != BridgeTransferStatus::ApproveConfirmed
                            || record.next_step() != BridgeNextStep::Burn;
                        if needs_reconcile
                            && let Ok(next_record) =
                                rebuild_with_confirmed_approve(&record, tx, now)
                        {
                            let (new_revision, stored) = persist_record_if_changed(
                                deps,
                                current_revision,
                                &record,
                                next_record,
                                now,
                            );
                            current_revision = new_revision;
                            record = stored;
                        }
                    }
                    report_status = BridgeTransferStatus::ApproveConfirmed;
                    next_step = BridgeNextStep::Burn;
                    step_result = BridgeStepResult::Confirmed;
                    submitted = SubmittedState::True;
                    error = None;
                }
                SourceQueryState::Failed => {
                    step_result = BridgeStepResult::Failed;
                    next_step = BridgeNextStep::FixInput;
                    submitted = SubmittedState::True;
                    report_status = BridgeTransferStatus::Failed;
                    error = observation.receipt_error.clone();
                    approve_failed_reconciled = true;
                }
                SourceQueryState::Pending => {
                    report_status = BridgeTransferStatus::ManualIntervention;
                    next_step = BridgeNextStep::ManualIntervention;
                    step_result = BridgeStepResult::Unknown;
                    submitted = SubmittedState::Unknown;
                    error = Some(bridge_error(
                        BridgeErrorCode::SubmitUnknown,
                        BridgeStage::Approve,
                        true,
                        "query the approve transaction receipt again; never re-sign or re-send",
                    ));
                }
                SourceQueryState::Unknown => {
                    report_status = BridgeTransferStatus::ManualIntervention;
                    next_step = BridgeNextStep::ManualIntervention;
                    step_result = BridgeStepResult::Unknown;
                    submitted = SubmittedState::Unknown;
                    error = observation.receipt_error.clone();
                }
            },
            BridgeWriteStep::Burn => match observation.state {
                SourceQueryState::Pending => {
                    step_result = BridgeStepResult::Pending;
                    next_step = BridgeNextStep::CheckStatus;
                    submitted = SubmittedState::True;
                    report_status = BridgeTransferStatus::BurnConfirmed;
                    warnings.push(
                        "source burn transaction is not yet confirmed; keep querying".to_string(),
                    );
                }
                SourceQueryState::Failed => {
                    step_result = BridgeStepResult::Failed;
                    next_step = BridgeNextStep::Burn;
                    submitted = SubmittedState::True;
                    report_status = BridgeTransferStatus::BurnFailed;
                    error = observation.receipt_error.clone();
                }
                SourceQueryState::Unknown => {
                    step_result = BridgeStepResult::Unknown;
                    next_step = BridgeNextStep::CheckStatus;
                    submitted = SubmittedState::True;
                    report_status = BridgeTransferStatus::BurnUnknown;
                    error = observation.receipt_error.clone();
                }
                SourceQueryState::Confirmed => {}
            },
            _ => {}
        }
    }

    // If a burn was observed confirmed, bind its message/verified facts into
    // the record before attestation/destination checks. Already-reconciled
    // records are left untouched so a repeated status/resume is idempotent.
    if matches!(source_step, Some(BridgeWriteStep::Burn))
        && let Some(observation) = source_observation.as_ref()
        && matches!(observation.state, SourceQueryState::Confirmed)
    {
        if let Some(tx) = source_tx.clone()
            && let Some(message_id) = observation.message_id
        {
            let needs_reconcile = record.burn().state() != BridgeStepState::Confirmed
                || record.burn().tx() != Some(&tx)
                || record.burn_tx() != Some(&tx)
                || record.message_id() != Some(message_id)
                || observation
                    .verified
                    .as_ref()
                    .is_some_and(|verified| record.verified() != Some(verified));
            if needs_reconcile
                && record.receive().state() != BridgeStepState::Confirmed
                && !matches!(
                    record.status(),
                    BridgeTransferStatus::Completed | BridgeTransferStatus::ManualIntervention
                )
            {
                let verified = observation.verified.clone();
                if let Ok(next_record) = rebuild_with_confirmed_burn(
                    &record,
                    tx,
                    message_id,
                    verified,
                    BridgeTransferStatus::BurnConfirmed,
                    BridgeNextStep::WaitForAttestation,
                    record.last_known().to_vec(),
                    now,
                ) {
                    let (new_revision, stored) = persist_record_if_changed(
                        deps,
                        current_revision,
                        &record,
                        next_record,
                        now,
                    );
                    current_revision = new_revision;
                    record = stored;
                }
            }
        }
    }

    // Destination consumed evidence from durable last-known facts.
    let consumed = fact_value(&record, "destinationConsumed") == Some("true");
    let credit_evidence = fact_value(&record, "destinationCreditEvidence") == Some("true");
    if consumed {
        let third_party_tx = chain_tx_from_last_known(
            record.route().destination(),
            &record,
            &["destinationThirdPartyTx", "destinationTx"],
        );
        if credit_evidence {
            if let Some(tx) = third_party_tx {
                destination_tx = Some(tx.clone());
                submitted = SubmittedState::True;
                step_result = BridgeStepResult::Completed;
                next_step = BridgeNextStep::Complete;
                if let Ok(next_record) = rebuild_with_confirmed_receive(
                    &record,
                    tx,
                    BridgeTransferStatus::Completed,
                    BridgeNextStep::Complete,
                    now,
                ) {
                    let (new_revision, stored) = persist_record_if_changed(
                        deps,
                        current_revision,
                        &record,
                        next_record,
                        now,
                    );
                    current_revision = new_revision;
                    record = stored;
                }
                warnings.push(
                    "message already consumed on the destination chain by a third party; verified destination credit evidence; do not resend".to_string(),
                );
            } else {
                report_status = BridgeTransferStatus::ManualIntervention;
                step_result = BridgeStepResult::Pending;
                next_step = BridgeNextStep::ManualIntervention;
                warnings.push(
                    "message already consumed but destination credit evidence is missing; verify manually".to_string(),
                );
                error = Some(bridge_error(
                    BridgeErrorCode::ManualIntervention,
                    BridgeStage::Status,
                    false,
                    "verify the destination credit evidence manually; never resend a consumed message",
                ));
            }
        } else {
            report_status = BridgeTransferStatus::ManualIntervention;
            step_result = BridgeStepResult::Pending;
            next_step = BridgeNextStep::ManualIntervention;
            warnings.push(
                "message already consumed but destination credit evidence is missing; verify manually".to_string(),
            );
            error = Some(bridge_error(
                BridgeErrorCode::ManualIntervention,
                BridgeStage::Status,
                false,
                "verify the destination credit evidence manually; never resend a consumed message",
            ));
        }
    }

    // Completed transfer needs no further attestation query.
    if record.status() == BridgeTransferStatus::Completed && error.is_none() {
        step_result = BridgeStepResult::Completed;
        next_step = BridgeNextStep::Complete;
        submitted = SubmittedState::True;
        destination_tx = record.receive().tx().cloned();
        if destination_tx.is_none() {
            destination_tx = chain_tx_from_last_known(
                record.route().destination(),
                &record,
                &["destinationThirdPartyTx", "destinationTx"],
            );
        }
        submitted = SubmittedState::True;
    } else if !consumed
        && (matches!(source_observation_state(&source_observation), None)
            || matches!(
                source_observation_state(&source_observation),
                Some(SourceQueryState::Confirmed)
            ))
    {
        if let (Some(tx), Some(message_id)) = (source_tx.clone(), effective_message_id(&record)) {
            if record.burn().state() == BridgeStepState::Confirmed
                || matches!(
                    source_observation_state(&source_observation),
                    Some(SourceQueryState::Confirmed)
                )
            {
                let block = source_observation.as_ref().and_then(|obs| obs.block_number);
                let source_template = source_observation
                    .as_ref()
                    .and_then(|observation| observation.message.as_deref());
                let query = query_attestation_with_wait(
                    deps,
                    &record,
                    &tx,
                    message_id,
                    source_template,
                    Some(block.unwrap_or(1)),
                    now,
                );
                if let Some(canonical_id) = query.rebound_message_id {
                    if let Ok(rebound) =
                        record_with_attested_message_fact(&record, canonical_id, query.observed_at)
                    {
                        let (new_revision, stored) = persist_record_if_changed(
                            deps,
                            current_revision,
                            &record,
                            rebound,
                            query.observed_at,
                        );
                        current_revision = new_revision;
                        record = stored;
                    }
                }
                attestation_field = query.outcome.attestation.clone();
                attestation_diagnostics = query
                    .outcome
                    .diagnostic
                    .as_ref()
                    .and_then(|diagnostic| diagnostic.bridge_diagnostics());
                let (status, step_next, query_error) =
                    attestation_status_from_outcome(&query.outcome);
                report_status = status;
                if !consumed
                    && matches!(
                        source_observation_state(&source_observation),
                        Some(SourceQueryState::Confirmed)
                    )
                {
                    if let Ok(next_record) =
                        rebuild_status_only(&record, status, step_next, query.observed_at)
                    {
                        let (new_revision, stored) = persist_record_if_changed(
                            deps,
                            current_revision,
                            &record,
                            next_record,
                            query.observed_at,
                        );
                        current_revision = new_revision;
                        record = stored;
                    }
                }
                if !consumed {
                    if matches!(
                        query.outcome.result_class,
                        IrisAttestationResultClass::Ready
                    ) {
                        if record.receive().state() == BridgeStepState::NotStarted {
                            step_result = BridgeStepResult::Pending;
                            next_step = BridgeNextStep::Receive;
                        } else {
                            step_result = BridgeStepResult::Simulated;
                            next_step = BridgeNextStep::Receive;
                        }
                    } else {
                        step_result = BridgeStepResult::Pending;
                        next_step = step_next;
                    }
                    if query_error.is_some() {
                        error = query_error;
                    }
                }
            }
        }
    }

    // Existing receive progress overrides generic attestation pending.
    if record.receive().state() == BridgeStepState::SubmitUnknown {
        if let Some(tx) = record.receive().tx().cloned() {
            let dest = observe_destination_tx(deps, record.route().destination(), &tx);
            match dest {
                SourceQueryState::Confirmed => {
                    if let Ok(next_record) = rebuild_with_confirmed_receive(
                        &record,
                        tx.clone(),
                        BridgeTransferStatus::Completed,
                        BridgeNextStep::Complete,
                        now,
                    ) {
                        let (_, stored) = persist_record_if_changed(
                            deps,
                            current_revision,
                            &record,
                            next_record,
                            now,
                        );
                        record = stored;
                    }
                    destination_tx = Some(tx);
                    submitted = SubmittedState::True;
                    step_result = BridgeStepResult::Completed;
                    next_step = BridgeNextStep::Complete;
                    report_status = BridgeTransferStatus::Completed;
                    error = None;
                    destination_pending_resolved = true;
                }
                SourceQueryState::Failed => {
                    destination_pending_resolved = true;
                    report_status = BridgeTransferStatus::ReceiveFailed;
                    step_result = BridgeStepResult::Failed;
                    next_step = BridgeNextStep::Receive;
                    submitted = SubmittedState::True;
                    error = Some(bridge_error(
                        BridgeErrorCode::SimulationFailed,
                        BridgeStage::Status,
                        false,
                        "the submitted destination transaction failed on-chain",
                    ));
                }
                SourceQueryState::Pending => {
                    report_status = BridgeTransferStatus::ReceiveUnknown;
                    step_result = BridgeStepResult::Pending;
                    next_step = BridgeNextStep::CheckStatus;
                    submitted = SubmittedState::True;
                    error = None;
                    destination_pending_resolved = true;
                }
                SourceQueryState::Unknown => {}
            }
        }
    }
    match record.receive().state() {
        BridgeStepState::Confirmed => {
            step_result = BridgeStepResult::Completed;
            submitted = SubmittedState::True;
            next_step = BridgeNextStep::Complete;
            destination_tx = record.receive().tx().cloned();
        }
        BridgeStepState::SubmitUnknown => {
            if report_status != BridgeTransferStatus::Completed {
                report_status = BridgeTransferStatus::ReceiveUnknown;
            }
            if !destination_pending_resolved && error.is_none() {
                step_result = BridgeStepResult::Unknown;
                submitted = SubmittedState::Unknown;
                next_step = BridgeNextStep::CheckStatus;
                error = Some(bridge_error(
                    BridgeErrorCode::SubmitUnknown,
                    BridgeStage::Receive,
                    true,
                    "query the destination transaction status first; never resend or re-burn",
                ));
            }
        }
        BridgeStepState::Failed | BridgeStepState::Rejected => {
            report_status = BridgeTransferStatus::ReceiveFailed;
            step_result = BridgeStepResult::Failed;
            next_step = BridgeNextStep::Receive;
        }
        BridgeStepState::Simulated => {
            if error.is_none() {
                report_status = BridgeTransferStatus::ReceiveSimulated;
                step_result = BridgeStepResult::Simulated;
                next_step = BridgeNextStep::Receive;
            }
        }
        _ => {}
    }
    match record.burn().state() {
        BridgeStepState::SubmitUnknown if error.is_none() => {
            report_status = BridgeTransferStatus::BurnUnknown;
            step_result = BridgeStepResult::Unknown;
            submitted = SubmittedState::Unknown;
            next_step = BridgeNextStep::CheckStatus;
            error = Some(bridge_error(
                BridgeErrorCode::SubmitUnknown,
                BridgeStage::Burn,
                true,
                "query the source transaction status first; never automatically re-burn",
            ));
        }
        BridgeStepState::Confirmed
            if matches!(
                source_observation_state(&source_observation),
                Some(SourceQueryState::Pending)
            ) =>
        {
            submitted = SubmittedState::True;
        }
        _ => {}
    }
    if record.status() == BridgeTransferStatus::ManualIntervention && !approve_failed_reconciled {
        report_status = BridgeTransferStatus::ManualIntervention;
        next_step = BridgeNextStep::ManualIntervention;
        if error.is_none() {
            error = Some(bridge_error(
                BridgeErrorCode::ManualIntervention,
                BridgeStage::Status,
                false,
                "follow the manual intervention guidance; no automatic refund exists",
            ));
        }
    }
    if record.status() == BridgeTransferStatus::Completed && error.is_none() {
        report_status = BridgeTransferStatus::Completed;
    }
    if resume {
        let plan = BridgeResumePlan::from_record(&record)?;
        next_step = plan.next_step();
        if !plan.restored_steps().is_empty() {
            let restored: Vec<&str> = plan
                .restored_steps()
                .iter()
                .map(|step| step.as_str())
                .collect();
            warnings.push(format!("restored completed steps: {}", restored.join(",")));
        }
        if plan.action() == BridgeResumeAction::RequestReattestationOnly
            && command == BridgeCommand::Reattest
        {
            warnings.push(
                "reattest only requests a fresh Iris attestation; it never authorizes a chain operation"
                    .to_string(),
            );
        }
        if error.is_none() && plan.action() == BridgeResumeAction::Complete {
            step_result = BridgeStepResult::Completed;
        }
        if error.is_none() && plan.action() == BridgeResumeAction::ManualIntervention {
            error = Some(bridge_error(
                BridgeErrorCode::ManualIntervention,
                BridgeStage::Resume,
                false,
                "follow the manual intervention guidance; no automatic refund exists",
            ));
        }
    }

    let mut parts = parts_from_record(command, &record, step_result, submitted, now);
    parts.message_id = effective_message_id(&record);
    parts.transfer_status = report_status;
    parts.source_tx = source_tx.take();
    parts.destination_tx = destination_tx;
    parts.attestation = attestation_field;
    parts.next_step = Some(next_step);
    parts.error = error;
    parts.warnings = warnings;
    parts.diagnostics = attestation_diagnostics;
    parts
        .missing
        .push(("quote", "quote is not retained for a status query"));
    parts.missing.push((
        "attestation",
        if record.burn().state() == BridgeStepState::Confirmed {
            "Iris attestation is not available for this status"
        } else {
            "attestation is queried only after the source burn is confirmed"
        },
    ));
    parts.missing.push((
        "confirmationDigest",
        "confirmation digest is produced only by a write simulation",
    ));
    parts.missing.push((
        "expiresAt",
        "preview expiry is produced only by a write simulation",
    ));
    parts.missing.push((
        "destinationTx",
        "no destination transaction identity is available",
    ));
    if parts.source_tx.is_none() {
        parts
            .missing
            .push(("sourceTx", "no source transaction identity is recorded"));
    }
    if parts.message_id.is_none() {
        parts.missing.push((
            "messageId",
            "no message identity is recorded for this transfer",
        ));
    }
    seal_report(parts)
}

fn observe_destination_tx(
    deps: &BridgeDependencies<'_>,
    destination: BridgeChain,
    tx: &BridgeTransactionIdentity,
) -> SourceQueryState {
    match tx.kind() {
        BridgeTransactionKind::EvmHash(hash)
            if matches!(
                destination,
                BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne
            ) =>
        {
            let Ok((task, _)) = evm_task(deps, destination) else {
                return SourceQueryState::Unknown;
            };
            let outcome = task.transaction_receipt(hash);
            match outcome.result {
                Some(receipt) if receipt.status() == uniclaviger_evm::ReceiptStatus::Success => {
                    SourceQueryState::Confirmed
                }
                Some(_) => SourceQueryState::Failed,
                None => match outcome.error {
                    Some(uniclaviger_evm::EvmError::ReceiptNotFound) => SourceQueryState::Pending,
                    Some(uniclaviger_evm::EvmError::RateLimited)
                    | Some(uniclaviger_evm::EvmError::TimedOut)
                    | Some(uniclaviger_evm::EvmError::ConnectionFailed)
                    | Some(uniclaviger_evm::EvmError::ConnectionReset)
                    | Some(uniclaviger_evm::EvmError::ServerError) => SourceQueryState::Pending,
                    _ => SourceQueryState::Unknown,
                },
            }
        }
        BridgeTransactionKind::SolanaSignature(signature)
            if destination == BridgeChain::SolanaMainnetBeta =>
        {
            let Ok(config) = solana_tx_config(deps) else {
                return SourceQueryState::Unknown;
            };
            let task = TxSubmitTask::new(deps.solana_transport, &config);
            match task
                .get_signature_statuses(&[*signature])
                .result
                .and_then(|statuses: SignatureStatuses| statuses.statuses.into_iter().next())
            {
                Some(SignatureStatus::Confirmed { .. } | SignatureStatus::Finalized { .. }) => {
                    SourceQueryState::Confirmed
                }
                Some(SignatureStatus::Failed { .. }) => SourceQueryState::Failed,
                Some(SignatureStatus::Processed { .. } | SignatureStatus::NotFound) => {
                    SourceQueryState::Pending
                }
                _ => SourceQueryState::Unknown,
            }
        }
        _ => SourceQueryState::Unknown,
    }
}

fn source_observation_state(observation: &Option<SourceObservation>) -> Option<SourceQueryState> {
    observation.as_ref().map(|obs| match obs.state {
        SourceQueryState::Pending => SourceQueryState::Pending,
        SourceQueryState::Confirmed => SourceQueryState::Confirmed,
        SourceQueryState::Failed => SourceQueryState::Failed,
        SourceQueryState::Unknown => SourceQueryState::Unknown,
    })
}

fn rebuild_with_confirmed_approve(
    record: &BridgeTransferRecord,
    tx: BridgeTransactionIdentity,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    let current_approve = record.approve();
    let approve = BridgeStepRecord::with_pointer(
        BridgeWriteStep::Approve,
        BridgeStepState::Confirmed,
        Some(tx),
        current_approve.current_preview_digest(),
        current_approve.preview_revision(),
        current_approve.record_revision(),
        current_approve.preview_history().to_vec(),
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the confirmed approve step",
        )
    })?;
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        BridgeTransferStatus::ApproveConfirmed,
        BridgeNextStep::Burn,
        record.burn_tx().cloned(),
        record.message_id(),
        record.verified().cloned(),
        approve,
        record.burn().clone(),
        record.receive().clone(),
        record.last_known().to_vec(),
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the transfer record with confirmed approve facts",
        )
    })
}

fn rebuild_with_confirmed_burn(
    record: &BridgeTransferRecord,
    tx: BridgeTransactionIdentity,
    message_id: MessageId,
    verified: Option<VerifiedTransferFacts>,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    last_known: Vec<LastKnownFact>,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    let current_burn = record.burn();
    let burn = BridgeStepRecord::with_pointer(
        BridgeWriteStep::Burn,
        BridgeStepState::Confirmed,
        Some(tx.clone()),
        current_burn.current_preview_digest(),
        current_burn.preview_revision(),
        current_burn.record_revision(),
        current_burn.preview_history().to_vec(),
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the confirmed burn step",
        )
    })?;
    let verified = verified.or_else(|| record.verified().cloned());
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        status,
        next_step,
        Some(tx),
        Some(message_id),
        verified,
        record.approve().clone(),
        burn,
        record.receive().clone(),
        last_known,
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the transfer record with confirmed burn facts",
        )
    })
}

fn rebuild_status_only(
    record: &BridgeTransferRecord,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        status,
        next_step,
        record.burn_tx().cloned(),
        record.message_id(),
        record.verified().cloned(),
        record.approve().clone(),
        record.burn().clone(),
        record.receive().clone(),
        record.last_known().to_vec(),
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the transfer record status",
        )
    })
}

fn rebuild_with_confirmed_receive(
    record: &BridgeTransferRecord,
    tx: BridgeTransactionIdentity,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    let current_receive = record.receive();
    let receive = BridgeStepRecord::with_pointer(
        BridgeWriteStep::Receive,
        BridgeStepState::Confirmed,
        Some(tx),
        current_receive.current_preview_digest(),
        current_receive.preview_revision(),
        current_receive.record_revision(),
        current_receive.preview_history().to_vec(),
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the confirmed receive step",
        )
    })?;
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        status,
        next_step,
        record.burn_tx().cloned(),
        record.message_id(),
        record.verified().cloned(),
        record.approve().clone(),
        record.burn().clone(),
        receive,
        record.last_known().to_vec(),
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the transfer record with destination completion",
        )
    })
}

pub(crate) fn run_read(
    parsed: &ParsedBridgeCommand,
    deps: &mut BridgeDependencies<'_>,
    now: Timestamp,
) -> Result<BridgeReport, BridgeError> {
    match parsed.input() {
        BridgeCommandInput::Routes { route, mode } => route_command_report(*route, *mode, now),
        BridgeCommandInput::Quote {
            route,
            amount,
            mode,
        } => quote_command_report(parsed, deps, now, *route, *amount, *mode),
        BridgeCommandInput::Prepare {
            route,
            payer,
            recipient,
            amount,
            mode,
            fee_bound,
        } => prepare_command_report(
            parsed,
            deps,
            now,
            *route,
            payer.clone(),
            recipient.clone(),
            *amount,
            *mode,
            *fee_bound,
        ),
        BridgeCommandInput::Status { lookup, message_id } => {
            build_status_report(BridgeCommand::Status, deps, lookup, *message_id, now, false)
        }
        BridgeCommandInput::Resume { lookup, message_id } => {
            build_status_report(BridgeCommand::Resume, deps, lookup, *message_id, now, true)
        }
        BridgeCommandInput::Reattest { lookup, message_id } => build_status_report(
            BridgeCommand::Reattest,
            deps,
            lookup,
            *message_id,
            now,
            true,
        ),
        _ => Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Resolve,
            false,
            "write commands are routed to the bridge write orchestrator",
        )),
    }
}
