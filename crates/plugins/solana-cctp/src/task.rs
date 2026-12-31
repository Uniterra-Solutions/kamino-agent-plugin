//! Solana CCTP V2 task machine and public boundary types.
//!
//! The plugin validates frozen Solana mainnet-beta profile identities, SPL
//! native USDC mint/ATA snapshots, CCTP V2 message/event layouts, explicit fee
//! and rent facts, plans only CCTP V2 burn/receive instructions, encodes
//! canonical legacy Solana messages, verifies local Ed25519 signatures over
//! those exact frozen bytes and delivers the chain-neutral
//! `FrozenSignedBytes` envelope. It never signs, broadcasts, creates an ATA,
//! pays for another account or calls the network.

use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use uniclaviger_data::bridge::{
    BridgeChain, BridgeError, BridgeErrorCode, BridgeMode, BridgeRoute, BridgeStage, CctpDomain,
    EvmAddress, Fact, FrozenSignedBytes, NativeFee, SolanaRentEstimate, SolanaUsdcRecipient,
    UsdcAmount, UsdcFee,
};
use uniclaviger_data::shapes::{Slot, WalletAddress};
use uniclaviger_data::write::{MessageDigest, SignatureBytes, UnsignedMessage};
use uniclaviger_kernel::machine;

use crate::ata;
use crate::event;
use crate::fee::{self, FeeAssessmentInternal};
use crate::instruction::{self, DepositForBurnPlan, InstructionData, ReceiveMessagePlan};
use crate::message::{self, ParsedMessage};
use crate::program::{self, bridge_error};

machine! {
    /// One Solana CCTP planning/compile/verification round. The machine has
    /// no waiting, retry, network or signing state.
    pub solana_cctp_flow {
        initial: Accepted;
        states { Accepted, Validating, Planning, Compiling, Verifying, Delivering, Finalizing }
        terminal { Planned, Compiled, Verified, Delivered, Rejected }
        events {
            Begin,
            ValidateOk, ValidateFail,
            PlanOk, PlanFinal, PlanFail,
            CompileOk, CompileFinal, CompileFail,
            VerifyOk, VerifyFinal, VerifyFail,
            DeliverOk, DeliverFail,
            ReachPlanned, ReachCompiled, ReachVerified, ReachDelivered, ReachRejected
        }
        open {}
        transitions {
            Accepted {
                Begin => Validating,
            }
            Validating {
                ValidateOk => Planning,
                ValidateFail => Finalizing,
            }
            Planning {
                PlanOk => Compiling,
                PlanFinal => Finalizing,
                PlanFail => Finalizing,
            }
            Compiling {
                CompileOk => Verifying,
                CompileFinal => Finalizing,
                CompileFail => Finalizing,
            }
            Verifying {
                VerifyOk => Delivering,
                VerifyFinal => Finalizing,
                VerifyFail => Finalizing,
            }
            Delivering {
                DeliverOk => Finalizing,
                DeliverFail => Finalizing,
            }
            Finalizing {
                ReachPlanned => Planned,
                ReachCompiled => Compiled,
                ReachVerified => Verified,
                ReachDelivered => Delivered,
                ReachRejected => Rejected,
            }
        }
        reject {
            Accepted {
                ValidateOk, ValidateFail, PlanOk, PlanFinal, PlanFail,
                CompileOk, CompileFinal, CompileFail, VerifyOk, VerifyFinal,
                VerifyFail, DeliverOk, DeliverFail, ReachPlanned, ReachCompiled,
                ReachVerified, ReachDelivered, ReachRejected
            }
            Validating {
                Begin, PlanOk, PlanFinal, PlanFail, CompileOk, CompileFinal,
                CompileFail, VerifyOk, VerifyFinal, VerifyFail, DeliverOk,
                DeliverFail, ReachPlanned, ReachCompiled, ReachVerified,
                ReachDelivered, ReachRejected
            }
            Planning {
                Begin, ValidateOk, ValidateFail, CompileOk, CompileFinal,
                CompileFail, VerifyOk, VerifyFinal, VerifyFail, DeliverOk,
                DeliverFail, ReachPlanned, ReachCompiled, ReachVerified,
                ReachDelivered, ReachRejected
            }
            Compiling {
                Begin, ValidateOk, ValidateFail, PlanOk, PlanFinal, PlanFail,
                VerifyOk, VerifyFinal, VerifyFail, DeliverOk, DeliverFail,
                ReachPlanned, ReachCompiled, ReachVerified, ReachDelivered,
                ReachRejected
            }
            Verifying {
                Begin, ValidateOk, ValidateFail, PlanOk, PlanFinal, PlanFail,
                CompileOk, CompileFinal, CompileFail, DeliverOk, DeliverFail,
                ReachPlanned, ReachCompiled, ReachVerified, ReachDelivered,
                ReachRejected
            }
            Delivering {
                Begin, ValidateOk, ValidateFail, PlanOk, PlanFinal, PlanFail,
                CompileOk, CompileFinal, CompileFail, VerifyOk, VerifyFinal,
                VerifyFail, ReachPlanned, ReachCompiled, ReachVerified,
                ReachDelivered, ReachRejected
            }
            Finalizing {
                Begin, ValidateOk, ValidateFail, PlanOk, PlanFinal, PlanFail,
                CompileOk, CompileFinal, CompileFail, VerifyOk, VerifyFinal,
                VerifyFail, DeliverOk, DeliverFail
            }
        }
    }
}

machine! {
    /// ResolveRecipient operation: derive the canonical native-USDC ATA address
    /// or validate observed native-USDC mint/token account snapshots into a
    /// checked recipient. A missing or non-canonical ATA, wrong owner/mint,
    /// wrong mint account or frozen token account is refused without creating
    /// or funding any account. Every other cell is an explicit reject returning
    /// `None` with no self-loop.
    pub resolve_recipient_flow {
        initial: Requested;
        states { Requested, Resolving, Finalizing }
        terminal { Address, Recipient, Rejected }
        events { Begin, Derived, Observed, Failed, ReachAddress, ReachRecipient, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Resolving }
            Resolving {
                Derived => Finalizing,
                Observed => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachAddress => Address,
                ReachRecipient => Recipient,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Derived, Observed, Failed, ReachAddress, ReachRecipient, ReachRejected }
            Resolving { Begin, ReachAddress, ReachRecipient, ReachRejected }
            Finalizing { Begin, Derived, Observed, Failed }
        }
    }
}

machine! {
    /// ExtractSent operation: decode one observed source `MessageSent` event
    /// account, locate source event account addresses in one observed Solana
    /// transaction using the fixed CCTP program identity and event account
    /// position, or reject malformed event-account data. Every other cell is
    /// an explicit reject returning `None` with no self-loop.
    pub extract_sent_flow {
        initial: Requested;
        states { Requested, Inspecting, Finalizing }
        terminal { Extracted, Located, Rejected }
        events { Begin, Found, FoundAccounts, Failed, ReachExtracted, ReachLocated, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Inspecting }
            Inspecting {
                Found => Finalizing,
                FoundAccounts => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachExtracted => Extracted,
                ReachLocated => Located,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Found, FoundAccounts, Failed, ReachExtracted, ReachLocated, ReachRejected }
            Inspecting { Begin, ReachExtracted, ReachLocated, ReachRejected }
            Finalizing { Begin, Found, FoundAccounts, Failed }
        }
    }
}

machine! {
    /// ExtractReceived operation: decode one observed destination
    /// `MessageReceived` event-CPI payload. Malformed or non-canonical payloads
    /// keep their original bridge error refusal. Every other cell is an
    /// explicit reject returning `None` with no self-loop.
    pub extract_received_flow {
        initial: Requested;
        states { Requested, Inspecting, Finalizing }
        terminal { Extracted, Rejected }
        events { Begin, Found, Failed, ReachExtracted, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Inspecting }
            Inspecting {
                Found => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachExtracted => Extracted,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Found, Failed, ReachExtracted, ReachRejected }
            Inspecting { Begin, ReachExtracted, ReachRejected }
            Finalizing { Begin, Found, Failed }
        }
    }
}

machine! {
    /// CheckEventAccount operation: present the read-only status of one
    /// observed source `MessageSent` event account. It reports the original
    /// rent payer for manual disposal guidance only and never builds a reclaim
    /// instruction. Every other cell is an explicit reject returning `None`
    /// with no self-loop.
    pub check_event_account_flow {
        initial: Requested;
        states { Requested, Checking, Finalizing }
        terminal { Checked }
        events { Begin, CheckDone, ReachChecked }
        open {}
        transitions {
            Requested { Begin => Checking }
            Checking { CheckDone => Finalizing }
            Finalizing { ReachChecked => Checked }
        }
        reject {
            Requested { CheckDone, ReachChecked }
            Checking { Begin, ReachChecked }
            Finalizing { Begin, CheckDone }
        }
    }
}

machine! {
    /// MatchEventTemplate operation: compare a canonical attested CCTP message
    /// with a Solana `MessageSent` event-account template, relaxing only the
    /// placeholder zero nonce and finalityThresholdExecuted bytes. Every other
    /// cell is an explicit reject returning `None` with no self-loop.
    pub match_event_template_flow {
        initial: Requested;
        states { Requested, Comparing, Finalizing }
        terminal { Matched, Mismatch }
        events { Begin, ComparedMatch, ComparedMismatch, ReachMatched, ReachMismatch }
        open {}
        transitions {
            Requested { Begin => Comparing }
            Comparing {
                ComparedMatch => Finalizing,
                ComparedMismatch => Finalizing,
            }
            Finalizing {
                ReachMatched => Matched,
                ReachMismatch => Mismatch,
            }
        }
        reject {
            Requested { ComparedMatch, ComparedMismatch, ReachMatched, ReachMismatch }
            Comparing { Begin, ReachMatched, ReachMismatch }
            Finalizing { Begin, ComparedMatch, ComparedMismatch }
        }
    }
}

