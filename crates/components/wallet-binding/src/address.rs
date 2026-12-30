//! ValidateAddress task machine and private public-address admission judgement.
//!
//! One raw address candidate enters the declared `validate_address_flow`
//! through `Requested` + `Start`. The private pure judgement selects exactly
//! one terminal answer: `Succeeded` for an acceptable public address or
//! `Refused` for invalid or sensitive input. Both refusal reasons keep the
//! original fixed public error code and text and never echo the input.

use uniclaviger_data::contracts::AddressCandidate;
use uniclaviger_data::shapes::{SafeError, SafeErrorCode, WalletAddress};

uniclaviger_kernel::machine! {
    /// ValidateAddress: requested -> private admission judgement -> accepted
    /// address or named refusal. Every other cell is explicitly rejected so a
    /// late, repeated or out-of-order event returns `None` without a self-loop.
    pub validate_address_flow {
        initial: Requested;
        states { Requested, Classifying }
        terminal { Succeeded, Refused }
        events { Start, AddressAccepted, InvalidAddress, SensitiveInput }
        open {}
        transitions {
            Requested {
                Start => Classifying,
            }
            Classifying {
                AddressAccepted => Succeeded,
                InvalidAddress => Refused,
                SensitiveInput => Refused,
            }
        }
        reject {
            Requested { AddressAccepted, InvalidAddress, SensitiveInput }
            Classifying { Start }
        }
    }
}

/// Declared input event for the ValidateAddress task machine.
#[derive(Debug)]
pub enum ValidateAddressInput {
    Start(AddressCandidate),
}

/// Named refusal reason of one ValidateAddress invocation. Both variants carry
/// the same fixed public `InvalidInput` safe error text as before and never
/// echo the rejected candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidateAddressRefusal {
    InvalidAddress(SafeError),
    SensitiveInput(SafeError),
}

/// Declared terminal answer returned to the Host after one ValidateAddress
/// input. `Failed` is only a contract violation for an illegal machine event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidateAddressOutcome {
    Succeeded(WalletAddress),
    Refused(ValidateAddressRefusal),
    Failed(SafeError),
}

/// Stateful ValidateAddress task machine handle owned by the component layer.
#[derive(Debug, Clone)]
pub struct ValidateAddressSession {
    state: validate_address_flow::State,
}

impl ValidateAddressSession {
    pub fn new() -> Self {
        Self {
            state: validate_address_flow::State::Requested,
        }
    }

    /// Advance the ValidateAddress task with one declared input and return its
    /// typed terminal answer.
    pub fn advance(&mut self, input: ValidateAddressInput) -> ValidateAddressOutcome {
        let ValidateAddressInput::Start(candidate) = input;
        let Some(classifying) = self.state.step(validate_address_flow::Event::Start) else {
            return ValidateAddressOutcome::Failed(contract_violation(
                "validate address task can only start once from Requested",
            ));
        };
        self.state = classifying;
        match classify_candidate(&candidate) {
            Ok(wallet) => {
                self.state = self
                    .state
                    .step(validate_address_flow::Event::AddressAccepted)
                    .expect("validate_address_flow declares address acceptance");
                ValidateAddressOutcome::Succeeded(wallet)
            }
            Err(refusal) => {
                let event = match &refusal {
                    ValidateAddressRefusal::InvalidAddress(_) => {
                        validate_address_flow::Event::InvalidAddress
                    }
                    ValidateAddressRefusal::SensitiveInput(_) => {
                        validate_address_flow::Event::SensitiveInput
                    }
                };
                self.state = self
                    .state
                    .step(event)
                    .expect("validate_address_flow declares both refusal cells");
                ValidateAddressOutcome::Refused(refusal)
            }
        }
    }
}

impl Default for ValidateAddressSession {
    fn default() -> Self {
        Self::new()
    }
}

