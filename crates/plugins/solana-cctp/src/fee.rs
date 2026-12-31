//! Explicit Solana chain fee and rent assessment.
//!
//! Known quotes must be positive and are carried as checked `NativeFee` and
//! `SolanaRentEstimate` facts. Unknown quotes stay unknown with their original
//! reason; they are never converted to zero. Missing or insufficient known
//! lamports stop the write step before planning.

use uniclaviger_data::bridge::{
    BridgeChain, BridgeError, BridgeErrorCode, BridgeStage, Fact, NativeCurrency, NativeFee,
    SolanaRentEstimate, UnknownReason, UnknownReasonCode,
};

use crate::program::bridge_error;
use crate::task::SolanaFeeAccount;

const USED_NONCE_ACCOUNT_BYTES: u64 = 9;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FeeAssessmentInternal {
    pub(crate) network_fee: Fact<NativeFee>,
    pub(crate) rent: Fact<SolanaRentEstimate>,
    pub(crate) total_lamports: Fact<u64>,
    pub(crate) sufficient: bool,
    pub(crate) error: Option<BridgeError>,
}

fn unknown_fact_message(code: UnknownReasonCode, message: &'static str) -> UnknownReason {
    UnknownReason::new(code, message).expect("fixed unknown reason is valid")
}

pub(crate) fn account_bytes(account: &SolanaFeeAccount) -> u64 {
    match account {
        SolanaFeeAccount::BurnEvent { amount, fee_bound } => {
            let message_bytes = crate::message::burn_message_len(
                amount.base_units(),
                fee_bound.base_units(),
            );
            crate::event::message_sent_account_size(message_bytes) as u64
        }
        SolanaFeeAccount::UsedNonce => USED_NONCE_ACCOUNT_BYTES,
        SolanaFeeAccount::RecipientAta => crate::ata::SPL_TOKEN_ACCOUNT_LEN as u64,
        SolanaFeeAccount::Explicit(bytes) => *bytes,
    }
}

pub(crate) fn stage_for(account: &SolanaFeeAccount) -> BridgeStage {
    match account {
        SolanaFeeAccount::BurnEvent { .. } => BridgeStage::Burn,
        SolanaFeeAccount::UsedNonce => BridgeStage::Receive,
        SolanaFeeAccount::RecipientAta | SolanaFeeAccount::Explicit(_) => BridgeStage::Quote,
    }
}

pub(crate) fn rent_fact(account_bytes: u64, rent_lamports: &Fact<u64>) -> Fact<SolanaRentEstimate> {
    match rent_lamports {
        Fact::Known(value) if *value > 0 && account_bytes > 0 => Fact::Known(
            SolanaRentEstimate::new(account_bytes, *value)
                .expect("positive rent estimate is valid"),
        ),
        Fact::Known(_) => Fact::Unknown(unknown_fact_message(
            UnknownReasonCode::UnsupportedFormat,
            "Solana rent quote is invalid",
        )),
        Fact::Unknown(reason) => Fact::Unknown(reason.clone()),
    }
}