machine! {
    /// PlanBurn operation: validate the burn request, resolve the observed
    /// native-USDC recipient account, check explicit fee/rent facts and plan
    /// one CCTP V2 deposit_for_burn instruction. Every other cell is an
    /// explicit reject returning None with no self-loop.
    pub plan_burn_flow {
        initial: Requested;
        states { Requested, Planning, Finalizing }
        terminal { Planned, Rejected }
        events { Begin, Valid, Failed, ReachPlanned, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Planning }
            Planning {
                Valid => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachPlanned => Planned,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Valid, Failed, ReachPlanned, ReachRejected }
            Planning { Begin, ReachPlanned, ReachRejected }
            Finalizing { Begin, Valid, Failed }
        }
    }
}

machine! {
    /// PlanReceive operation: validate the incoming CCTP message and
    /// attestation, resolve the observed recipient account, check explicit
    /// fee/rent facts and plan one CCTP V2 receive_message instruction. Every
    /// other cell is an explicit reject returning None with no self-loop.
    pub plan_receive_flow {
        initial: Requested;
        states { Requested, Planning, Finalizing }
        terminal { Planned, Rejected }
        events { Begin, Valid, Failed, ReachPlanned, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Planning }
            Planning {
                Valid => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachPlanned => Planned,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Valid, Failed, ReachPlanned, ReachRejected }
            Planning { Begin, ReachPlanned, ReachRejected }
            Finalizing { Begin, Valid, Failed }
        }
    }
}

machine! {
    /// Compile operation: compile one planned CCTP burn or receive instruction
    /// into a canonical legacy Solana message, digest and required signer set.
    /// Every other cell is an explicit reject returning None with no self-loop.
    pub compile_flow {
        initial: Requested;
        states { Requested, Compiling, Finalizing }
        terminal { Compiled, Rejected }
        events { Begin, Encoded, Failed, ReachCompiled, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Compiling }
            Compiling {
                Encoded => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachCompiled => Compiled,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Encoded, Failed, ReachCompiled, ReachRejected }
            Compiling { Begin, ReachCompiled, ReachRejected }
            Finalizing { Begin, Encoded, Failed }
        }
    }
}

machine! {
    /// AssembleBurn operation: bind the two required burn signers, the burn
    /// message layout, the frozen digest and local Ed25519 signatures into the
    /// complete frozen signed bytes envelope. Every other cell is an explicit
    /// reject returning None with no self-loop.
    pub assemble_burn_flow {
        initial: Requested;
        states { Requested, Assembling, Finalizing }
        terminal { Frozen, Rejected }
        events { Begin, Assembled, Failed, ReachFrozen, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Assembling }
            Assembling {
                Assembled => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachFrozen => Frozen,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Assembled, Failed, ReachFrozen, ReachRejected }
            Assembling { Begin, ReachFrozen, ReachRejected }
            Finalizing { Begin, Assembled, Failed }
        }
    }
}

machine! {
    /// AssembleReceive operation: bind the receive signer set, frozen digest
    /// and local Ed25519 signatures into the complete frozen signed bytes
    /// envelope. Every other cell is an explicit reject returning None with no
    /// self-loop.
    pub assemble_receive_flow {
        initial: Requested;
        states { Requested, Assembling, Finalizing }
        terminal { Frozen, Rejected }
        events { Begin, Assembled, Failed, ReachFrozen, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Assembling }
            Assembling {
                Assembled => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachFrozen => Frozen,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Assembled, Failed, ReachFrozen, ReachRejected }
            Assembling { Begin, ReachFrozen, ReachRejected }
            Finalizing { Begin, Assembled, Failed }
        }
    }
}

machine! {
    /// AssessFees operation: resolve the positive account size used for a
    /// Solana fee/rent check, convert an observed rent lamports fact into the
    /// checked rent estimate without filling unknown values with zero, or
    /// assess explicit network fee, rent and payer balance facts into typed
    /// costs and a blocking error. Every other cell is an explicit reject
    /// returning None with no self-loop.
    pub assess_fees_flow {
        initial: Requested;
        states { Requested, Assessing, Finalizing }
        terminal { AccountBytes, Rent, Costs }
        events {
            Begin, AccountResolved, RentResolved, CostsResolved,
            ReachAccountBytes, ReachRent, ReachCosts
        }
        open {}
        transitions {
            Requested { Begin => Assessing }
            Assessing {
                AccountResolved => Finalizing,
                RentResolved => Finalizing,
                CostsResolved => Finalizing,
            }
            Finalizing {
                ReachAccountBytes => AccountBytes,
                ReachRent => Rent,
                ReachCosts => Costs,
            }
        }
        reject {
            Requested {
                AccountResolved, RentResolved, CostsResolved,
                ReachAccountBytes, ReachRent, ReachCosts
            }
            Assessing { Begin, ReachAccountBytes, ReachRent, ReachCosts }
            Finalizing { Begin, AccountResolved, RentResolved, CostsResolved }
        }
    }
}

machine! {
    /// ParseMessage operation: parse the exact outer CCTP V2 message and its
    /// native-USDC burn body, preserving the original version, length and
    /// field malformed refusals. Every other cell is an explicit reject
    /// returning None with no self-loop.
    pub parse_message_flow {
        initial: Requested;
        states { Requested, Parsing, Finalizing }
        terminal { Message, Rejected }
        events { Begin, Parsed, Failed, ReachMessage, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Parsing }
            Parsing {
                Parsed => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachMessage => Message,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Parsed, Failed, ReachMessage, ReachRejected }
            Parsing { Begin, ReachMessage, ReachRejected }
            Finalizing { Begin, Parsed, Failed }
        }
    }
}

machine! {
    /// VerifySignature operation: parse the legacy Solana message, require the
    /// expected identity to be one of its required signers and strictly verify
    /// one Ed25519 signature over the exact message bytes. Every other cell is
    /// an explicit reject returning None with no self-loop.
    pub verify_signature_flow {
        initial: Requested;
        states { Requested, Verifying, Finalizing }
        terminal { Verified, Rejected }
        events { Begin, Valid, Failed, ReachVerified, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Verifying }
            Verifying {
                Valid => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachVerified => Verified,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Valid, Failed, ReachVerified, ReachRejected }
            Verifying { Begin, ReachVerified, ReachRejected }
            Finalizing { Begin, Valid, Failed }
        }
    }
}

machine! {
    /// VerifyFrozen operation: re-decode a chain-neutral frozen signed bytes
    /// envelope, check the Solana mainnet-beta chain, embedded message digest,
    /// required signer set and every strict Ed25519 signature. Every other cell
    /// is an explicit reject returning None with no self-loop.
    pub verify_frozen_flow {
        initial: Requested;
        states { Requested, Verifying, Finalizing }
        terminal { Verified, Rejected }
        events { Begin, Valid, Failed, ReachVerified, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Verifying }
            Verifying {
                Valid => Finalizing,
                Failed => Finalizing,
            }
            Finalizing {
                ReachVerified => Verified,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { Valid, Failed, ReachVerified, ReachRejected }
            Verifying { Begin, ReachVerified, ReachRejected }
            Finalizing { Begin, Valid, Failed }
        }
    }
}

/// Solana fee/rent account purpose. `BurnEvent` derives the MessageSent
/// event-account size from the burn message layout, `UsedNonce` is the
/// destination used-nonce account, `RecipientAta` is the SPL token account
/// rent quote size and `Explicit` carries an already-declared byte count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolanaFeeAccount {
    BurnEvent {
        amount: UsdcAmount,
        fee_bound: UsdcFee,
    },
    UsedNonce,
    RecipientAta,
    Explicit(u64),
}

/// Declared input for the AssessFees operation.
#[derive(Debug, Clone, Copy)]
pub enum AssessFeesInput<'a> {
    AccountBytes {
        account: SolanaFeeAccount,
    },
    Rent {
        account: SolanaFeeAccount,
        rent_lamports: &'a Fact<u64>,
    },
    Assess {
        account: SolanaFeeAccount,
        quote: &'a SolanaFeeQuote,
    },
}

/// AssessFees answer: the resolved rent-exempt account size, the checked rent
/// fact with explicit unknown reasons, or the complete fee/rent costs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssessFeesOutcome {
    AccountBytes(u64),
    Rent(Fact<SolanaRentEstimate>),
    Costs(SolanaFeeAssessment),
}

impl AssessFeesOutcome {
    pub fn terminal_state(&self) -> assess_fees_flow::State {
        match self {
            Self::AccountBytes(_) => assess_fees_flow::State::AccountBytes,
            Self::Rent(_) => assess_fees_flow::State::Rent,
            Self::Costs(_) => assess_fees_flow::State::Costs,
        }
    }
}

/// The single public AssessFees operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AssessFeesTask;

impl AssessFeesTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: AssessFeesInput<'_>) -> AssessFeesOutcome {
        let mut state = assess_fees_flow::State::Requested
            .step(assess_fees_flow::Event::Begin)
            .expect("assess_fees_flow accepts Begin from Requested");
        match input {
            AssessFeesInput::AccountBytes { account } => {
                let bytes = fee::account_bytes(&account);
                state = state
                    .step(assess_fees_flow::Event::AccountResolved)
                    .expect("assess_fees_flow declares resolved account bytes");
                let terminal = state
                    .step(assess_fees_flow::Event::ReachAccountBytes)
                    .expect("assess_fees_flow reaches AccountBytes");
                debug_assert_eq!(terminal, assess_fees_flow::State::AccountBytes);
                AssessFeesOutcome::AccountBytes(bytes)
            }
            AssessFeesInput::Rent {
                account,
                rent_lamports,
            } => {
                let bytes = fee::account_bytes(&account);
                let fact = fee::rent_fact(bytes, rent_lamports);
                state = state
                    .step(assess_fees_flow::Event::RentResolved)
                    .expect("assess_fees_flow declares resolved rent");
                let terminal = state
                    .step(assess_fees_flow::Event::ReachRent)
                    .expect("assess_fees_flow reaches Rent");
                debug_assert_eq!(terminal, assess_fees_flow::State::Rent);
                AssessFeesOutcome::Rent(fact)
            }
            AssessFeesInput::Assess { account, quote } => {
                let account_bytes = fee::account_bytes(&account);
                let assessment = map_fee_assessment(
                    account_bytes,
                    fee::assess_fee_quote(
                        account_bytes,
                        &quote.network_fee_lamports,
                        &quote.rent_lamports,
                        &quote.available_lamports,
                        fee::stage_for(&account),
                    ),
                );
                state = state
                    .step(assess_fees_flow::Event::CostsResolved)
                    .expect("assess_fees_flow declares resolved costs");
                let terminal = state
                    .step(assess_fees_flow::Event::ReachCosts)
                    .expect("assess_fees_flow reaches Costs");
                debug_assert_eq!(terminal, assess_fees_flow::State::Costs);
                AssessFeesOutcome::Costs(assessment)
            }
        }
    }
}

