//! Shared `--signer-socket` argv extraction and execute-only environment
//! resolution used by both the position and bridge CLI entries. One contract
//! for every write command: the flag must be syntactically valid whenever
//! present, execute mode prefers the flag over `UNICLAVIGER_SIGNER_SOCKET`,
//! and simulate/read-only modes never resolve the environment variable or
//! construct a signer client.

use uniclaviger_data::signer::SignerSocketPath;

pub(super) const SIGNER_SOCKET_HELP: &str = "  --signer-socket <path>          execute-only Unix signer socket (overrides UNICLAVIGER_SIGNER_SOCKET)";

/// Remove every `--signer-socket <path>` pair from argv, validating the path
/// syntax (absolute, <=107 bytes, no whitespace/NUL) and rejecting duplicate
/// or missing values. Other options and their separate values are preserved
/// verbatim for the command-specific parser.
pub(super) fn extract_signer_socket(
    argv: &[String],
    option_takes_value: impl Fn(&str) -> bool,
) -> Result<(Vec<String>, Option<SignerSocketPath>), &'static str> {
    let mut residual = Vec::with_capacity(argv.len());
    let mut flag_socket: Option<SignerSocketPath> = None;
    let mut index = 0usize;
    while index < argv.len() {
        let arg = &argv[index];
        if arg == "--signer-socket" {
            if flag_socket.is_some() {
                return Err("duplicate option");
            }
            let Some(value) = argv.get(index + 1) else {
                return Err("missing signer socket path");
            };
            match SignerSocketPath::parse(value) {
                Ok(socket) => flag_socket = Some(socket),
                Err(_) => return Err("invalid signer socket path"),
            }
            index += 2;
            continue;
        }
        residual.push(arg.clone());
        index += 1;
        if option_takes_value(arg) && index < argv.len() {
            residual.push(argv[index].clone());
            index += 1;
        }
    }
    Ok((residual, flag_socket))
}

/// Resolve the execute-only signer socket. `flag` has already been syntax
/// checked by [`extract_signer_socket`]. Non-execute modes ignore both the
/// flag and a possibly invalid environment value and return `None`.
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

    fn takes_value(arg: &str) -> bool {
        matches!(arg, "--wallet" | "--amount" | "--confirm-digest")
    }

    #[test]
    fn flag_is_extracted_and_validated_before_command_parsing() {
        let argv: Vec<String> = [
            "--amount",
            "1",
            "--signer-socket",
            "/tmp/sign.sock",
            "--wallet",
            "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r",
        ]
        .iter()
        .map(|value| value.to_string())
        .collect();
        let (residual, socket) = extract_signer_socket(&argv, takes_value).unwrap();
        assert_eq!(
            residual,
            vec![
                "--amount".to_string(),
                "1".to_string(),
                "--wallet".to_string(),
                "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r".to_string(),
            ]
        );
        assert_eq!(socket.unwrap().as_str(), "/tmp/sign.sock");
    }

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