/// Private pure admission judgement: accept only a canonical 32-byte public
/// address; every rejection keeps the original fixed safe error and never
/// contains the candidate text.
fn classify_candidate(
    candidate: &AddressCandidate,
) -> Result<WalletAddress, ValidateAddressRefusal> {
    let raw = candidate.raw_input();
    match WalletAddress::parse(raw) {
        Ok(wallet) => Ok(wallet),
        Err(error) => {
            let safe_error = SafeError::new(SafeErrorCode::InvalidInput, error.to_string());
            if looks_like_sensitive_input(raw) {
                Err(ValidateAddressRefusal::SensitiveInput(safe_error))
            } else {
                Err(ValidateAddressRefusal::InvalidAddress(safe_error))
            }
        }
    }
}

fn looks_like_sensitive_input(raw: &str) -> bool {
    let trimmed = raw.trim();
    (trimmed.starts_with('[') && trimmed.ends_with(']'))
        || (raw.len() > 44 && raw.chars().all(is_base58_character))
}

fn is_base58_character(character: char) -> bool {
    matches!(
        character,
        '1'..='9' | 'A'..='H' | 'J'..='N' | 'P'..='Z' | 'a'..='k' | 'm'..='z'
    )
}

fn contract_violation(message: &str) -> SafeError {
    SafeError::new(SafeErrorCode::ContractViolation, message.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";

    fn validate(raw: &str) -> ValidateAddressOutcome {
        ValidateAddressSession::new().advance(ValidateAddressInput::Start(
            AddressCandidate::from_input(raw.to_string()),
        ))
    }

    #[test]
    fn valid_candidate_is_accepted_and_secret_like_input_is_rejected_safely() {
        match validate(WALLET_A) {
            ValidateAddressOutcome::Succeeded(wallet) => assert_eq!(wallet.as_str(), WALLET_A),
            other => panic!("valid candidate must succeed, got {other:?}"),
        }

        let secret_like = "[1,2,3,4,5,6,7,8]";
        let candidate = AddressCandidate::from_input(secret_like.to_string());
        match ValidateAddressSession::new().advance(ValidateAddressInput::Start(candidate)) {
            ValidateAddressOutcome::Refused(ValidateAddressRefusal::SensitiveInput(error)) => {
                assert_eq!(error.code, SafeErrorCode::InvalidInput);
                assert_eq!(
                    error.message,
                    "invalid public address: provide a Solana Base58 public address (32 bytes), never a secret key"
                );
                assert!(!error.message.contains(secret_like));
            }
            other => panic!("secret-like candidate must be refused as sensitive, got {other:?}"),
        }
        let candidate = AddressCandidate::from_input(secret_like.to_string());
        assert!(!format!("{candidate:?}").contains(secret_like));
        assert!(!format!("{candidate}").contains(secret_like));

        let invalid = "0OIl";
        match validate(invalid) {
            ValidateAddressOutcome::Refused(ValidateAddressRefusal::InvalidAddress(error)) => {
                assert_eq!(error.code, SafeErrorCode::InvalidInput);
                assert!(!error.message.contains(invalid));
            }
            other => panic!("invalid candidate must be refused as invalid, got {other:?}"),
        }

        // Illegal/repeated events are rejected cells: step returns None and a
        // reused session reports a fixed contract violation without any
        // second validation judgement.
        assert!(
            validate_address_flow::State::Requested
                .step(validate_address_flow::Event::AddressAccepted)
                .is_none()
        );
        assert!(
            validate_address_flow::State::Requested
                .step(validate_address_flow::Event::InvalidAddress)
                .is_none()
        );
        assert!(
            validate_address_flow::State::Classifying
                .step(validate_address_flow::Event::Start)
                .is_none()
        );
        assert!(
            validate_address_flow::State::Succeeded
                .step(validate_address_flow::Event::Start)
                .is_none()
        );
        let mut reused = ValidateAddressSession::new();
        assert!(matches!(
            reused.advance(ValidateAddressInput::Start(AddressCandidate::from_input(
                WALLET_A.to_string()
            ))),
            ValidateAddressOutcome::Succeeded(_)
        ));
        match reused.advance(ValidateAddressInput::Start(AddressCandidate::from_input(
            WALLET_A.to_string(),
        ))) {
            ValidateAddressOutcome::Failed(error) => {
                assert_eq!(error.code, SafeErrorCode::ContractViolation)
            }
            other => panic!("repeated Start must fail the closed machine, got {other:?}"),
        }
    }
}