/// Declared input for the ExtractSent operation.
#[derive(Debug, Clone, Copy)]
pub enum ExtractSentInput<'a> {
    Account {
        account: &'a ObservedSolanaAccount,
    },
    Transaction {
        transaction: &'a ObservedSolanaTransaction,
    },
}

/// ExtractSent answer: the decoded source event, the source event-account
/// addresses located in an observed transaction, or the original refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractSentOutcome {
    Event(MessageSentEvent),
    EventAccounts(Vec<WalletAddress>),
    Rejected(BridgeError),
}

impl ExtractSentOutcome {
    pub fn terminal_state(&self) -> extract_sent_flow::State {
        match self {
            Self::Event(_) => extract_sent_flow::State::Extracted,
            Self::EventAccounts(_) => extract_sent_flow::State::Located,
            Self::Rejected(_) => extract_sent_flow::State::Rejected,
        }
    }
}

/// The single public ExtractSent operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExtractSentTask;

impl ExtractSentTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ExtractSentInput<'_>) -> ExtractSentOutcome {
        let mut state = extract_sent_flow::State::Requested
            .step(extract_sent_flow::Event::Begin)
            .expect("extract_sent_flow accepts Begin from Requested");
        match input {
            ExtractSentInput::Account { account } => match extract_sent_account(account) {
                Ok(parsed) => {
                    state = state
                        .step(extract_sent_flow::Event::Found)
                        .expect("extract_sent_flow declares extracted event");
                    let terminal = state
                        .step(extract_sent_flow::Event::ReachExtracted)
                        .expect("extract_sent_flow reaches Extracted");
                    debug_assert_eq!(terminal, extract_sent_flow::State::Extracted);
                    ExtractSentOutcome::Event(MessageSentEvent {
                        rent_payer: WalletAddress::from_bytes(parsed.rent_payer),
                        created_at: parsed.created_at,
                        message: parsed.message,
                        parsed: extracted(parsed.parsed),
                    })
                }
                Err(error) => {
                    state = state
                        .step(extract_sent_flow::Event::Failed)
                        .expect("extract_sent_flow declares refused event");
                    let terminal = state
                        .step(extract_sent_flow::Event::ReachRejected)
                        .expect("extract_sent_flow reaches Rejected");
                    debug_assert_eq!(terminal, extract_sent_flow::State::Rejected);
                    ExtractSentOutcome::Rejected(error)
                }
            },
            ExtractSentInput::Transaction { transaction } => {
                let accounts = locate_sent_event_accounts(transaction);
                state = state
                    .step(extract_sent_flow::Event::FoundAccounts)
                    .expect("extract_sent_flow declares located event accounts");
                let terminal = state
                    .step(extract_sent_flow::Event::ReachLocated)
                    .expect("extract_sent_flow reaches Located");
                debug_assert_eq!(terminal, extract_sent_flow::State::Located);
                ExtractSentOutcome::EventAccounts(accounts)
            }
        }
    }
}

/// Declared input for the ExtractReceived operation.
#[derive(Debug, Clone, Copy)]
pub struct ExtractReceivedInput<'a> {
    pub event_data: &'a [u8],
}

/// ExtractReceived answer: the decoded destination event or its refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractReceivedOutcome {
    Event(MessageReceivedEvent),
    Rejected(BridgeError),
}

impl ExtractReceivedOutcome {
    pub fn terminal_state(&self) -> extract_received_flow::State {
        match self {
            Self::Event(_) => extract_received_flow::State::Extracted,
            Self::Rejected(_) => extract_received_flow::State::Rejected,
        }
    }
}

/// The single public ExtractReceived operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExtractReceivedTask;

impl ExtractReceivedTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ExtractReceivedInput<'_>) -> ExtractReceivedOutcome {
        let mut state = extract_received_flow::State::Requested
            .step(extract_received_flow::Event::Begin)
            .expect("extract_received_flow accepts Begin from Requested");
        match event::parse_message_received_event(input.event_data) {
            Ok(parsed) => {
                state = state
                    .step(extract_received_flow::Event::Found)
                    .expect("extract_received_flow declares extracted event");
                let terminal = state
                    .step(extract_received_flow::Event::ReachExtracted)
                    .expect("extract_received_flow reaches Extracted");
                debug_assert_eq!(terminal, extract_received_flow::State::Extracted);
                ExtractReceivedOutcome::Event(MessageReceivedEvent {
                    caller: WalletAddress::from_bytes(parsed.caller),
                    source_domain: parsed.source_domain,
                    nonce: parsed.nonce,
                    sender: parsed.sender,
                    finality_threshold_executed: parsed.finality_threshold_executed,
                    message_body: parsed.message_body,
                })
            }
            Err(error) => {
                state = state
                    .step(extract_received_flow::Event::Failed)
                    .expect("extract_received_flow declares refused event");
                let terminal = state
                    .step(extract_received_flow::Event::ReachRejected)
                    .expect("extract_received_flow reaches Rejected");
                debug_assert_eq!(terminal, extract_received_flow::State::Rejected);
                ExtractReceivedOutcome::Rejected(error)
            }
        }
    }
}

/// Declared input for the CheckEventAccount operation.
#[derive(Debug, Clone, Copy)]
pub struct CheckEventAccountInput<'a> {
    pub account: &'a ObservedSolanaAccount,
}

/// CheckEventAccount answer: the read-only event-account status presentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckEventAccountOutcome {
    Status(EventAccountStatus),
}

impl CheckEventAccountOutcome {
    pub fn terminal_state(&self) -> check_event_account_flow::State {
        match self {
            Self::Status(_) => check_event_account_flow::State::Checked,
        }
    }
}

/// The single public CheckEventAccount operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CheckEventAccountTask;

impl CheckEventAccountTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: CheckEventAccountInput<'_>) -> CheckEventAccountOutcome {
        let mut state = check_event_account_flow::State::Requested
            .step(check_event_account_flow::Event::Begin)
            .expect("check_event_account_flow accepts Begin from Requested");
        let status = check_event_account_status(input.account);
        state = state
            .step(check_event_account_flow::Event::CheckDone)
            .expect("check_event_account_flow declares checked account");
        let terminal = state
            .step(check_event_account_flow::Event::ReachChecked)
            .expect("check_event_account_flow reaches Checked");
        debug_assert_eq!(terminal, check_event_account_flow::State::Checked);
        CheckEventAccountOutcome::Status(status)
    }
}

/// Declared input for the MatchEventTemplate operation.
#[derive(Debug, Clone, Copy)]
pub struct MatchEventTemplateInput<'a> {
    pub canonical: &'a [u8],
    pub event: &'a [u8],
}

/// MatchEventTemplate answer: whether the canonical attested message matches
/// the Solana event-account template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchEventTemplateOutcome {
    Matched,
    Mismatch,
}

impl MatchEventTemplateOutcome {
    pub fn terminal_state(&self) -> match_event_template_flow::State {
        match self {
            Self::Matched => match_event_template_flow::State::Matched,
            Self::Mismatch => match_event_template_flow::State::Mismatch,
        }
    }
}

/// The single public MatchEventTemplate operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MatchEventTemplateTask;

impl MatchEventTemplateTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: MatchEventTemplateInput<'_>) -> MatchEventTemplateOutcome {
        let mut state = match_event_template_flow::State::Requested
            .step(match_event_template_flow::Event::Begin)
            .expect("match_event_template_flow accepts Begin from Requested");
        if event::message_matches_template(input.canonical, input.event) {
            state = state
                .step(match_event_template_flow::Event::ComparedMatch)
                .expect("match_event_template_flow declares matched template");
            let terminal = state
                .step(match_event_template_flow::Event::ReachMatched)
                .expect("match_event_template_flow reaches Matched");
            debug_assert_eq!(terminal, match_event_template_flow::State::Matched);
            MatchEventTemplateOutcome::Matched
        } else {
            state = state
                .step(match_event_template_flow::Event::ComparedMismatch)
                .expect("match_event_template_flow declares mismatched template");
            let terminal = state
                .step(match_event_template_flow::Event::ReachMismatch)
                .expect("match_event_template_flow reaches Mismatch");
            debug_assert_eq!(terminal, match_event_template_flow::State::Mismatch);
            MatchEventTemplateOutcome::Mismatch
        }
    }
}

/// Declared input for the ResolveRecipient operation. `Address` derives the
/// canonical native-USDC mint and associated token account address for one
/// owner; `Observed` validates observed account snapshots, optionally against
/// a declared expected owner.
#[derive(Debug, Clone, Copy)]
pub enum ResolveRecipientInput<'a> {
    Address {
        owner: &'a WalletAddress,
    },
    Observed {
        expected_owner: Option<&'a WalletAddress>,
        recipient_token_account: &'a ObservedSolanaAccount,
        usdc_mint_account: Option<&'a ObservedSolanaAccount>,
    },
}

/// ResolveRecipient answer: the canonical address facts, a checked recipient,
/// or the original bridge error refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveRecipientOutcome {
    Address {
        owner: WalletAddress,
        usdc_mint: WalletAddress,
        ata: WalletAddress,
    },
    Recipient(SolanaUsdcRecipient),
    Rejected(BridgeError),
}

impl ResolveRecipientOutcome {
    pub fn terminal_state(&self) -> resolve_recipient_flow::State {
        match self {
            Self::Address { .. } => resolve_recipient_flow::State::Address,
            Self::Recipient(_) => resolve_recipient_flow::State::Recipient,
            Self::Rejected(_) => resolve_recipient_flow::State::Rejected,
        }
    }
}

