//! Read-only bridge Host commands: routes, quote, prepare, status, resume and
//! reattest. These paths never construct a signer request, never claim a
//! preview and never broadcast.

use std::collections::BTreeMap;

use base64::Engine as _;
use uniclaviger_cctp::{
    BindMessageInput, BindMessageOutcome, BindMessageTask, BurnMessageExpectation,
    CctpProtocolTask, CctpQuoteInput, CctpQuoteTask, IrisAttestationRequest,
    IrisAttestationResultClass,
};
use uniclaviger_component_bridge_transfer::{
    BridgeResumeAction, CheckProtocolAmountInput, CheckProtocolAmountTask, EvidenceExpectation, ListRoutesInput,
    ListRoutesOutcome, ListRoutesTask, ObservedDestinationEvidence, ObservedMessageEvidence,
    ObservedProofEvidence, ObservedSourceEvidence, PrepareRecipientFact,
    PrepareTransferAllowanceFact, PrepareTransferApproval, PrepareTransferOutcome,
    PrepareTransferQuoteFact, PrepareTransferRecipientInput, PrepareTransferStep,
    PrepareTransferTask, ProofEvidenceState, QuoteTransferCosts, QuoteTransferFailure,
    QuoteTransferInput, QuoteTransferStep, QuoteTransferTask, RecordTransition,
    ResolveEvidenceInput, ResolveEvidenceOutcome, ResolveEvidenceTask, ResolvedEvidence,
    ResolvedRecordEvidence, ResumeTransferInput, ResumeTransferTask, SelectMessageInput,
    SelectMessageOutcome, SelectMessageTask, SourceEvidenceState, StatusResolution,
};
use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{AccountId, Revision, Timestamp, WalletAddress};
use uniclaviger_data::write::MessageDigest;
use uniclaviger_evm::{
    DecideApprovalInput, DecideApprovalOutcome, DecideApprovalTask, EstimateGasTask, EvmError,
    EvmProfile, EvmTask, ExtractApprovalInput, ExtractApprovalOutcome, ExtractApprovalTask,
    ExtractBurnCandidatesInput, ExtractBurnCandidatesOutcome, ExtractBurnCandidatesTask,
    ReadAllowanceTask, ReadFeeQuoteTask, ReadNonceTask, ReadReceiptTask, ReceiptStatus,
    VerifyNetworkTask,
};
use uniclaviger_rpc::{
    ReadAccountRequest, ReadAccountResultClass, ReadAccountTask, ReadTransactionError,
    ReadTransactionRequest, ReadTransactionResultClass, ReadTransactionTask,
};
use uniclaviger_solana_cctp::{
    AssessFeesInput, AssessFeesOutcome, AssessFeesTask, ExtractSentInput, ExtractSentOutcome,
    ExtractSentTask, ObservedSolanaAccount, ObservedSolanaInstruction, ObservedSolanaTransaction,
    ResolveRecipientInput, ResolveRecipientOutcome, ResolveRecipientTask, SolanaFeeAccount,
};
use uniclaviger_store::{
    BridgePreviewTask, BridgeRecordTask, LegacyCleanupPermission, RecordStepProgressOutcome,
    RecordStepProgressTask,
};
use uniclaviger_terminal::{BridgeCommandInput, BridgeTransferLookup, ParsedBridgeCommand};
use uniclaviger_tx_submit::{
    Commitment, QuoteRentOutcome, QuoteRentRequest, QuoteRentTask, SendOutcome,
    SignatureStatus, SignatureStatuses, TxSubmitConfig, TxSubmitTask,
};

use super::{
    BridgeDependencies, EvmResultOutcome, IrisAttestationQuery, ReportParts, RuntimeNow,
    bridge_error, evm_error, from_safe_result, iris_fee_facts, iris_unavailable_attestation,
    legacy_record_cleanup_permission, parts_from_record, query_iris_attestation_with_wait,
    retry_evm, retry_solana, seal_report, tx_error,
};

pub(crate) const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
pub(crate) const TOKEN_MESSENGER_PROGRAM: &str = "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe";
pub(crate) const MESSAGE_TRANSMITTER_PROGRAM: &str = "CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC";
pub(crate) const CURRENT_SLOT_FALLBACK: u64 = 1;

pub(crate) fn unknown_reason(code: UnknownReasonCode, message: &'static str) -> UnknownReason {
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

pub(crate) fn read_receipt_task<'a>(
    deps: &'a BridgeDependencies<'_>,
    chain: BridgeChain,
) -> Result<(ReadReceiptTask<'a>, &'static EvmProfile), BridgeError> {
    let profile =
        EvmProfile::select(chain).map_err(|error| evm_error(error, BridgeStage::Resolve))?;
    let endpoint = deps.endpoints.evm(chain)?.clone();
    let transport = evm_transport(deps, chain)?;
    let task = ReadReceiptTask::new(transport, profile, endpoint)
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

pub(crate) fn resolve_recipient_address(
    owner: &WalletAddress,
) -> Result<(WalletAddress, WalletAddress), BridgeError> {
    match ResolveRecipientTask::new().run(ResolveRecipientInput::Address { owner }) {
        ResolveRecipientOutcome::Address { usdc_mint, ata, .. } => Ok((usdc_mint, ata)),
        ResolveRecipientOutcome::Rejected(error) => Err(error),
        _ => Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "resolve the canonical native USDC recipient address",
        )),
    }
}

