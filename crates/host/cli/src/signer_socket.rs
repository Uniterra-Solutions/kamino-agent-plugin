//! Shared execute-only `--signer-socket` environment resolution used by both
//! the position and bridge CLI entries. The terminal parser owns flag syntax
//! and path validation; this module keeps the execute-mode precedence (flag
//! over `UNICLAVIGER_SIGNER_SOCKET`) and never resolves the environment in
//! simulate or read-only modes.

use uniclaviger_data::signer::SignerSocketPath;

/// Resolve the execute-only signer socket. `flag` has already been syntax
/// checked by the terminal parser. Non-execute modes ignore both the flag and
/// a possibly invalid environment value and return `None`.
pub(super) fn resolve_signer_socket(
    flag: Option<SignerSocketPath>,
    env_socket: Option<&str>,
    execute: bool,
) -> Result<Option<SignerSocketPath>, &'static str> {
    if !execute {
        return Ok(None);
    }
    match flag {
        Some(socket) => Ok(Some(socket)),
        None => match env_socket.map(str::trim).filter(|value| !value.is_empty()) {
            Some(text) => SignerSocketPath::parse(text)
                .map(Some)
                .map_err(|_| "invalid signer socket path"),
            None => Ok(None),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execute_prefers_flag_over_env_and_simulate_ignores_env() {
        let flag = SignerSocketPath::parse("/tmp/flag.sock").unwrap();
        assert_eq!(
            resolve_signer_socket(Some(flag.clone()), Some("relative.sock"), true)
                .unwrap()
                .unwrap(),
            flag
        );
        assert_eq!(
            resolve_signer_socket(None, Some("relative.sock"), false).unwrap(),
            None
        );
        assert_eq!(
            resolve_signer_socket(Some(flag.clone()), None, false).unwrap(),
            None
        );
        assert!(resolve_signer_socket(None, Some("relative.sock"), true).is_err());
    }
}