/// The single public ResolveRecipient operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ResolveRecipientTask;

impl ResolveRecipientTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ResolveRecipientInput<'_>) -> ResolveRecipientOutcome {
        let mut state = resolve_recipient_flow::State::Requested
            .step(resolve_recipient_flow::Event::Begin)
            .expect("resolve_recipient_flow accepts Begin from Requested");
        match input {
            ResolveRecipientInput::Address { owner } => {
                let (usdc_mint, ata) = ata::resolve_recipient_address(owner);
                state = state
                    .step(resolve_recipient_flow::Event::Derived)
                    .expect("resolve_recipient_flow declares derived address");
                let terminal = state
                    .step(resolve_recipient_flow::Event::ReachAddress)
                    .expect("resolve_recipient_flow reaches Address");
                debug_assert_eq!(terminal, resolve_recipient_flow::State::Address);
                ResolveRecipientOutcome::Address {
                    owner: owner.clone(),
                    usdc_mint,
                    ata,
                }
            }
            ResolveRecipientInput::Observed {
                expected_owner,
                recipient_token_account,
                usdc_mint_account,
            } => match ata::resolve_observed_recipient(
                expected_owner,
                recipient_token_account,
                usdc_mint_account,
            ) {
                Ok(recipient) => {
                    state = state
                        .step(resolve_recipient_flow::Event::Observed)
                        .expect("resolve_recipient_flow declares observed recipient");
                    let terminal = state
                        .step(resolve_recipient_flow::Event::ReachRecipient)
                        .expect("resolve_recipient_flow reaches Recipient");
                    debug_assert_eq!(terminal, resolve_recipient_flow::State::Recipient);
                    ResolveRecipientOutcome::Recipient(recipient)
                }
                Err(error) => {
                    state = state
                        .step(resolve_recipient_flow::Event::Failed)
                        .expect("resolve_recipient_flow declares refused recipient");
                    let terminal = state
                        .step(resolve_recipient_flow::Event::ReachRejected)
                        .expect("resolve_recipient_flow reaches Rejected");
                    debug_assert_eq!(terminal, resolve_recipient_flow::State::Rejected);
                    ResolveRecipientOutcome::Rejected(error)
                }
            },
        }
    }
}

const ATTESTATION_SIGNATURE_LEN: usize = 65;

/// One observed Solana account snapshot supplied by the Host RPC adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedSolanaAccount {
    pub address: WalletAddress,
    pub owner_program: Option<WalletAddress>,
    pub exists: bool,
    pub data: Option<Vec<u8>>,
}

/// One instruction position observed in a Solana transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedSolanaInstruction {
    pub program_id_index: u64,
    pub accounts: Vec<Option<u64>>,
}

/// One Solana transaction observation supplied by the Host RPC adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedSolanaTransaction {
    pub account_keys: Vec<String>,
    pub instructions: Vec<ObservedSolanaInstruction>,
}

/// Explicit Solana fee, rent and payer-balance facts. Unknown values keep their
/// reason; no field is defaulted to zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolanaFeeQuote {
    pub network_fee_lamports: Fact<u64>,
    pub rent_lamports: Fact<u64>,
    pub available_lamports: Fact<u64>,
}

/// Explicit fee/rent assessment with typed facts and a blocking error when the
/// step cannot proceed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SolanaFeeAssessment {
    pub account_bytes: u64,
    pub network_fee: Fact<NativeFee>,
    pub rent: Fact<SolanaRentEstimate>,
    pub total_lamports: Fact<u64>,
    pub sufficient: bool,
    pub error: Option<BridgeError>,
}

/// One account meta in a planned CCTP instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpAccountMeta {
    pub address: WalletAddress,
    pub is_signer: bool,
    pub is_writable: bool,
}

/// One planned CCTP instruction view (program, account metas and data bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpInstructionView {
    pub program: WalletAddress,
    pub accounts: Vec<CctpAccountMeta>,
    pub data: Vec<u8>,
}

/// Burn planning request for a Solana source transfer to an approved EVM chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurnPlanRequest {
    pub route: BridgeRoute,
    pub owner: WalletAddress,
    pub burn_token_account: ObservedSolanaAccount,
    pub usdc_mint_account: ObservedSolanaAccount,
    pub mint_recipient: EvmAddress,
    pub destination_caller: Option<EvmAddress>,
    pub amount: UsdcAmount,
    pub mode: BridgeMode,
    pub fee_bound: UsdcFee,
    pub event_account: WalletAddress,
    pub fee_quote: SolanaFeeQuote,
}

/// Receive planning request for an approved EVM chain transfer to Solana.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivePlanRequest {
    pub message: Vec<u8>,
    pub attestation: Vec<u8>,
    pub recipient: SolanaUsdcRecipient,
    pub recipient_token_account: ObservedSolanaAccount,
    pub usdc_mint_account: ObservedSolanaAccount,
    pub payer: WalletAddress,
    pub fee_recipient: WalletAddress,
    pub current_slot: Slot,
    pub fee_quote: SolanaFeeQuote,
}

/// Planned Solana source `deposit_for_burn` instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurnPlan {
    owner: WalletAddress,
    event_account: WalletAddress,
    burn_token_account: WalletAddress,
    destination_domain: CctpDomain,
    amount: UsdcAmount,
    max_fee: UsdcFee,
    min_finality_threshold: u32,
    fee: SolanaFeeAssessment,
    instruction: InstructionData,
}

impl BurnPlan {
    pub fn owner(&self) -> &WalletAddress {
        &self.owner
    }

    pub fn event_account(&self) -> &WalletAddress {
        &self.event_account
    }

    pub fn burn_token_account(&self) -> &WalletAddress {
        &self.burn_token_account
    }

    pub fn destination_domain(&self) -> CctpDomain {
        self.destination_domain
    }

    pub fn amount(&self) -> UsdcAmount {
        self.amount
    }

    pub fn max_fee(&self) -> UsdcFee {
        self.max_fee
    }

    pub fn required_signers(&self) -> Vec<WalletAddress> {
        vec![self.owner.clone(), self.event_account.clone()]
    }

    pub fn fee(&self) -> &SolanaFeeAssessment {
        &self.fee
    }

    pub fn instruction(&self) -> CctpInstructionView {
        instruction_view(&self.instruction)
    }
}

/// Planned Solana destination `receive_message` instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivePlan {
    payer: WalletAddress,
    recipient_ata: WalletAddress,
    source_domain: CctpDomain,
    nonce: [u8; 32],
    amount_base_units: u64,
    fee: SolanaFeeAssessment,
    instruction: InstructionData,
}

impl ReceivePlan {
    pub fn payer(&self) -> &WalletAddress {
        &self.payer
    }

    pub fn recipient_ata(&self) -> &WalletAddress {
        &self.recipient_ata
    }

    pub fn source_domain(&self) -> CctpDomain {
        self.source_domain
    }

    pub fn nonce(&self) -> [u8; 32] {
        self.nonce
    }

    pub fn amount_base_units(&self) -> u64 {
        self.amount_base_units
    }

    pub fn required_signers(&self) -> Vec<WalletAddress> {
        vec![self.payer.clone()]
    }

    pub fn fee(&self) -> &SolanaFeeAssessment {
        &self.fee
    }

    pub fn instruction(&self) -> CctpInstructionView {
        instruction_view(&self.instruction)
    }
}

/// One planned CCTP instruction ready for `compile`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CctpPlan {
    Burn(BurnPlan),
    Receive(ReceivePlan),
}

impl CctpPlan {
    fn instruction_data(&self) -> (&InstructionData, WalletAddress) {
        match self {
            CctpPlan::Burn(plan) => (&plan.instruction, plan.owner.clone()),
            CctpPlan::Receive(plan) => (&plan.instruction, plan.payer.clone()),
        }
    }
}

/// One compiled canonical legacy Solana message ready for the Signer Host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledCctpTransaction {
    unsigned_message: UnsignedMessage,
    message_digest: MessageDigest,
    required_signers: Vec<WalletAddress>,
    recent_blockhash: String,
}

impl CompiledCctpTransaction {
    pub fn unsigned_message(&self) -> &UnsignedMessage {
        &self.unsigned_message
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }

    pub fn required_signers(&self) -> &[WalletAddress] {
        &self.required_signers
    }

    pub fn recent_blockhash(&self) -> &str {
        &self.recent_blockhash
    }
}

/// One signer identity plus its 64-byte Ed25519 signature over frozen message
/// bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CctpSignerSignature {
    pub signer: WalletAddress,
    pub signature: SignatureBytes,
}

/// Result of verifying a chain-neutral frozen signed bytes envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedSolanaTransaction {
    unsigned_message: UnsignedMessage,
    message_digest: MessageDigest,
    required_signers: Vec<WalletAddress>,
    signatures: Vec<CctpSignerSignature>,
}

impl VerifiedSolanaTransaction {
    pub fn unsigned_message(&self) -> &UnsignedMessage {
        &self.unsigned_message
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }

    pub fn required_signers(&self) -> &[WalletAddress] {
        &self.required_signers
    }

    pub fn signatures(&self) -> &[CctpSignerSignature] {
        &self.signatures
    }
}

/// Extracted CCTP V2 message header and native-USDC burn body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedCctpMessage {
    pub version: u32,
    pub source_domain: CctpDomain,
    pub destination_domain: CctpDomain,
    pub nonce: [u8; 32],
    pub sender: [u8; 32],
    pub recipient: [u8; 32],
    pub destination_caller: [u8; 32],
    pub min_finality_threshold: u32,
    pub finality_threshold_executed: u32,
    pub burn_message_version: u32,
    pub burn_token: [u8; 32],
    pub mint_recipient: [u8; 32],
    pub amount_base_units: u64,
    pub message_sender: [u8; 32],
    pub max_fee_base_units: u64,
    pub fee_executed_base_units: u64,
    pub expiration_block: u64,
    pub hook_data: Vec<u8>,
    pub raw: Vec<u8>,
}

/// Extracted source-chain `MessageSent` event account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageSentEvent {
    pub rent_payer: WalletAddress,
    pub created_at: i64,
    pub message: Vec<u8>,
    pub parsed: ExtractedCctpMessage,
}