pub(crate) fn read_solana_recipient(
    deps: &BridgeDependencies<'_>,
    owner: &WalletAddress,
) -> Result<SolanaUsdcRecipient, BridgeError> {
    let (_usdc_mint, ata) = resolve_recipient_address(owner)?;
    let account = read_solana_account(deps, &ata)?;
    match ResolveRecipientTask::new().run(ResolveRecipientInput::Observed {
        expected_owner: Some(owner),
        recipient_token_account: &account,
        usdc_mint_account: None,
    }) {
        ResolveRecipientOutcome::Recipient(recipient) => Ok(recipient),
        ResolveRecipientOutcome::Rejected(error) => Err(error),
        _ => Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "resolve the observed native USDC recipient account",
        )),
    }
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
    if evm_outcome(retry_evm(deps, || verify_task.run()), BridgeStage::Quote).is_err() {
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

pub(crate) fn solana_rent_fact(deps: &BridgeDependencies<'_>) -> Fact<SolanaRentEstimate> {
    let Ok(config) = solana_tx_config(deps) else {
        return Fact::Unknown(unknown_reason(
            UnknownReasonCode::SourceUnavailable,
            "Solana RPC endpoint is invalid",
        ));
    };
    let account = SolanaFeeAccount::RecipientAta;
    let account_bytes = match AssessFeesTask::new().run(AssessFeesInput::AccountBytes { account }) {
        AssessFeesOutcome::AccountBytes(bytes) => bytes,
        _ => {
            return Fact::Unknown(unknown_reason(
                UnknownReasonCode::SourceUnavailable,
                "Solana rent exemption quote is unavailable",
            ));
        }
    };
    let task = QuoteRentTask::new(deps.solana_transport, &config);
    let bytes = u32::try_from(account_bytes).unwrap_or(u32::MAX);
    let rent_lamports = match retry_solana(deps, || task.run(&QuoteRentRequest::new(bytes))) {
        QuoteRentOutcome {
            rent: Some(rent), ..
        } => Fact::Known(rent.lamports),
        _ => Fact::Unknown(unknown_reason(
            UnknownReasonCode::SourceUnavailable,
            "Solana rent exemption quote is unavailable",
        )),
    };
    match AssessFeesTask::new().run(AssessFeesInput::Rent {
        account,
        rent_lamports: &rent_lamports,
    }) {
        AssessFeesOutcome::Rent(fact) => fact,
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
    let (fee_bps, fast_allowance) = iris_fee_facts(deps, route, mode);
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
        solana_rent_fact(deps)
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

fn prepare_outcome_error(
    outcome: PrepareTransferOutcome,
) -> Result<PrepareTransferOutcome, BridgeError> {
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
    let _ = evm_outcome(retry_evm(deps, || verify_task.run()), BridgeStage::Precheck)?;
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
            DecideApprovalOutcome::ExactAmount {
                spender, amount, ..
            } => PrepareTransferAllowanceFact::Required { spender, amount },
            DecideApprovalOutcome::UnsupportedSource => {
                PrepareTransferAllowanceFact::Unavailable(evm_error(
                    uniclaviger_evm::EvmError::UnsupportedNetwork,
                    BridgeStage::Precheck,
                ))
            }
            DecideApprovalOutcome::WrongSpender => {
                PrepareTransferAllowanceFact::Unavailable(evm_error(
                    uniclaviger_evm::EvmError::SpenderNotAllowed,
                    BridgeStage::Precheck,
                ))
            }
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
    cleanup: LegacyCleanupPermission,
) -> Result<(Revision, BridgeTransferRecord), BridgeError> {
    let task = BridgeRecordTask::new(&deps.store);
    from_safe_result(task.load(transfer_id, now, cleanup), BridgeStage::Status).map_err(|_| {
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
    match RecordStepProgressTask::new(&deps.store).record(
        record.clone(),
        expected_revision,
        now,
    ) {
        RecordStepProgressOutcome::Recorded(stored) => Ok((expected_revision.next(), stored)),
        RecordStepProgressOutcome::RevisionConflict(_)
        | RecordStepProgressOutcome::IllegalTransition(_) => Err(bridge_error(
            BridgeErrorCode::StoreUnavailable,
            BridgeStage::Store,
            true,
            "inspect the local bridge store and retry",
        )),
    }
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

pub(crate) fn fact_value<'a>(record: &'a BridgeTransferRecord, key: &str) -> Option<&'a str> {
    record
        .last_known()
        .iter()
        .find(|fact| fact.key() == key)
        .map(LastKnownFact::value)
}

pub(crate) fn tx_lookup_string(tx: &BridgeTransactionIdentity) -> Option<String> {
    match tx.kind() {
        BridgeTransactionKind::EvmHash(hash) => Some(hash.as_str().to_string()),
        BridgeTransactionKind::SolanaSignature(signature) => Some(signature.to_base58()),
    }
}

pub(crate) struct SourceObservation {
    pub state: SourceEvidenceState,
    pub block_number: Option<u64>,
    pub message: Option<Vec<u8>>,
    pub message_id: Option<MessageId>,
    pub verified: Option<VerifiedTransferFacts>,
    pub receipt_error: Option<BridgeError>,
}

fn evm_message_candidates(
    profile: &EvmProfile,
    receipt: &uniclaviger_evm::EvmReceipt,
) -> Vec<(MessageId, Vec<u8>)> {
    let ExtractBurnCandidatesOutcome::Candidates(candidates) =
        ExtractBurnCandidatesTask::new().run(ExtractBurnCandidatesInput { profile, receipt })
    else {
        return Vec::new();
    };
    candidates
        .into_iter()
        .filter_map(|candidate| {
            let message_id = MessageId::from_bytes(candidate.message_hash()).ok()?;
            Some((message_id, candidate.into_message()))
        })
        .collect()
}

/// Derive the deterministic approve transfer id from one successful EVM
/// receipt's native-USDC Approval log so source-tx lookup can reconcile an
/// approve_unknown record without scanning the local store.
fn evm_approve_transfer_id(
    profile: &EvmProfile,
    receipt: &uniclaviger_evm::EvmReceipt,
) -> Option<BridgeTransferId> {
    let ExtractApprovalOutcome::Approval(event) =
        ExtractApprovalTask::new().run(ExtractApprovalInput { profile, receipt })
    else {
        return None;
    };
    let payer = ChainAccountAddress::evm(profile.chain(), event.owner().clone()).ok()?;
    let route = BridgeRoute::new(profile.chain(), BridgeChain::SolanaMainnetBeta);
    Some(RuntimeNow::approve_transfer_id(
        route,
        &payer,
        event.token(),
        event.spender(),
        event.amount(),
    ))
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
    let observed_transaction = ObservedSolanaTransaction {
        account_keys: transaction.account_keys.clone(),
        instructions: transaction
            .instructions
            .iter()
            .map(|instruction| ObservedSolanaInstruction {
                program_id_index: instruction.program_id_index,
                accounts: instruction.accounts.clone(),
            })
            .collect(),
    };
    let event_accounts = match ExtractSentTask::new().run(ExtractSentInput::Transaction {
        transaction: &observed_transaction,
    }) {
        ExtractSentOutcome::EventAccounts(accounts) => accounts,
        _ => Vec::new(),
    };
    let mut candidates = Vec::new();
    for event_wallet in event_accounts {
        let Ok(account) = read_solana_account(deps, &event_wallet) else {
            continue;
        };
        if !account.exists {
            continue;
        }
        if let ExtractSentOutcome::Event(event) =
            ExtractSentTask::new().run(ExtractSentInput::Account { account: &account })
        {
            if let Some(message_id) =
                parse_observed_message(&event.message).map(|observed| observed.message_id)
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
            let Ok((task, profile)) = read_receipt_task(deps, route.source()) else {
                return SourceObservation {
                    state: SourceEvidenceState::Unknown,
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
            match evm_outcome(task.run(hash), BridgeStage::Status) {
                Ok(receipt) => {
                    let block = Some(receipt.block_number());
                    if receipt.status() == uniclaviger_evm::ReceiptStatus::Reverted {
                        return SourceObservation {
                            state: SourceEvidenceState::Failed,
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
                            state: SourceEvidenceState::Confirmed,
                            block_number: block,
                            message: None,
                            message_id: None,
                            verified: None,
                            receipt_error: None,
                        };
                    }
                    let candidates = evm_message_candidates(profile, &receipt);
                    let candidate_ids: Vec<MessageId> =
                        candidates.iter().map(|(id, _)| *id).collect();
                    let selection = SelectMessageTask::new().run(SelectMessageInput {
                        candidates: candidate_ids,
                        selected: expected_message_id,
                    });
                    let selected = match &selection {
                        SelectMessageOutcome::Selected(message_id) => {
                            let message_id = *message_id;
                            candidates.into_iter().find(|(id, _)| *id == message_id)
                        }
                        _ => None,
                    };
                    match selected {
                        Some((message_id, raw)) => {
                            let verified = source_verified_from_raw(deps, route, &raw, expected);
                            SourceObservation {
                                state: SourceEvidenceState::Confirmed,
                                block_number: block,
                                message: Some(raw),
                                message_id: Some(message_id),
                                verified,
                                receipt_error: None,
                            }
                        }
                        None => SourceObservation {
                            state: SourceEvidenceState::Unknown,
                            block_number: block,
                            message: None,
                            message_id: None,
                            verified: None,
                            receipt_error: Some(match selection {
                                SelectMessageOutcome::NoCandidate => bridge_error(
                                    BridgeErrorCode::NoMatchingTransfer,
                                    BridgeStage::Status,
                                    false,
                                    "decodable source burn message was not found in the receipt",
                                ),
                                SelectMessageOutcome::SelectionRequired
                                | SelectMessageOutcome::WrongMessage => bridge_error(
                                    BridgeErrorCode::MultipleCandidates,
                                    BridgeStage::Status,
                                    false,
                                    "pass --message-id to select one source message candidate explicitly",
                                ),
                                SelectMessageOutcome::Selected(_) => bridge_error(
                                    BridgeErrorCode::NoMatchingTransfer,
                                    BridgeStage::Status,
                                    false,
                                    "decodable source burn message was not found in the receipt",
                                ),
                            }),
                        },
                    }
                }
                Err(error) if error.code() == BridgeErrorCode::SubmitUnknown => SourceObservation {
                    state: SourceEvidenceState::Pending,
                    block_number: None,
                    message: None,
                    message_id: None,
                    verified: None,
                    receipt_error: None,
                },
                Err(error) => SourceObservation {
                    state: SourceEvidenceState::Unknown,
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
                    state: SourceEvidenceState::Unknown,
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
                        state: SourceEvidenceState::Confirmed,
                        block_number: None,
                        message: None,
                        message_id: None,
                        verified: None,
                        receipt_error: None,
                    }
                }
                Some(SignatureStatus::Failed { .. }) => SourceObservation {
                    state: SourceEvidenceState::Failed,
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
                    state: SourceEvidenceState::Pending,
                    block_number: None,
                    message: None,
                    message_id: None,
                    verified: None,
                    receipt_error: None,
                },
                Some(SignatureStatus::NotFound) => SourceObservation {
                    state: SourceEvidenceState::Pending,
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
                        state: SourceEvidenceState::Unknown,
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
            state: SourceEvidenceState::Unknown,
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

pub(crate) fn resolve_record_evidence(
    record: &BridgeTransferRecord,
) -> Option<ResolvedRecordEvidence> {
    let asset = native_usdc_asset(record.route().source());
    match ResolveEvidenceTask::new().run(ResolveEvidenceInput::Record { record, asset }) {
        ResolveEvidenceOutcome::Matched(ResolvedEvidence::Record(resolved)) => Some(resolved),
        _ => None,
    }
}

pub(crate) fn resolved_effective_message_id(record: &BridgeTransferRecord) -> Option<MessageId> {
    resolve_record_evidence(record).and_then(|resolved| resolved.effective_message_id)
}

fn record_message_candidates(record: &BridgeTransferRecord) -> Vec<MessageId> {
    let Some(resolved) = resolve_record_evidence(record) else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    if let Some(message_id) = resolved.recorded_message_id {
        candidates.push(message_id);
    }
    if let Some(message_id) = resolved.effective_message_id
        && !candidates.contains(&message_id)
    {
        candidates.push(message_id);
    }
    candidates
}

fn select_message_error(code: BridgeErrorCode, message: &'static str) -> BridgeError {
    bridge_error(code, BridgeStage::Status, false, message)
}

fn select_persisted_message(
    deps: &BridgeDependencies<'_>,
    transaction: &BridgeTransactionIdentity,
    requested: MessageId,
    now: Timestamp,
) -> Option<(Revision, BridgeTransferRecord)> {
    let ProcessResult::Completed(Some((revision, persisted))) =
        BridgeRecordTask::new(&deps.store).find_by_source_transaction(
            transaction,
            now,
            legacy_record_cleanup_permission(),
        )
    else {
        return None;
    };
    let candidates = record_message_candidates(&persisted);
    match SelectMessageTask::new().run(SelectMessageInput {
        candidates,
        selected: Some(requested),
    }) {
        SelectMessageOutcome::Selected(_) => Some((revision, persisted)),
        _ => None,
    }
}

pub(crate) fn parse_observed_message(raw: &[u8]) -> Option<uniclaviger_cctp::ObservedMessage> {
    match BindMessageTask::new().run(BindMessageInput::Observed { raw_message: raw }) {
        BindMessageOutcome {
            observed: Some(observed),
            ..
        } => Some(observed),
        _ => None,
    }
}

pub(crate) fn resolve_observed_message(
    deps: &BridgeDependencies<'_>,
    observed: &uniclaviger_cctp::ObservedMessage,
    expected: Option<&VerifiedTransferFacts>,
) -> Option<VerifiedTransferFacts> {
    let destination = observed.destination_domain.chain();
    let solana_recipient = match (destination, expected) {
        (BridgeChain::SolanaMainnetBeta, Some(expected)) => match expected.recipient().address() {
            BridgeRecipientAddress::Solana(recipient) => Some(recipient.clone()),
            _ => return None,
        },
        (BridgeChain::SolanaMainnetBeta, None) => {
            let ata = WalletAddress::from_bytes(observed.mint_recipient);
            let account = read_solana_account(deps, &ata).ok()?;
            match ResolveRecipientTask::new().run(ResolveRecipientInput::Observed {
                expected_owner: None,
                recipient_token_account: &account,
                usdc_mint_account: None,
            }) {
                ResolveRecipientOutcome::Recipient(recipient) => Some(recipient),
                _ => return None,
            }
        }
        _ => None,
    };
    let evidence = ObservedMessageEvidence {
        message_id: observed.message_id,
        source_domain: observed.source_domain,
        destination_domain: observed.destination_domain,
        asset: observed.asset.clone(),
        amount: observed.amount,
        payer: observed.payer.clone(),
        mint_recipient: observed.mint_recipient,
        solana_recipient: solana_recipient.as_ref(),
    };
    let expectation = expected.map(|verified| EvidenceExpectation {
        verified: Some(verified),
        payer: None,
        message_id: None,
    });
    match ResolveEvidenceTask::new().run(ResolveEvidenceInput::Observe {
        observed: &evidence,
        expectation: expectation.as_ref(),
    }) {
        ResolveEvidenceOutcome::Matched(ResolvedEvidence::Message(resolved)) => {
            Some(resolved.verified)
        }
        _ => None,
    }
}

pub(crate) fn record_burn_expectation(
    record: &BridgeTransferRecord,
    expected_message_id: MessageId,
) -> Option<(ResolvedRecordEvidence, BurnMessageExpectation)> {
    let resolved = resolve_record_evidence(record)?;
    let expectation = BurnMessageExpectation {
        route: record.route(),
        asset: resolved.verified.asset().clone(),
        amount: resolved.verified.amount(),
        recipient: resolved.verified.recipient().clone(),
        expected_message_id: Some(expected_message_id),
        expected_payer: Some(record.payer().clone()),
    };
    Some((resolved, expectation))
}

/// Single Host path for protocol message binding and product association of
/// one canonical attested message against a durable transfer record. Protocol
/// binding and source-template matching are answered only by cctp BindMessage
/// and the product association only by bridge-transfer ResolveEvidence.
pub(crate) fn verify_attested_message_binding(
    record: &BridgeTransferRecord,
    message_id: MessageId,
    canonical_raw: &[u8],
    source_template: Option<&[u8]>,
) -> Result<VerifiedTransferFacts, BridgeError> {
    let Some((resolved, expectation)) = record_burn_expectation(record, message_id) else {
        return Err(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Status,
            false,
            "attested message does not bind the recorded transfer facts",
        ));
    };
    let outcome = BindMessageTask::new().run(BindMessageInput::Bound {
        raw_message: canonical_raw,
        expectation: &expectation,
        source_template,
    });
    let Some(decoded) = outcome.message else {
        return Err(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Status,
            false,
            "attested message does not bind the recorded transfer facts",
        ));
    };
    let solana_recipient = match decoded.recipient.address() {
        BridgeRecipientAddress::Solana(recipient) => Some(recipient.clone()),
        _ => None,
    };
    let evidence = ObservedMessageEvidence {
        message_id: decoded.message_id,
        source_domain: decoded.route.source_domain(),
        destination_domain: decoded.route.destination_domain(),
        asset: decoded.asset.clone(),
        amount: decoded.amount,
        payer: decoded.payer.clone(),
        mint_recipient: decoded.mint_recipient,
        solana_recipient: solana_recipient.as_ref(),
    };
    let expectation = EvidenceExpectation {
        verified: Some(&resolved.verified),
        payer: Some(record.payer()),
        message_id: Some(message_id),
    };
    match ResolveEvidenceTask::new().run(ResolveEvidenceInput::Observe {
        observed: &evidence,
        expectation: Some(&expectation),
    }) {
        ResolveEvidenceOutcome::Matched(ResolvedEvidence::Message(resolved)) => {
            Ok(resolved.verified)
        }
        _ => Err(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Status,
            false,
            "attested message does not bind the recorded transfer facts",
        )),
    }
}

pub(crate) fn solana_event_template_for_record(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
) -> Result<Option<Vec<u8>>, BridgeError> {
    let Some(event_key) =
        fact_value(record, "eventAccount").and_then(|text| WalletAddress::parse(text).ok())
    else {
        return Ok(None);
    };
    let account = read_solana_account(deps, &event_key)?;
    if !account.exists {
        return Err(bridge_error(
            BridgeErrorCode::DestinationProofMissing,
            BridgeStage::Status,
            false,
            "source event account is unavailable for attested message binding",
        ));
    }
    if account.data.is_none() {
        return Err(bridge_error(
            BridgeErrorCode::DestinationProofMissing,
            BridgeStage::Status,
            false,
            "source event account data is unavailable for attested message binding",
        ));
    }
    match ExtractSentTask::new().run(ExtractSentInput::Account { account: &account }) {
        ExtractSentOutcome::Event(event) => Ok(Some(event.message)),
        ExtractSentOutcome::Rejected(error) => Err(bridge_error(
            error.code(),
            BridgeStage::Status,
            false,
            "decode the source MessageSent event account",
        )),
        _ => Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "decode the source MessageSent event account",
        )),
    }
}

fn source_verified_from_raw(
    deps: &BridgeDependencies<'_>,
    route: BridgeRoute,
    raw: &[u8],
    expected: Option<&VerifiedTransferFacts>,
) -> Option<VerifiedTransferFacts> {
    let observed = parse_observed_message(raw)?;
    if observed.source_domain.chain() != route.source()
        || observed.destination_domain.chain() != route.destination()
    {
        return None;
    }
    resolve_observed_message(deps, &observed, expected)
}

fn source_facts_from_observed(
    deps: &BridgeDependencies<'_>,
    route: BridgeRoute,
    observed: &uniclaviger_cctp::ObservedMessage,
    tx: &BridgeTransactionIdentity,
) -> Option<BridgeTransferRecord> {
    if observed.source_domain != route.source_domain()
        || observed.destination_domain != route.destination_domain()
    {
        return None;
    }
    let amount = observed.amount;
    let mode = observed.requested_mode;
    let fee_bound = observed.max_fee;
    if CheckProtocolAmountTask::new()
        .check(CheckProtocolAmountInput::Terms { amount, fee_bound })
        .error_code
        .is_some()
    {
        return None;
    }
    let verified = resolve_observed_message(deps, observed, None)?;
    let payer = observed.payer.clone();
    let transfer_id = RuntimeNow::bridge_transfer_id(
        route,
        &payer,
        verified.recipient(),
        amount,
        mode,
        fee_bound,
    );
    let source_request_id = RuntimeNow::bridge_source_request_id("source", transfer_id.as_str());
    let message_id = observed.message_id;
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
) -> Result<(Option<Revision>, BridgeTransferRecord), BridgeError> {
    match lookup {
        BridgeTransferLookup::TransferId { transfer_id } => {
            let (revision, record) = load_record_by_id(
                deps,
                transfer_id,
                now,
                legacy_record_cleanup_permission(),
            )?;
            Ok((Some(revision), record))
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
                    let (task, profile) = read_receipt_task(deps, *source)?;
                    let outcome = task.run(hash);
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
                                    .find_by_source_transaction(
                                        transaction,
                                        now,
                                        legacy_record_cleanup_permission(),
                                    )
                            {
                                return Ok((Some(revision), record));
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
                                    .find_by_source_transaction(
                                        transaction,
                                        now,
                                        legacy_record_cleanup_permission(),
                                    )
                            {
                                return Ok((Some(revision), record));
                            }
                            evm_outcome(outcome, BridgeStage::Status)?
                        }
                    };
                    let candidates = evm_message_candidates(profile, &receipt);
                    if candidates.is_empty() {
                        if let ProcessResult::Completed(Some((revision, record))) =
                            BridgeRecordTask::new(&deps.store)
                                .find_by_source_transaction(
                                    transaction,
                                    now,
                                    legacy_record_cleanup_permission(),
                                )
                        {
                            return Ok((Some(revision), record));
                        }
                        if let Some(approve_id) = evm_approve_transfer_id(profile, &receipt)
                            && let Ok((revision, record)) = load_record_by_id(
                                deps,
                                &approve_id,
                                now,
                                legacy_record_cleanup_permission(),
                            )
                        {
                            return Ok((Some(revision), record));
                        }
                    }
                    candidates
                }
                BridgeTransactionKind::SolanaSignature(signature) => {
                    solana_transaction_candidates(deps, signature)?
                }
            };
            let ids: Vec<MessageId> = candidates.iter().map(|(id, _)| *id).collect();
            let selected = match SelectMessageTask::new().run(SelectMessageInput {
                candidates: ids,
                selected: message_id,
            }) {
                SelectMessageOutcome::Selected(selected) => selected,
                SelectMessageOutcome::SelectionRequired => {
                    return Err(select_message_error(
                        BridgeErrorCode::MultipleCandidates,
                        "select one message id explicitly; multiple candidates are never guessed",
                    ));
                }
                SelectMessageOutcome::NoCandidate => {
                    if let Some(requested) = message_id
                        && let Some((revision, persisted)) =
                            select_persisted_message(deps, transaction, requested, now)
                    {
                        return Ok((Some(revision), persisted));
                    }
                    return Err(select_message_error(
                        BridgeErrorCode::NoMatchingTransfer,
                        "provide a source transaction or transfer id that has a recorded message",
                    ));
                }
                SelectMessageOutcome::WrongMessage => {
                    if let Some(requested) = message_id
                        && let Some((revision, persisted)) =
                            select_persisted_message(deps, transaction, requested, now)
                    {
                        return Ok((Some(revision), persisted));
                    }
                    return Err(select_message_error(
                        BridgeErrorCode::NoMatchingTransfer,
                        "select one message id from the recorded candidates",
                    ));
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
            let observed = parse_observed_message(&raw).ok_or_else(|| {
                bridge_error(
                    BridgeErrorCode::NoMatchingTransfer,
                    BridgeStage::Status,
                    false,
                    "source message is not a canonical CCTP V2 burn message",
                )
            })?;
            let inferred_destination = observed.destination_domain.chain();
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
            if let Some(record) = source_facts_from_observed(deps, route, &observed, transaction) {
                if let Ok((revision, persisted)) =
                    load_record_by_id(
                        deps,
                        record.transfer_id(),
                        now,
                        legacy_record_cleanup_permission(),
                    )
                {
                    return Ok((Some(revision), persisted));
                }
                return Ok((None, record));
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

fn query_status_attestation(
    deps: &BridgeDependencies<'_>,
    record: &BridgeTransferRecord,
    transaction: &BridgeTransactionIdentity,
    message_id: MessageId,
    source_template: Option<&[u8]>,
    observed_block: Option<u64>,
    start: Timestamp,
) -> IrisAttestationQuery {
    let source_chain = record.route().source();
    let Some(tx_text) = tx_lookup_string(transaction) else {
        return IrisAttestationQuery {
            outcome: iris_unavailable_attestation(message_id, start),
            observed_at: start,
            rebound_message_id: None,
        };
    };
    let request = IrisAttestationRequest {
        source_domain: source_chain.domain(),
        transaction_hash: tx_text,
        expected_message_id: Some(message_id),
    };
    query_iris_attestation_with_wait(deps, request, observed_block, start, true, |candidate| {
        match candidate.result_class {
            IrisAttestationResultClass::Pending => true,
            IrisAttestationResultClass::Ready
            | IrisAttestationResultClass::Expired
            | IrisAttestationResultClass::FastExpired => {
                match (candidate.message_id, candidate.raw_message.as_deref()) {
                    (Some(canonical_id), Some(raw))
                        if source_chain == BridgeChain::SolanaMainnetBeta =>
                    {
                        let Ok(template) = solana_event_template_for_record(deps, record) else {
                            return false;
                        };
                        verify_attested_message_binding(
                            record,
                            canonical_id,
                            raw,
                            template.as_deref(),
                        )
                        .is_ok()
                    }
                    (Some(canonical_id), Some(raw)) => {
                        let Some(template) = source_template else {
                            return false;
                        };
                        verify_attested_message_binding(record, canonical_id, raw, Some(template))
                            .is_ok()
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    })
}

fn proof_evidence_state(
    outcome: &uniclaviger_cctp::IrisAttestationOutcome,
) -> ProofEvidenceState {
    match outcome.result_class {
        IrisAttestationResultClass::Ready => ProofEvidenceState::Ready,
        IrisAttestationResultClass::Pending => ProofEvidenceState::Pending,
        IrisAttestationResultClass::Expired => ProofEvidenceState::Expired,
        IrisAttestationResultClass::FastExpired => ProofEvidenceState::FastExpired,
        IrisAttestationResultClass::RateLimited => ProofEvidenceState::RateLimited,
        IrisAttestationResultClass::Unavailable => ProofEvidenceState::Unavailable,
        IrisAttestationResultClass::Refused => ProofEvidenceState::Refused,
    }
}

struct OwnedProofObservation {
    state: ProofEvidenceState,
    attestation: Option<IrisAttestation>,
    rebound_message_id: Option<MessageId>,
    observed_at: Timestamp,
}

impl OwnedProofObservation {
    fn as_observed(&self) -> ObservedProofEvidence<'_> {
        ObservedProofEvidence {
            state: self.state,
            attestation: self.attestation.as_ref(),
            rebound_message_id: self.rebound_message_id,
            observed_at: self.observed_at,
        }
    }
}

fn status_resolution(outcome: ResolveEvidenceOutcome) -> StatusResolution {
    match outcome {
        ResolveEvidenceOutcome::Matched(ResolvedEvidence::Status(resolution))
        | ResolveEvidenceOutcome::PendingVerification(ResolvedEvidence::Status(resolution))
        | ResolveEvidenceOutcome::Conflicting(ResolvedEvidence::Status(resolution)) => resolution,
        _ => unreachable!("Status input always answers status evidence"),
    }
}

fn apply_status_transitions(
    deps: &BridgeDependencies<'_>,
    record: &mut BridgeTransferRecord,
    current_revision: &mut Option<Revision>,
    transitions: Vec<RecordTransition>,
) {
    for transition in transitions {
        let (new_revision, stored) = persist_record_if_changed(
            deps,
            *current_revision,
            record,
            transition.record,
            transition.observed_at,
        );
        *current_revision = new_revision;
        *record = stored;
    }
}

fn read_status_report(
    command: BridgeCommand,
    deps: &BridgeDependencies<'_>,
    lookup: &BridgeTransferLookup,
    requested_message_id: Option<MessageId>,
    now: Timestamp,
) -> Result<BridgeReport, BridgeError> {
    let (revision, mut record) = resolve_lookup(deps, lookup, requested_message_id, now)?;
    if let Some(selected) = requested_message_id {
        let candidates = record_message_candidates(&record);
        let has_recorded_candidate = !candidates.is_empty();
        let outcome = SelectMessageTask::new().run(SelectMessageInput {
            candidates,
            selected: Some(selected),
        });
        if !matches!(outcome, SelectMessageOutcome::Selected(_)) {
            if has_recorded_candidate {
                return Err(bridge_error(
                    BridgeErrorCode::MessageMismatch,
                    BridgeStage::Status,
                    false,
                    "select the message identity recorded for this transfer",
                ));
            }
            if record.burn().state() == BridgeStepState::Confirmed {
                return Err(bridge_error(
                    BridgeErrorCode::MessageMismatch,
                    BridgeStage::Status,
                    false,
                    "select the exact recorded message identity",
                ));
            }
        }
    }
    let mut current_revision = revision;
    let resolved_record = resolve_record_evidence(&record);
    let expected_source_facts = record
        .verified()
        .cloned()
        .or_else(|| resolved_record.as_ref().map(|resolved| resolved.verified.clone()));
    let (source_step, source_tx) = resolved_record
        .as_ref()
        .map(|resolved| (resolved.source_step, resolved.source_tx.clone()))
        .unwrap_or((None, None));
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
    let observed_source = match (source_step, source_tx.as_ref(), source_observation.as_ref()) {
        (Some(step), Some(tx), Some(observation)) => Some(ObservedSourceEvidence {
            step,
            transaction: tx,
            state: observation.state,
            block_number: observation.block_number,
            message_id: observation.message_id,
            verified: observation.verified.as_ref(),
            receipt_error: observation.receipt_error.as_ref(),
        }),
        _ => None,
    };
    let mut resolution = status_resolution(ResolveEvidenceTask::new().run(
        ResolveEvidenceInput::Status {
            record: &record,
            source: observed_source.as_ref(),
            proof: None,
            destination: None,
            now,
        },
    ));
    apply_status_transitions(
        deps,
        &mut record,
        &mut current_revision,
        std::mem::take(&mut resolution.record_transitions),
    );
    let mut proof_observation: Option<OwnedProofObservation> = None;
    let mut attestation_diagnostics = None;
    if let Some(request) = resolution.proof_request.clone() {
        let source_template = source_observation
            .as_ref()
            .and_then(|observation| observation.message.as_deref());
        let observed_block = source_observation
            .as_ref()
            .and_then(|observation| observation.block_number);
        let query = query_status_attestation(
            deps,
            &record,
            &request.transaction,
            request.message_id,
            source_template,
            Some(observed_block.unwrap_or(1)),
            now,
        );
        attestation_diagnostics = query
            .outcome
            .diagnostic
            .as_ref()
            .and_then(|diagnostic| diagnostic.bridge_diagnostics());
        proof_observation = Some(OwnedProofObservation {
            state: proof_evidence_state(&query.outcome),
            attestation: query.outcome.attestation.clone(),
            rebound_message_id: query.rebound_message_id,
            observed_at: query.observed_at,
        });
        let outcome = ResolveEvidenceTask::new().run(ResolveEvidenceInput::Status {
            record: &record,
            source: observed_source.as_ref(),
            proof: proof_observation
                .as_ref()
                .map(OwnedProofObservation::as_observed)
                .as_ref(),
            destination: None,
            now,
        });
        resolution = status_resolution(outcome);
        apply_status_transitions(
            deps,
            &mut record,
            &mut current_revision,
            std::mem::take(&mut resolution.record_transitions),
        );
    }
    if let Some(transaction) = resolution.destination_query.clone() {
        let destination_state = observe_destination_tx(
            deps,
            record.route().destination(),
            &transaction,
        );
        let outcome = ResolveEvidenceTask::new().run(ResolveEvidenceInput::Status {
            record: &record,
            source: observed_source.as_ref(),
            proof: proof_observation
                .as_ref()
                .map(OwnedProofObservation::as_observed)
                .as_ref(),
            destination: Some(ObservedDestinationEvidence {
                state: destination_state,
            }),
            now,
        });
        resolution = status_resolution(outcome);
        apply_status_transitions(
            deps,
            &mut record,
            &mut current_revision,
            std::mem::take(&mut resolution.record_transitions),
        );
    }

    if matches!(command, BridgeCommand::Resume | BridgeCommand::Reattest) {
        let outcome = ResumeTransferTask::new().run(ResumeTransferInput {
            command,
            record: &record,
        });
        let answer = outcome.answer();
        if let Some(error) = answer.fatal_error() {
            return Err(error.clone());
        }
        resolution.next_step = answer.next_step();
        resolution.warnings.extend(answer.warnings().iter().cloned());
        if resolution.error.is_none() {
            if answer.action() == BridgeResumeAction::Complete {
                resolution.step_result = BridgeStepResult::Completed;
            }
            if let Some(error) = answer.manual_intervention_error() {
                resolution.error = Some(error.clone());
            }
        }
    }

    let mut parts = parts_from_record(
        command,
        &record,
        resolution.step_result,
        resolution.submitted,
        now,
    );
    parts.message_id = resolution.message_id;
    parts.transfer_status = resolution.report_status;
    parts.source_tx = resolution.source_tx;
    parts.destination_tx = resolution.destination_tx;
    parts.attestation = resolution.attestation;
    parts.next_step = Some(resolution.next_step);
    parts.error = resolution.error;
    parts.warnings = resolution.warnings;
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
) -> SourceEvidenceState {
    match tx.kind() {
        BridgeTransactionKind::EvmHash(hash)
            if matches!(
                destination,
                BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne
            ) =>
        {
            let Ok((task, _)) = read_receipt_task(deps, destination) else {
                return SourceEvidenceState::Unknown;
            };
            let outcome = task.run(hash);
            match outcome.result {
                Some(receipt) if receipt.status() == uniclaviger_evm::ReceiptStatus::Success => {
                    SourceEvidenceState::Confirmed
                }
                Some(_) => SourceEvidenceState::Failed,
                None => match outcome.error {
                    Some(uniclaviger_evm::EvmError::ReceiptNotFound) => SourceEvidenceState::Pending,
                    Some(uniclaviger_evm::EvmError::RateLimited)
                    | Some(uniclaviger_evm::EvmError::TimedOut)
                    | Some(uniclaviger_evm::EvmError::ConnectionFailed)
                    | Some(uniclaviger_evm::EvmError::ConnectionReset)
                    | Some(uniclaviger_evm::EvmError::ServerError) => SourceEvidenceState::Pending,
                    _ => SourceEvidenceState::Unknown,
                },
            }
        }
        BridgeTransactionKind::SolanaSignature(signature)
            if destination == BridgeChain::SolanaMainnetBeta =>
        {
            let Ok(config) = solana_tx_config(deps) else {
                return SourceEvidenceState::Unknown;
            };
            let task = TxSubmitTask::new(deps.solana_transport, &config);
            match task
                .get_signature_statuses(&[*signature])
                .result
                .and_then(|statuses: SignatureStatuses| statuses.statuses.into_iter().next())
            {
                Some(SignatureStatus::Confirmed { .. } | SignatureStatus::Finalized { .. }) => {
                    SourceEvidenceState::Confirmed
                }
                Some(SignatureStatus::Failed { .. }) => SourceEvidenceState::Failed,
                Some(SignatureStatus::Processed { .. } | SignatureStatus::NotFound) => {
                    SourceEvidenceState::Pending
                }
                _ => SourceEvidenceState::Unknown,
            }
        }
        _ => SourceEvidenceState::Unknown,
    }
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
            read_status_report(BridgeCommand::Status, deps, lookup, *message_id, now)
        }
        BridgeCommandInput::Resume { lookup, message_id } => {
            read_status_report(BridgeCommand::Resume, deps, lookup, *message_id, now)
        }
        BridgeCommandInput::Reattest { lookup, message_id } => {
            read_status_report(BridgeCommand::Reattest, deps, lookup, *message_id, now)
        }
        _ => Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Resolve,
            false,
            "write commands are routed to the bridge write orchestrator",
        )),
    }
}