pub(crate) fn assess_fee_quote(
    account_bytes: u64,
    network_fee_lamports: &Fact<u64>,
    rent_lamports: &Fact<u64>,
    available_lamports: &Fact<u64>,
    stage: BridgeStage,
) -> FeeAssessmentInternal {
    let mut error: Option<BridgeError> = None;

    if account_bytes == 0 {
        error = Some(bridge_error(
            BridgeErrorCode::InvalidInput,
            stage,
            false,
            "provide the positive rent-exempt account size",
        ));
    }

    let (network_fee, network_known) = match network_fee_lamports {
        Fact::Known(value) if *value > 0 => (
            Fact::Known(
                NativeFee::new(BridgeChain::SolanaMainnetBeta, NativeCurrency::Sol, *value)
                    .expect("positive Solana fee is valid"),
            ),
            Some(*value),
        ),
        Fact::Known(_) => {
            if error.is_none() {
                error = Some(bridge_error(
                    BridgeErrorCode::FeeUnknown,
                    stage,
                    true,
                    "re-read a positive Solana network fee quote",
                ));
            }
            (
                Fact::Unknown(unknown_fact_message(
                    UnknownReasonCode::UnsupportedFormat,
                    "reported Solana network fee is zero and is not a valid quote",
                )),
                None,
            )
        }
        Fact::Unknown(reason) => {
            if error.is_none() {
                error = Some(bridge_error(
                    BridgeErrorCode::FeeUnknown,
                    stage,
                    true,
                    "re-read the Solana network fee quote",
                ));
            }
            (Fact::Unknown(reason.clone()), None)
        }
    };

    let (rent, rent_known) = match rent_lamports {
        Fact::Known(value) if *value > 0 && account_bytes > 0 => (
            Fact::Known(
                SolanaRentEstimate::new(account_bytes, *value)
                    .expect("positive rent estimate is valid"),
            ),
            Some(*value),
        ),
        Fact::Known(_) => {
            if error.is_none() {
                error = Some(bridge_error(
                    BridgeErrorCode::FeeUnknown,
                    stage,
                    true,
                    "re-read a positive Solana rent-exemption quote",
                ));
            }
            (
                Fact::Unknown(unknown_fact_message(
                    UnknownReasonCode::UnsupportedFormat,
                    "reported Solana rent quote is zero and is not a valid quote",
                )),
                None,
            )
        }
        Fact::Unknown(reason) => {
            if error.is_none() {
                error = Some(bridge_error(
                    BridgeErrorCode::FeeUnknown,
                    stage,
                    true,
                    "re-read the Solana rent-exemption quote",
                ));
            }
            (Fact::Unknown(reason.clone()), None)
        }
    };

    let total_lamports = match (network_known, rent_known) {
        (Some(fee), Some(rent)) => match fee.checked_add(rent) {
            Some(total) => Fact::Known(total),
            None => {
                if error.is_none() {
                    error = Some(bridge_error(
                        BridgeErrorCode::InvalidInput,
                        stage,
                        false,
                        "reported Solana fee and rent overflowed",
                    ));
                }
                Fact::Unknown(unknown_fact_message(
                    UnknownReasonCode::InsufficientData,
                    "Solana fee and rent total overflowed",
                ))
            }
        },
        _ => {
            let reason = match (&network_fee, &rent) {
                (Fact::Unknown(reason), _) => reason.clone(),
                (_, Fact::Unknown(reason)) => reason.clone(),
                _ => unknown_fact_message(
                    UnknownReasonCode::InsufficientData,
                    "Solana fee and rent total is unknown",
                ),
            };
            Fact::Unknown(reason)
        }
    };

    let mut sufficient = false;
    match (&total_lamports, available_lamports) {
        (Fact::Known(total), Fact::Known(available)) => {
            let available = *available;
            if available < *total {
                if error.is_none() {
                    if let Some(fee) = network_known
                        && available < fee
                    {
                        error = Some(bridge_error(
                            BridgeErrorCode::InsufficientChainFee,
                            stage,
                            true,
                            "top up the Solana payer for the network fee",
                        ));
                    } else {
                        error = Some(bridge_error(
                            BridgeErrorCode::InsufficientRent,
                            stage,
                            true,
                            "top up the Solana payer for the refundable rent deposit",
                        ));
                    }
                }
            } else {
                sufficient = true;
            }
        }
        (_, Fact::Known(_)) => {
            if error.is_none() {
                error = Some(bridge_error(
                    BridgeErrorCode::FeeUnknown,
                    stage,
                    true,
                    "resolve the unknown Solana fee and rent before executing",
                ));
            }
        }
        (_, Fact::Unknown(reason)) => {
            if error.is_none() {
                error = Some(bridge_error(
                    BridgeErrorCode::SourceUnavailable,
                    stage,
                    true,
                    "re-read the Solana payer lamport balance",
                ));
            }
            let _ = reason;
        }
    }

    FeeAssessmentInternal {
        network_fee,
        rent,
        total_lamports,
        sufficient,
        error,
    }
}