/// Extracted destination-chain `MessageReceived` event-CPI payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageReceivedEvent {
    pub caller: WalletAddress,
    pub source_domain: CctpDomain,
    pub nonce: [u8; 32],
    pub sender: [u8; 32],
    pub finality_threshold_executed: u32,
    pub message_body: Vec<u8>,
}

/// Read-only status presentation for one source `MessageSent` event account.
/// It reports the original rent payer for manual disposal guidance only; P0
/// never builds or submits a reclaim action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventAccountStatus {
    pub account: WalletAddress,
    pub exists: bool,
    pub owner_matches_message_transmitter: bool,
    pub rent_payer: Option<WalletAddress>,
    pub created_at: Option<i64>,
    pub message_present: bool,
    pub reclaim_eligible: bool,
    pub reclaim_action_supported: bool,
}

/// Declared input for the PlanBurn operation.
#[derive(Debug, Clone, Copy)]
pub struct PlanBurnInput<'a> {
    pub request: &'a BurnPlanRequest,
}

/// PlanBurn answer: one planned burn instruction or the original refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanBurnOutcome {
    Planned(BurnPlan),
    Rejected(BridgeError),
}

impl PlanBurnOutcome {
    pub fn terminal_state(&self) -> plan_burn_flow::State {
        match self {
            Self::Planned(_) => plan_burn_flow::State::Planned,
            Self::Rejected(_) => plan_burn_flow::State::Rejected,
        }
    }
}

/// The single public PlanBurn operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PlanBurnTask;

impl PlanBurnTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: PlanBurnInput<'_>) -> PlanBurnOutcome {
        let mut state = plan_burn_flow::State::Requested
            .step(plan_burn_flow::Event::Begin)
            .expect("plan_burn_flow accepts Begin from Requested");
        match plan_burn_inner(input.request) {
            Ok(plan) => {
                state = state
                    .step(plan_burn_flow::Event::Valid)
                    .expect("plan_burn_flow declares valid plan");
                let terminal = state
                    .step(plan_burn_flow::Event::ReachPlanned)
                    .expect("plan_burn_flow reaches Planned");
                debug_assert_eq!(terminal, plan_burn_flow::State::Planned);
                PlanBurnOutcome::Planned(plan)
            }
            Err(error) => {
                state = state
                    .step(plan_burn_flow::Event::Failed)
                    .expect("plan_burn_flow declares refused plan");
                let terminal = state
                    .step(plan_burn_flow::Event::ReachRejected)
                    .expect("plan_burn_flow reaches Rejected");
                debug_assert_eq!(terminal, plan_burn_flow::State::Rejected);
                PlanBurnOutcome::Rejected(error)
            }
        }
    }
}

/// Declared input for the PlanReceive operation.
#[derive(Debug, Clone, Copy)]
pub struct PlanReceiveInput<'a> {
    pub request: &'a ReceivePlanRequest,
}

/// PlanReceive answer: one planned receive instruction or the original
/// refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanReceiveOutcome {
    Planned(ReceivePlan),
    Rejected(BridgeError),
}

impl PlanReceiveOutcome {
    pub fn terminal_state(&self) -> plan_receive_flow::State {
        match self {
            Self::Planned(_) => plan_receive_flow::State::Planned,
            Self::Rejected(_) => plan_receive_flow::State::Rejected,
        }
    }
}

/// The single public PlanReceive operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PlanReceiveTask;

impl PlanReceiveTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: PlanReceiveInput<'_>) -> PlanReceiveOutcome {
        let mut state = plan_receive_flow::State::Requested
            .step(plan_receive_flow::Event::Begin)
            .expect("plan_receive_flow accepts Begin from Requested");
        match plan_receive_inner(input.request) {
            Ok(plan) => {
                state = state
                    .step(plan_receive_flow::Event::Valid)
                    .expect("plan_receive_flow declares valid plan");
                let terminal = state
                    .step(plan_receive_flow::Event::ReachPlanned)
                    .expect("plan_receive_flow reaches Planned");
                debug_assert_eq!(terminal, plan_receive_flow::State::Planned);
                PlanReceiveOutcome::Planned(plan)
            }
            Err(error) => {
                state = state
                    .step(plan_receive_flow::Event::Failed)
                    .expect("plan_receive_flow declares refused plan");
                let terminal = state
                    .step(plan_receive_flow::Event::ReachRejected)
                    .expect("plan_receive_flow reaches Rejected");
                debug_assert_eq!(terminal, plan_receive_flow::State::Rejected);
                PlanReceiveOutcome::Rejected(error)
            }
        }
    }
}

/// Declared input for the Compile operation.
#[derive(Debug, Clone, Copy)]
pub struct CompileInput<'a> {
    pub plan: &'a CctpPlan,
    pub recent_blockhash: &'a str,
}

/// Compile answer: one canonical compiled legacy message or the original
/// refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompileOutcome {
    Compiled(CompiledCctpTransaction),
    Rejected(BridgeError),
}

impl CompileOutcome {
    pub fn terminal_state(&self) -> compile_flow::State {
        match self {
            Self::Compiled(_) => compile_flow::State::Compiled,
            Self::Rejected(_) => compile_flow::State::Rejected,
        }
    }
}

/// The single public Compile operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CompileTask;

impl CompileTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: CompileInput<'_>) -> CompileOutcome {
        let mut state = compile_flow::State::Requested
            .step(compile_flow::Event::Begin)
            .expect("compile_flow accepts Begin from Requested");
        match compile_plan(input.plan, input.recent_blockhash) {
            Ok(compiled) => {
                state = state
                    .step(compile_flow::Event::Encoded)
                    .expect("compile_flow declares encoded message");
                let terminal = state
                    .step(compile_flow::Event::ReachCompiled)
                    .expect("compile_flow reaches Compiled");
                debug_assert_eq!(terminal, compile_flow::State::Compiled);
                CompileOutcome::Compiled(compiled)
            }
            Err(error) => {
                state = state
                    .step(compile_flow::Event::Failed)
                    .expect("compile_flow declares refused message");
                let terminal = state
                    .step(compile_flow::Event::ReachRejected)
                    .expect("compile_flow reaches Rejected");
                debug_assert_eq!(terminal, compile_flow::State::Rejected);
                CompileOutcome::Rejected(error)
            }
        }
    }
}

/// Declared input for the AssembleBurn operation.
#[derive(Debug, Clone, Copy)]
pub struct AssembleBurnInput<'a> {
    pub unsigned_message: &'a UnsignedMessage,
    pub expected_digest: &'a MessageDigest,
    pub owner: &'a WalletAddress,
    pub event_account: &'a WalletAddress,
    pub message_account: &'a WalletAddress,
    pub signatures: &'a [CctpSignerSignature],
}

/// AssembleBurn answer: the complete frozen signed bytes envelope or the
/// original refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssembleBurnOutcome {
    Frozen(FrozenSignedBytes),
    Rejected(BridgeError),
}

impl AssembleBurnOutcome {
    pub fn terminal_state(&self) -> assemble_burn_flow::State {
        match self {
            Self::Frozen(_) => assemble_burn_flow::State::Frozen,
            Self::Rejected(_) => assemble_burn_flow::State::Rejected,
        }
    }
}

/// The single public AssembleBurn operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AssembleBurnTask;

impl AssembleBurnTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: AssembleBurnInput<'_>) -> AssembleBurnOutcome {
        let mut state = assemble_burn_flow::State::Requested
            .step(assemble_burn_flow::Event::Begin)
            .expect("assemble_burn_flow accepts Begin from Requested");
        match assemble_burn_signed_bytes(
            input.unsigned_message,
            input.expected_digest,
            input.owner,
            input.event_account,
            input.message_account,
            input.signatures,
        ) {
            Ok(envelope) => {
                state = state
                    .step(assemble_burn_flow::Event::Assembled)
                    .expect("assemble_burn_flow declares assembled envelope");
                let terminal = state
                    .step(assemble_burn_flow::Event::ReachFrozen)
                    .expect("assemble_burn_flow reaches Frozen");
                debug_assert_eq!(terminal, assemble_burn_flow::State::Frozen);
                AssembleBurnOutcome::Frozen(envelope)
            }
            Err(error) => {
                state = state
                    .step(assemble_burn_flow::Event::Failed)
                    .expect("assemble_burn_flow declares refused envelope");
                let terminal = state
                    .step(assemble_burn_flow::Event::ReachRejected)
                    .expect("assemble_burn_flow reaches Rejected");
                debug_assert_eq!(terminal, assemble_burn_flow::State::Rejected);
                AssembleBurnOutcome::Rejected(error)
            }
        }
    }
}

/// Declared input for the AssembleReceive operation.
#[derive(Debug, Clone, Copy)]
pub struct AssembleReceiveInput<'a> {
    pub unsigned_message: &'a UnsignedMessage,
    pub expected_digest: &'a MessageDigest,
    pub signatures: &'a [CctpSignerSignature],
}

/// AssembleReceive answer: the complete frozen signed bytes envelope or the
/// original refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssembleReceiveOutcome {
    Frozen(FrozenSignedBytes),
    Rejected(BridgeError),
}

impl AssembleReceiveOutcome {
    pub fn terminal_state(&self) -> assemble_receive_flow::State {
        match self {
            Self::Frozen(_) => assemble_receive_flow::State::Frozen,
            Self::Rejected(_) => assemble_receive_flow::State::Rejected,
        }
    }
}

/// The single public AssembleReceive operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AssembleReceiveTask;

