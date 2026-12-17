//! Pure validation of raw address candidates.

use kamino_agent_data::contracts::AddressCandidate;
use kamino_agent_data::shapes::{AddressError, WalletAddress};

/// Validate raw external address text through the single public-address
/// constructor. Rejection text is fixed and never echoes the candidate.
pub(crate) fn validate_address_candidate(
    candidate: &AddressCandidate,
) -> Result<WalletAddress, AddressError> {
    WalletAddress::parse(candidate.raw_input())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";

    #[test]
    fn valid_candidate_is_accepted_and_secret_like_input_is_rejected_safely() {
        let valid = AddressCandidate::from_input(WALLET_A.to_string());
        assert_eq!(
            validate_address_candidate(&valid).unwrap().as_str(),
            WALLET_A
        );

        let secret_like = "[1,2,3,4,5,6,7,8]";
        let candidate = AddressCandidate::from_input(secret_like.to_string());
        let error = validate_address_candidate(&candidate).unwrap_err();
        assert_eq!(error, AddressError::InvalidPublicAddress);
        assert!(!error.to_string().contains(secret_like));
        assert!(!format!("{candidate:?}").contains(secret_like));
        assert!(!format!("{candidate}").contains(secret_like));
    }
}