impl AssembleReceiveTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: AssembleReceiveInput<'_>) -> AssembleReceiveOutcome {
        let mut state = assemble_receive_flow::State::Requested
            .step(assemble_receive_flow::Event::Begin)
            .expect("assemble_receive_flow accepts Begin from Requested");
        match assemble_receive_signed_bytes(
            input.unsigned_message,
            input.expected_digest,
            input.signatures,
        ) {
            Ok(envelope) => {
                state = state
                    .step(assemble_receive_flow::Event::Assembled)
                    .expect("assemble_receive_flow declares assembled envelope");
                let terminal = state
                    .step(assemble_receive_flow::Event::ReachFrozen)
                    .expect("assemble_receive_flow reaches Frozen");
                debug_assert_eq!(terminal, assemble_receive_flow::State::Frozen);
                AssembleReceiveOutcome::Frozen(envelope)
            }
            Err(error) => {
                state = state
                    .step(assemble_receive_flow::Event::Failed)
                    .expect("assemble_receive_flow declares refused envelope");
                let terminal = state
                    .step(assemble_receive_flow::Event::ReachRejected)
                    .expect("assemble_receive_flow reaches Rejected");
                debug_assert_eq!(terminal, assemble_receive_flow::State::Rejected);
                AssembleReceiveOutcome::Rejected(error)
            }
        }
    }
}

/// Declared input for the ParseMessage operation.
#[derive(Debug, Clone, Copy)]
pub struct ParseMessageInput<'a> {
    pub message: &'a [u8],
}

/// ParseMessage answer: the extracted message header/burn body or the
/// original bridge error refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseMessageOutcome {
    Message(ExtractedCctpMessage),
    Rejected(BridgeError),
}

impl ParseMessageOutcome {
    pub fn terminal_state(&self) -> parse_message_flow::State {
        match self {
            Self::Message(_) => parse_message_flow::State::Message,
            Self::Rejected(_) => parse_message_flow::State::Rejected,
        }
    }
}

/// The single public ParseMessage operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ParseMessageTask;

impl ParseMessageTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ParseMessageInput<'_>) -> ParseMessageOutcome {
        let mut state = parse_message_flow::State::Requested
            .step(parse_message_flow::Event::Begin)
            .expect("parse_message_flow accepts Begin from Requested");
        match message::parse_message(input.message).map(extracted) {
            Ok(message) => {
                state = state
                    .step(parse_message_flow::Event::Parsed)
                    .expect("parse_message_flow declares parsed message");
                let terminal = state
                    .step(parse_message_flow::Event::ReachMessage)
                    .expect("parse_message_flow reaches Message");
                debug_assert_eq!(terminal, parse_message_flow::State::Message);
                ParseMessageOutcome::Message(message)
            }
            Err(error) => {
                state = state
                    .step(parse_message_flow::Event::Failed)
                    .expect("parse_message_flow declares refused message");
                let terminal = state
                    .step(parse_message_flow::Event::ReachRejected)
                    .expect("parse_message_flow reaches Rejected");
                debug_assert_eq!(terminal, parse_message_flow::State::Rejected);
                ParseMessageOutcome::Rejected(error)
            }
        }
    }
}

/// Declared input for the VerifySignature operation.
#[derive(Debug, Clone, Copy)]
pub struct VerifySignatureInput<'a> {
    pub unsigned_message: &'a UnsignedMessage,
    pub expected_signer: &'a WalletAddress,
    pub signature: &'a SignatureBytes,
}

/// VerifySignature answer: one exact local Ed25519 verification or the
/// original signer/signature refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifySignatureOutcome {
    Verified,
    Rejected(BridgeError),
}

impl VerifySignatureOutcome {
    pub fn terminal_state(&self) -> verify_signature_flow::State {
        match self {
            Self::Verified => verify_signature_flow::State::Verified,
            Self::Rejected(_) => verify_signature_flow::State::Rejected,
        }
    }
}

/// The single public VerifySignature operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VerifySignatureTask;

impl VerifySignatureTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: VerifySignatureInput<'_>) -> VerifySignatureOutcome {
        let mut state = verify_signature_flow::State::Requested
            .step(verify_signature_flow::Event::Begin)
            .expect("verify_signature_flow accepts Begin from Requested");
        let result = (|| -> Result<(), BridgeError> {
            let parsed = instruction::parse_legacy_message(input.unsigned_message.bytes())?;
            let signers = required_signers(&parsed);
            if !signers.iter().any(|signer| signer == input.expected_signer) {
                return Err(bridge_error(
                    BridgeErrorCode::SignerIdentityMismatch,
                    BridgeStage::Sign,
                    false,
                    "signer identity does not match the Solana message signer",
                ));
            }
            verify_ed25519(
                input.unsigned_message.bytes(),
                input.expected_signer,
                input.signature,
            )
        })();
        match result {
            Ok(()) => {
                state = state
                    .step(verify_signature_flow::Event::Valid)
                    .expect("verify_signature_flow declares valid signature");
                let terminal = state
                    .step(verify_signature_flow::Event::ReachVerified)
                    .expect("verify_signature_flow reaches Verified");
                debug_assert_eq!(terminal, verify_signature_flow::State::Verified);
                VerifySignatureOutcome::Verified
            }
            Err(error) => {
                state = state
                    .step(verify_signature_flow::Event::Failed)
                    .expect("verify_signature_flow declares refused signature");
                let terminal = state
                    .step(verify_signature_flow::Event::ReachRejected)
                    .expect("verify_signature_flow reaches Rejected");
                debug_assert_eq!(terminal, verify_signature_flow::State::Rejected);
                VerifySignatureOutcome::Rejected(error)
            }
        }
    }
}

/// Declared input for the VerifyFrozen operation.
#[derive(Debug, Clone, Copy)]
pub struct VerifyFrozenInput<'a> {
    pub envelope: &'a FrozenSignedBytes,
    pub expected_signers: &'a [WalletAddress],
}

/// VerifyFrozen answer: the verified transaction facts or the original
/// envelope/chain/digest/signer/signature refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyFrozenOutcome {
    Verified(VerifiedSolanaTransaction),
    Rejected(BridgeError),
}

impl VerifyFrozenOutcome {
    pub fn terminal_state(&self) -> verify_frozen_flow::State {
        match self {
            Self::Verified(_) => verify_frozen_flow::State::Verified,
            Self::Rejected(_) => verify_frozen_flow::State::Rejected,
        }
    }
}

/// The single public VerifyFrozen operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VerifyFrozenTask;

impl VerifyFrozenTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: VerifyFrozenInput<'_>) -> VerifyFrozenOutcome {
        let mut state = verify_frozen_flow::State::Requested
            .step(verify_frozen_flow::Event::Begin)
            .expect("verify_frozen_flow accepts Begin from Requested");
        match verify_frozen_signed_bytes_impl(input.envelope, input.expected_signers) {
            Ok(verified) => {
                state = state
                    .step(verify_frozen_flow::Event::Valid)
                    .expect("verify_frozen_flow declares valid envelope");
                let terminal = state
                    .step(verify_frozen_flow::Event::ReachVerified)
                    .expect("verify_frozen_flow reaches Verified");
                debug_assert_eq!(terminal, verify_frozen_flow::State::Verified);
                VerifyFrozenOutcome::Verified(verified)
            }
            Err(error) => {
                state = state
                    .step(verify_frozen_flow::Event::Failed)
                    .expect("verify_frozen_flow declares refused envelope");
                let terminal = state
                    .step(verify_frozen_flow::Event::ReachRejected)
                    .expect("verify_frozen_flow reaches Rejected");
                debug_assert_eq!(terminal, verify_frozen_flow::State::Rejected);
                VerifyFrozenOutcome::Rejected(error)
            }
        }
    }
}

/// Stateless Solana CCTP V2 task handle.
#[derive(Debug, Clone, Copy, Default)]
pub struct SolanaCctpTask;

impl SolanaCctpTask {
    pub fn new() -> Self {
        Self
    }

    /// Fee-recipient wallet configured on the deployed Solana CCTP V2
    /// TokenMessenger. Receive planning must pass its associated token account
    /// because the on-chain handler enforces this owner even when fees are zero.
    pub fn fee_recipient(&self) -> WalletAddress {
        program::pubkey_to_wallet(program::token_messenger_fee_recipient())
    }
}

fn assemble_receive_signed_bytes(
    unsigned_message: &UnsignedMessage,
    expected_digest: &MessageDigest,
    signatures: &[CctpSignerSignature],
) -> Result<FrozenSignedBytes, BridgeError> {
    let message_bytes = unsigned_message.bytes();
    let parsed = instruction::parse_legacy_message(message_bytes)?;
    let signers = required_signers(&parsed);
    if sha256_digest(message_bytes) != *expected_digest {
        return Err(bridge_error(
            BridgeErrorCode::InvalidSignature,
            BridgeStage::Sign,
            false,
            "frozen message digest does not match the unsigned message",
        ));
    }
    if signatures.len() != signers.len() {
        return Err(bridge_error(
            BridgeErrorCode::SignerIdentityMismatch,
            BridgeStage::Sign,
            false,
            "signature set does not match the message required signers",
        ));
    }
    let mut by_signer = std::collections::BTreeMap::new();
    for entry in signatures {
        if by_signer
            .insert(entry.signer.clone(), entry.signature)
            .is_some()
        {
            return Err(bridge_error(
                BridgeErrorCode::SignerIdentityMismatch,
                BridgeStage::Sign,
                false,
                "duplicate signer identity in signature set",
            ));
        }
    }
    let mut ordered = Vec::with_capacity(signers.len());
    for signer in &signers {
        let signature = by_signer.remove(signer).ok_or_else(|| {
            bridge_error(
                BridgeErrorCode::SignerIdentityMismatch,
                BridgeStage::Sign,
                false,
                "missing signature for a required Solana signer",
            )
        })?;
        verify_ed25519(message_bytes, signer, &signature)?;
        ordered.push(signature.bytes());
    }
    if !by_signer.is_empty() {
        return Err(bridge_error(
            BridgeErrorCode::SignerIdentityMismatch,
            BridgeStage::Sign,
            false,
            "unexpected signer identity in signature set",
        ));
    }
    let signed_bytes = instruction::encode_signed_transaction(message_bytes, &ordered)?;
    FrozenSignedBytes::new(
        BridgeChain::SolanaMainnetBeta,
        signed_bytes,
        *expected_digest,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Sign,
            false,
            "frozen signed Solana transaction is out of range",
        )
    })
}

fn assemble_burn_signed_bytes(
    unsigned_message: &UnsignedMessage,
    expected_digest: &MessageDigest,
    owner: &WalletAddress,
    event_account: &WalletAddress,
    message_account: &WalletAddress,
    signatures: &[CctpSignerSignature],
) -> Result<FrozenSignedBytes, BridgeError> {
    let message_bytes = unsigned_message.bytes();
    let parsed = instruction::parse_legacy_message(message_bytes)?;
    let signers = required_signers(&parsed);
    if signers.len() != 2 || signers[0] != *owner || signers[1] != *event_account {
        return Err(bridge_error(
            BridgeErrorCode::SignerIdentityMismatch,
            BridgeStage::Sign,
            false,
            "burn transaction required signers must be the owner and event account",
        ));
    }
    if signatures.len() != 2 {
        return Err(bridge_error(
            BridgeErrorCode::SignerIdentityMismatch,
            BridgeStage::Sign,
            false,
            "burn transaction requires exactly two signatures",
        ));
    }
    let owner_pubkey = program::wallet_to_pubkey(owner);
    let event_pubkey = program::wallet_to_pubkey(event_account);
    let message_pubkey = program::wallet_to_pubkey(message_account);
    instruction::validate_burn_message_layout(
        &parsed,
        &owner_pubkey,
        &event_pubkey,
        &message_pubkey,
    )?;
    let envelope = assemble_receive_signed_bytes(unsigned_message, expected_digest, signatures)?;
    // Re-decode and verify the final frozen bytes and both identities
    // before the envelope can be delivered to submission.
    match VerifyFrozenTask::new().run(VerifyFrozenInput {
        envelope: &envelope,
        expected_signers: &[owner.clone(), event_account.clone()],
    }) {
        VerifyFrozenOutcome::Verified(_) => {}
        VerifyFrozenOutcome::Rejected(error) => return Err(error),
    }
    Ok(envelope)
}

fn verify_frozen_signed_bytes_impl(
    envelope: &FrozenSignedBytes,
    expected_signers: &[WalletAddress],
) -> Result<VerifiedSolanaTransaction, BridgeError> {
    if envelope.chain() != BridgeChain::SolanaMainnetBeta {
        return Err(bridge_error(
            BridgeErrorCode::WrongChain,
            BridgeStage::Sign,
            false,
            "bridge frozen bytes are not for Solana mainnet-beta",
        ));
    }
    let decoded = instruction::decode_signed_transaction(envelope.bytes())?;
    let digest = sha256_digest(&decoded.message_bytes);
    if digest.bytes() != envelope.unsigned_digest().bytes() {
        return Err(bridge_error(
            BridgeErrorCode::InvalidSignature,
            BridgeStage::Sign,
            false,
            "frozen envelope digest does not match embedded message bytes",
        ));
    }
    let signers = required_signers(&decoded.message);
    let expected_set: std::collections::BTreeSet<&WalletAddress> =
        expected_signers.iter().collect();
    if expected_set.len() != expected_signers.len()
        || expected_signers.len() != signers.len()
        || !signers.iter().all(|signer| expected_set.contains(signer))
    {
        return Err(bridge_error(
            BridgeErrorCode::SignerIdentityMismatch,
            BridgeStage::Sign,
            false,
            "expected signer identities do not match the frozen message signers",
        ));
    }
    let mut verified = Vec::with_capacity(signers.len());
    for (index, signer) in signers.iter().enumerate() {
        let signature = SignatureBytes::from_bytes(decoded.signatures[index]);
        verify_ed25519(&decoded.message_bytes, signer, &signature)?;
        verified.push(CctpSignerSignature {
            signer: signer.clone(),
            signature,
        });
    }
    let unsigned_message = UnsignedMessage::new(decoded.message_bytes).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Sign,
            false,
            "frozen Solana message is out of range",
        )
    })?;
    Ok(VerifiedSolanaTransaction {
        unsigned_message,
        message_digest: digest,
        required_signers: signers,
        signatures: verified,
    })
}

fn compile_plan(
    plan: &CctpPlan,
    recent_blockhash: &str,
) -> Result<CompiledCctpTransaction, BridgeError> {
    let (instruction_data, fee_payer) = plan.instruction_data();
    let blockhash = instruction::parse_blockhash(recent_blockhash)?;
    let fee_payer_key = program::wallet_to_pubkey(&fee_payer);
    let message_bytes = instruction::compile_legacy_message(
        &fee_payer_key,
        blockhash,
        std::slice::from_ref(instruction_data),
    )?;
    let parsed = instruction::parse_legacy_message(&message_bytes)?;
    let required_signers = required_signers(&parsed);
    let digest = sha256_digest(&message_bytes);
    let unsigned_message = UnsignedMessage::new(message_bytes).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "compiled Solana message is out of range",
        )
    })?;
    Ok(CompiledCctpTransaction {
        unsigned_message,
        message_digest: digest,
        required_signers,
        recent_blockhash: recent_blockhash.to_string(),
    })
}

fn plan_burn_inner(request: &BurnPlanRequest) -> Result<BurnPlan, BridgeError> {
    if request.route.source() != BridgeChain::SolanaMainnetBeta {
        return Err(bridge_error(
            BridgeErrorCode::UnsupportedRoute,
            BridgeStage::Burn,
            false,
            "Solana burn requires a Solana mainnet-beta source route",
        ));
    }
    match request.route.destination() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {}
        BridgeChain::SolanaMainnetBeta => {
            return Err(bridge_error(
                BridgeErrorCode::UnsupportedRoute,
                BridgeStage::Burn,
                false,
                "Solana source burn requires an approved EVM destination",
            ));
        }
    }
    let destination_domain = request.route.destination_domain();
    let usdc_mint_wallet = program::pubkey_to_wallet(program::native_usdc_mint());
    let recipient = match ResolveRecipientTask::new().run(ResolveRecipientInput::Observed {
        expected_owner: Some(&request.owner),
        recipient_token_account: &request.burn_token_account,
        usdc_mint_account: Some(&request.usdc_mint_account),
    }) {
        ResolveRecipientOutcome::Recipient(recipient) => recipient,
        ResolveRecipientOutcome::Rejected(error) => return Err(error),
        _ => {
            return Err(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Precheck,
                false,
                "resolve the observed native USDC recipient account",
            ));
        }
    };
    let expected_ata = recipient.ata().clone();

    let event_bytes = request.event_account.bytes();
    if event_bytes.iter().all(|byte| *byte == 0)
        || request.event_account == request.owner
        || request.event_account == expected_ata
        || request.event_account == usdc_mint_wallet
        || event_bytes == program::token_messenger_minter_v2_program().to_bytes()
        || event_bytes == program::message_transmitter_v2_program().to_bytes()
        || event_bytes == program::spl_token_program().to_bytes()
        || event_bytes == program::system_program().to_bytes()
    {
        return Err(bridge_error(
            BridgeErrorCode::InvalidAddress,
            BridgeStage::Burn,
            false,
            "message sent event account must be a fresh signer address",
        ));
    }
    let mint_recipient = pad_evm_address(&request.mint_recipient);
    if mint_recipient.iter().all(|byte| *byte == 0) {
        return Err(bridge_error(
            BridgeErrorCode::ZeroAddress,
            BridgeStage::Burn,
            false,
            "destination mint recipient must be non-zero",
        ));
    }
    let destination_caller = match &request.destination_caller {
        Some(address) => pad_evm_address(address),
        None => [0u8; 32],
    };
    if request.fee_bound.base_units() >= request.amount.base_units() {
        return Err(bridge_error(
            BridgeErrorCode::InvalidFeeBound,
            BridgeStage::Burn,
            false,
            "fee bound must be less than the burn amount",
        ));
    }

    let assessment = assess_fees_operation(
        SolanaFeeAccount::BurnEvent {
            amount: request.amount,
            fee_bound: request.fee_bound,
        },
        &request.fee_quote,
    );
    if let Some(error) = &assessment.error {
        return Err(error.clone());
    }

    let min_finality_threshold = program::finality_threshold_for_mode(request.mode);
    if min_finality_threshold < program::TOKEN_MESSENGER_MIN_FINALITY_THRESHOLD {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Burn,
            false,
            "finality threshold is below the CCTP token messenger minimum",
        ));
    }
    let plan = DepositForBurnPlan {
        owner: program::wallet_to_pubkey(&request.owner),
        burn_token_account: program::wallet_to_pubkey(&expected_ata),
        event_account: program::wallet_to_pubkey(&request.event_account),
        destination_domain: destination_domain.get(),
        mint_recipient,
        destination_caller,
        amount: request.amount.base_units(),
        max_fee: request.fee_bound.base_units(),
        min_finality_threshold,
    };
    let instruction = instruction::build_deposit_for_burn_instruction(&plan);
    Ok(BurnPlan {
        owner: request.owner.clone(),
        event_account: request.event_account.clone(),
        burn_token_account: expected_ata,
        destination_domain,
        amount: request.amount,
        max_fee: request.fee_bound,
        min_finality_threshold,
        fee: assessment,
        instruction,
    })
}

fn plan_receive_inner(request: &ReceivePlanRequest) -> Result<ReceivePlan, BridgeError> {
    let parsed = message::parse_message(&request.message)?;
    if parsed.destination_domain != CctpDomain::for_chain(BridgeChain::SolanaMainnetBeta) {
        return Err(bridge_error(
            BridgeErrorCode::WrongChain,
            BridgeStage::Receive,
            false,
            "incoming CCTP message destination domain is not Solana",
        ));
    }
    let source_usdc = program::evm_usdc_bytes(parsed.source_domain).ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::UnsupportedRoute,
            BridgeStage::Receive,
            false,
            "Solana receive requires an approved EVM source domain",
        )
    })?;
    let source_messenger =
        program::evm_token_messenger_bytes(parsed.source_domain).ok_or_else(|| {
            bridge_error(
                BridgeErrorCode::UnsupportedRoute,
                BridgeStage::Receive,
                false,
                "Solana receive requires an approved EVM source domain",
            )
        })?;
    if parsed.sender != source_messenger
        || parsed.burn_token != source_usdc
        || parsed.message_sender.iter().all(|byte| *byte == 0)
    {
        return Err(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Receive,
            false,
            "incoming message sender or asset does not match the approved native USDC route",
        ));
    }
    if parsed.recipient != program::token_messenger_minter_v2_program().to_bytes() {
        return Err(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Receive,
            false,
            "incoming message recipient is not TokenMessengerMinterV2",
        ));
    }
    if !parsed.hook_data.is_empty() {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Receive,
            false,
            "hook data is unsupported for native USDC bridge transfers",
        ));
    }
    if parsed.expiration_block != 0 && parsed.expiration_block <= request.current_slot.get() {
        return Err(bridge_error(
            BridgeErrorCode::MessageExpired,
            BridgeStage::Receive,
            false,
            "incoming CCTP message has expired",
        ));
    }
    if parsed.destination_caller != [0u8; 32] && parsed.destination_caller != request.payer.bytes()
    {
        return Err(bridge_error(
            BridgeErrorCode::InvalidAddress,
            BridgeStage::Receive,
            false,
            "incoming message destination caller does not match the Solana payer",
        ));
    }
    if let Err(error) = UsdcAmount::new(parsed.amount_base_units) {
        let _ = error;
        return Err(bridge_error(
            BridgeErrorCode::AmountOutOfBounds,
            BridgeStage::Receive,
            false,
            "incoming burn amount is outside the approved native USDC bounds",
        ));
    }
    if request.attestation.is_empty()
        || request.attestation.len() > uniclaviger_data::bridge::MAX_BRIDGE_ATTESTATION_BYTES
        || request.attestation.len() % ATTESTATION_SIGNATURE_LEN != 0
    {
        return Err(bridge_error(
            BridgeErrorCode::InvalidAttestation,
            BridgeStage::Receive,
            false,
            "provide a non-empty canonical attestation signature set",
        ));
    }

    let recipient = match ResolveRecipientTask::new().run(ResolveRecipientInput::Observed {
        expected_owner: Some(request.recipient.owner()),
        recipient_token_account: &request.recipient_token_account,
        usdc_mint_account: Some(&request.usdc_mint_account),
    }) {
        ResolveRecipientOutcome::Recipient(recipient) => recipient,
        ResolveRecipientOutcome::Rejected(error) => return Err(error),
        _ => {
            return Err(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Receive,
                false,
                "resolve the observed native USDC recipient account",
            ));
        }
    };
    if request.recipient.usdc_mint().0 != program::NATIVE_USDC_MINT
        || request.recipient.ata_mint().0 != program::NATIVE_USDC_MINT
    {
        return Err(bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Receive,
            false,
            "recipient must use the canonical native USDC mint",
        ));
    }
    let derived = recipient.ata().clone();
    if derived != *request.recipient.ata() {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Receive,
            false,
            "recipient token account is not the canonical associated token account",
        ));
    }
    if parsed.mint_recipient != derived.bytes() {
        return Err(bridge_error(
            BridgeErrorCode::MessageMismatch,
            BridgeStage::Receive,
            false,
            "message mint recipient does not match the recipient USDC ATA",
        ));
    }
    if request.payer.bytes().iter().all(|byte| *byte == 0)
        || request.fee_recipient.bytes().iter().all(|byte| *byte == 0)
    {
        return Err(bridge_error(
            BridgeErrorCode::ZeroAddress,
            BridgeStage::Receive,
            false,
            "payer and fee recipient must be non-zero",
        ));
    }

    let assessment = assess_fees_operation(SolanaFeeAccount::UsedNonce, &request.fee_quote);
    if let Some(error) = &assessment.error {
        return Err(error.clone());
    }

    let plan = ReceiveMessagePlan {
        payer: program::wallet_to_pubkey(&request.payer),
        message: parsed.clone(),
        attestation: request.attestation.clone(),
        recipient_token_account: program::wallet_to_pubkey(&derived),
        fee_recipient: program::wallet_to_pubkey(&request.fee_recipient),
    };
    let instruction = instruction::build_receive_message_instruction(&plan);
    Ok(ReceivePlan {
        payer: request.payer.clone(),
        recipient_ata: derived,
        source_domain: parsed.source_domain,
        nonce: parsed.nonce,
        amount_base_units: parsed.amount_base_units,
        fee: assessment,
        instruction,
    })
}

fn malformed_sent_event() -> BridgeError {
    bridge_error(
        BridgeErrorCode::InvalidInput,
        BridgeStage::Precheck,
        false,
        "provide a canonical CCTP V2 event account or event-CPI payload",
    )
}

fn extract_sent_account(
    account: &ObservedSolanaAccount,
) -> Result<event::MessageSentAccount, BridgeError> {
    let owner = account
        .owner_program
        .as_ref()
        .ok_or_else(malformed_sent_event)?;
    if !account.exists {
        return Err(malformed_sent_event());
    }
    let data = account.data.as_deref().ok_or_else(malformed_sent_event)?;
    event::parse_message_sent_account(owner, data)
}

fn locate_sent_event_accounts(transaction: &ObservedSolanaTransaction) -> Vec<WalletAddress> {
    let mut accounts = Vec::new();
    for instruction in &transaction.instructions {
        let Some(program_id) = transaction
            .account_keys
            .get(instruction.program_id_index as usize)
        else {
            continue;
        };
        if program_id != program::TOKEN_MESSENGER_MINTER_V2_PROGRAM {
            continue;
        }
        let Some(event_index) = instruction
            .accounts
            .get(program::MESSAGE_SENT_EVENT_ACCOUNT_INDEX)
            .and_then(|index| *index)
        else {
            continue;
        };
        let Some(event_address) = transaction.account_keys.get(event_index as usize) else {
            continue;
        };
        if let Ok(wallet) = WalletAddress::parse(event_address) {
            accounts.push(wallet);
        }
    }
    accounts
}

fn check_event_account_status(account: &ObservedSolanaAccount) -> EventAccountStatus {
    let expected_owner = program::pubkey_to_wallet(program::message_transmitter_v2_program());
    let owner_matches_message_transmitter = account
        .owner_program
        .as_ref()
        .is_some_and(|owner| *owner == expected_owner);
    let mut status = EventAccountStatus {
        account: account.address.clone(),
        exists: account.exists,
        owner_matches_message_transmitter,
        rent_payer: None,
        created_at: None,
        message_present: false,
        reclaim_eligible: false,
        reclaim_action_supported: false,
    };
    if !account.exists || !owner_matches_message_transmitter {
        return status;
    }
    let Some(data) = account.data.as_deref() else {
        return status;
    };
    if let Ok(parsed) = event::parse_message_sent_account(&expected_owner, data) {
        status.rent_payer = Some(WalletAddress::from_bytes(parsed.rent_payer));
        status.created_at = Some(parsed.created_at);
        status.message_present = true;
        status.reclaim_eligible = true;
    }
    status
}

fn pad_evm_address(address: &EvmAddress) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[12..].copy_from_slice(&address.bytes());
    out
}

fn instruction_view(instruction: &InstructionData) -> CctpInstructionView {
    CctpInstructionView {
        program: program::pubkey_to_wallet(instruction.program_id),
        accounts: instruction
            .accounts
            .iter()
            .map(|account| CctpAccountMeta {
                address: program::pubkey_to_wallet(account.pubkey),
                is_signer: account.is_signer,
                is_writable: account.is_writable,
            })
            .collect(),
        data: instruction.data.clone(),
    }
}

fn assess_fees_operation(account: SolanaFeeAccount, quote: &SolanaFeeQuote) -> SolanaFeeAssessment {
    match AssessFeesTask::new().run(AssessFeesInput::Assess { account, quote }) {
        AssessFeesOutcome::Costs(assessment) => assessment,
        _ => unreachable!("AssessFees operation always answers Costs for Assess input"),
    }
}

fn map_fee_assessment(account_bytes: u64, internal: FeeAssessmentInternal) -> SolanaFeeAssessment {
    SolanaFeeAssessment {
        account_bytes,
        network_fee: internal.network_fee,
        rent: internal.rent,
        total_lamports: internal.total_lamports,
        sufficient: internal.sufficient,
        error: internal.error,
    }
}

fn extracted(parsed: ParsedMessage) -> ExtractedCctpMessage {
    ExtractedCctpMessage {
        version: parsed.version,
        source_domain: parsed.source_domain,
        destination_domain: parsed.destination_domain,
        nonce: parsed.nonce,
        sender: parsed.sender,
        recipient: parsed.recipient,
        destination_caller: parsed.destination_caller,
        min_finality_threshold: parsed.min_finality_threshold,
        finality_threshold_executed: parsed.finality_threshold_executed,
        burn_message_version: parsed.burn_message_version,
        burn_token: parsed.burn_token,
        mint_recipient: parsed.mint_recipient,
        amount_base_units: parsed.amount_base_units,
        message_sender: parsed.message_sender,
        max_fee_base_units: parsed.max_fee_base_units,
        fee_executed_base_units: parsed.fee_executed_base_units,
        expiration_block: parsed.expiration_block,
        hook_data: parsed.hook_data,
        raw: parsed.raw,
    }
}

fn required_signers(parsed: &instruction::ParsedLegacyMessage) -> Vec<WalletAddress> {
    let count = usize::from(parsed.num_required_signatures);
    parsed
        .account_keys
        .iter()
        .take(count)
        .map(|key| WalletAddress::from_bytes(*key))
        .collect()
}

fn sha256_digest(bytes: &[u8]) -> MessageDigest {
    let hash = Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&hash);
    MessageDigest::from_bytes(out)
}

fn verify_ed25519(
    message_bytes: &[u8],
    expected_signer: &WalletAddress,
    signature: &SignatureBytes,
) -> Result<(), BridgeError> {
    let verifying_key = VerifyingKey::from_bytes(&expected_signer.bytes()).map_err(|_| {
        bridge_error(
            BridgeErrorCode::SignerIdentityMismatch,
            BridgeStage::Sign,
            false,
            "expected signer is not a valid Ed25519 public key",
        )
    })?;
    let dalek_signature = Signature::from_bytes(&signature.bytes());
    verifying_key
        .verify_strict(message_bytes, &dalek_signature)
        .map_err(|_| {
            bridge_error(
                BridgeErrorCode::InvalidSignature,
                BridgeStage::Sign,
                false,
                "local Ed25519 verification failed for the frozen bytes",
            )
        })
}
