//! Profile-bound EVM RPC task and its one-call state machine.
//!
//! Every operation validates the profile-bound request locally before
//! dispatching one JSON-RPC POST through the injected transport. Wrong chain
//! id, HTTP 429 rate limiting, server errors, transport failures and malformed
//! responses terminate with fixed result classes while preserving both the
//! affected network (`chain`) and the progress stage last reached. No wait,
//! retry, polling, signing, endpoint fallback or arbitrary contract call state
//! exists here. Plugins return only these typed result classes, never a
//! control retryable decision; the Host retry table selects retry versus stop.

use serde_json::{Value, json};
use uniclaviger_data::bridge::{
    BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS, BridgeChain,
    BridgeSimulationDiagnosticCategory, BridgeSimulationDiagnostics, EvmAddress, EvmTransactionHash,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{SafeError, SafeErrorCode};
use uniclaviger_kernel::machine;

use crate::allowance::{AllowanceObservation, decode_allowance_result};
use crate::calldata::{build_allowance_call, validate_call_parts};
use crate::encode::{
    VerifyAndFreezeInput, VerifyAndFreezeTask, encode_hex_prefixed, parse_hex_quantity_u64,
    parse_hex_quantity_u128,
};
use crate::endpoint::ResolvedEndpoint;
use crate::nonce_gas::EvmFeeQuote;
use crate::receipt::{
    EvmReceipt, ParseReceiptInput, ParseReceiptOutcome, ParseReceiptTask,
};
use crate::{
    EvmError, EvmErrorDetail, EvmHttpRequest, EvmHttpResponse, EvmProfile, EvmRpcTransport,
    EvmTransportError,
};

const RPC_ID: u64 = 1;

machine! {
    /// One profile-bound EVM JSON-RPC call: validate locally -> dispatch ->
    /// receive -> decode/check -> terminal. Rate limits, wrong chain id and
    /// transport failures terminate without fallback or retry.
    pub evm_rpc_flow {
        initial: Accepted;
        states { Accepted, Validating, Dispatching, Receiving, Decoding, Finalizing }
        terminal {
            Complete, InvalidRequest, UnsupportedNetwork, ProfileMismatch,
            EndpointRejected, EndpointProfileMismatch, WrongNetwork, RateLimited,
            ServerError, TimedOut, ConnectionFailed, ConnectionReset, HttpRejected,
            JsonRpcError, MalformedResponse, Refused, Failed
        }
        events {
            Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
            EndpointInvalid, EndpointProfileInvalid,
            Dispatch, Refuse, TransportTimeout, TransportFailed, TransportReset,
            Receive, HttpRateLimited, HttpServerFailed, HttpRefused,
            DecodeOk, DecodeFailed, ChainMismatch,
            ReachComplete, ReachInvalidRequest, ReachUnsupported,
            ReachProfileMismatch, ReachEndpointRejected,
            ReachEndpointProfileMismatch, ReachWrongNetwork, ReachRateLimited,
            ReachServerError, ReachTimedOut, ReachConnectionFailed,
            ReachConnectionReset, ReachHttpRejected, ReachJsonRpcError,
            ReachMalformed, ReachRefused, ReachFailed
        }
        open {}
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                RequestValid => Dispatching,
                RequestInvalid => Finalizing,
                Unsupported => Finalizing,
                ProfileInvalid => Finalizing,
                EndpointInvalid => Finalizing,
                EndpointProfileInvalid => Finalizing,
            }
            Dispatching {
                Dispatch => Receiving,
                Refuse => Finalizing,
                TransportTimeout => Finalizing,
                TransportFailed => Finalizing,
                TransportReset => Finalizing,
            }
            Receiving {
                Receive => Decoding,
                HttpRateLimited => Finalizing,
                HttpServerFailed => Finalizing,
                HttpRefused => Finalizing,
            }
            Decoding {
                DecodeOk => Finalizing,
                DecodeFailed => Finalizing,
                ChainMismatch => Finalizing,
            }
            Finalizing {
                ReachComplete => Complete,
                ReachInvalidRequest => InvalidRequest,
                ReachUnsupported => UnsupportedNetwork,
                ReachProfileMismatch => ProfileMismatch,
                ReachEndpointRejected => EndpointRejected,
                ReachEndpointProfileMismatch => EndpointProfileMismatch,
                ReachWrongNetwork => WrongNetwork,
                ReachRateLimited => RateLimited,
                ReachServerError => ServerError,
                ReachTimedOut => TimedOut,
                ReachConnectionFailed => ConnectionFailed,
                ReachConnectionReset => ConnectionReset,
                ReachHttpRejected => HttpRejected,
                ReachJsonRpcError => JsonRpcError,
                ReachMalformed => MalformedResponse,
                ReachRefused => Refused,
                ReachFailed => Failed,
            }
        }
        reject {
            Accepted {
                RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk,
                DecodeFailed, ChainMismatch, ReachComplete, ReachInvalidRequest,
                ReachUnsupported, ReachProfileMismatch, ReachEndpointRejected,
                ReachEndpointProfileMismatch, ReachWrongNetwork, ReachRateLimited,
                ReachServerError, ReachTimedOut, ReachConnectionFailed,
                ReachConnectionReset, ReachHttpRejected, ReachJsonRpcError,
                ReachMalformed, ReachRefused, ReachFailed
            }
            Validating {
                Accept, Dispatch, Refuse, TransportTimeout, TransportFailed,
                TransportReset, Receive, HttpRateLimited, HttpServerFailed,
                HttpRefused, DecodeOk, DecodeFailed, ChainMismatch, ReachComplete,
                ReachInvalidRequest, ReachUnsupported, ReachProfileMismatch,
                ReachEndpointRejected, ReachEndpointProfileMismatch,
                ReachWrongNetwork, ReachRateLimited, ReachServerError,
                ReachTimedOut, ReachConnectionFailed, ReachConnectionReset,
                ReachHttpRejected, ReachJsonRpcError, ReachMalformed,
                ReachRefused, ReachFailed
            }
            Dispatching {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Receive, HttpRateLimited,
                HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
                ChainMismatch, ReachComplete, ReachInvalidRequest, ReachUnsupported,
                ReachProfileMismatch, ReachEndpointRejected,
                ReachEndpointProfileMismatch, ReachWrongNetwork, ReachRateLimited,
                ReachServerError, ReachTimedOut, ReachConnectionFailed,
                ReachConnectionReset, ReachHttpRejected, ReachJsonRpcError,
                ReachMalformed, ReachRefused, ReachFailed
            }
            Receiving {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, DecodeOk,
                DecodeFailed, ChainMismatch, ReachComplete, ReachInvalidRequest,
                ReachUnsupported, ReachProfileMismatch, ReachEndpointRejected,
                ReachEndpointProfileMismatch, ReachWrongNetwork, ReachRateLimited,
                ReachServerError, ReachTimedOut, ReachConnectionFailed,
                ReachConnectionReset, ReachHttpRejected, ReachJsonRpcError,
                ReachMalformed, ReachRefused, ReachFailed
            }
            Decoding {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, ReachComplete,
                ReachInvalidRequest, ReachUnsupported, ReachProfileMismatch,
                ReachEndpointRejected, ReachEndpointProfileMismatch,
                ReachWrongNetwork, ReachRateLimited, ReachServerError,
                ReachTimedOut, ReachConnectionFailed, ReachConnectionReset,
                ReachHttpRejected, ReachJsonRpcError, ReachMalformed,
                ReachRefused, ReachFailed
            }
            Finalizing {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk,
                DecodeFailed, ChainMismatch
            }
        }
    }
}

machine! {
    /// ReadAllowance operation: one profile-bound `eth_call` allowance read
    /// with the designated CCTP spender. Local validation happens before any
    /// dispatch; transport, HTTP, JSON-RPC, decode and result-class failures
    /// terminate with the existing typed classification. Every other cell is
    /// an explicit reject returning `None` with no self-loop.
    pub read_allowance_flow {
        initial: Accepted;
        states { Accepted, Validating, Dispatching, Receiving, Decoding, Finalizing }
        terminal { Allowance, WrongNetwork, RateLimited, Unavailable, Refused, Malformed, Failed }
        events {
            Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
            EndpointInvalid, EndpointProfileInvalid,
            Dispatch, Refuse, TransportTimeout, TransportFailed, TransportReset,
            Receive, HttpRateLimited, HttpServerFailed, HttpRefused,
            DecodeOk, DecodeFailed, ChainMismatch,
            ReachAllowance, ReachWrongNetwork, ReachRateLimited,
            ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
        }
        open {}
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                RequestValid => Dispatching,
                RequestInvalid => Finalizing,
                Unsupported => Finalizing,
                ProfileInvalid => Finalizing,
                EndpointInvalid => Finalizing,
                EndpointProfileInvalid => Finalizing,
            }
            Dispatching {
                Dispatch => Receiving,
                Refuse => Finalizing,
                TransportTimeout => Finalizing,
                TransportFailed => Finalizing,
                TransportReset => Finalizing,
            }
            Receiving {
                Receive => Decoding,
                HttpRateLimited => Finalizing,
                HttpServerFailed => Finalizing,
                HttpRefused => Finalizing,
            }
            Decoding {
                DecodeOk => Finalizing,
                DecodeFailed => Finalizing,
                ChainMismatch => Finalizing,
            }
            Finalizing {
                ReachAllowance => Allowance,
                ReachWrongNetwork => WrongNetwork,
                ReachRateLimited => RateLimited,
                ReachUnavailable => Unavailable,
                ReachRefused => Refused,
                ReachMalformed => Malformed,
                ReachFailed => Failed,
            }
        }
        reject {
            Accepted {
                RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk,
                DecodeFailed, ChainMismatch, ReachAllowance, ReachWrongNetwork,
                ReachRateLimited, ReachUnavailable, ReachRefused, ReachMalformed,
                ReachFailed
            }
            Validating {
                Accept, Dispatch, Refuse, TransportTimeout, TransportFailed,
                TransportReset, Receive, HttpRateLimited, HttpServerFailed,
                HttpRefused, DecodeOk, DecodeFailed, ChainMismatch, ReachAllowance,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable,
                ReachRefused, ReachMalformed, ReachFailed
            }
            Dispatching {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Receive, HttpRateLimited,
                HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
                ChainMismatch, ReachAllowance, ReachWrongNetwork, ReachRateLimited,
                ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
            }
            Receiving {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, DecodeOk,
                DecodeFailed, ChainMismatch, ReachAllowance, ReachWrongNetwork,
                ReachRateLimited, ReachUnavailable, ReachRefused, ReachMalformed,
                ReachFailed
            }
            Decoding {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, ReachAllowance,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable,
                ReachRefused, ReachMalformed, ReachFailed
            }
            Finalizing {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk,
                DecodeFailed, ChainMismatch
            }
        }
    }
}

machine! {
    /// VerifyNetwork operation: one profile-bound `eth_chainId` exchange answering the observed chain id or wrong-chain/rate-limit/RPC refusal. Local validation happens before any dispatch; every other cell is an explicit reject returning `None` with no self-loop.
    pub verify_network_flow {
        initial: Accepted;
        states { Accepted, Validating, Dispatching, Receiving, Decoding, Finalizing }
        terminal { Network, WrongNetwork, RateLimited, Unavailable, Refused, Malformed, Failed }
        events {
            Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
            EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
            TransportTimeout, TransportFailed, TransportReset, Receive,
            HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
            ChainMismatch, ReachNetwork, ReachWrongNetwork, ReachRateLimited,
            ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
        }
        open {}
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                RequestValid => Dispatching,
                RequestInvalid => Finalizing,
                Unsupported => Finalizing,
                ProfileInvalid => Finalizing,
                EndpointInvalid => Finalizing,
                EndpointProfileInvalid => Finalizing,
            }
            Dispatching {
                Dispatch => Receiving,
                Refuse => Finalizing,
                TransportTimeout => Finalizing,
                TransportFailed => Finalizing,
                TransportReset => Finalizing,
            }
            Receiving {
                Receive => Decoding,
                HttpRateLimited => Finalizing,
                HttpServerFailed => Finalizing,
                HttpRefused => Finalizing,
            }
            Decoding {
                DecodeOk => Finalizing,
                DecodeFailed => Finalizing,
                ChainMismatch => Finalizing,
            }
            Finalizing {
                ReachNetwork => Network,
                ReachWrongNetwork => WrongNetwork,
                ReachRateLimited => RateLimited,
                ReachUnavailable => Unavailable,
                ReachRefused => Refused,
                ReachMalformed => Malformed,
                ReachFailed => Failed,
            }
        }
        reject {
            Accepted {
                RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
                ChainMismatch, ReachNetwork, ReachWrongNetwork, ReachRateLimited,
                ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
            }
            Validating {
                Accept, Dispatch, Refuse, TransportTimeout, TransportFailed,
                TransportReset, Receive, HttpRateLimited, HttpServerFailed,
                HttpRefused, DecodeOk, DecodeFailed, ChainMismatch, ReachNetwork,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable, ReachRefused,
                ReachMalformed, ReachFailed
            }
            Dispatching {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Receive, HttpRateLimited,
                HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed, ChainMismatch,
                ReachNetwork, ReachWrongNetwork, ReachRateLimited, ReachUnavailable,
                ReachRefused, ReachMalformed, ReachFailed
            }
            Receiving {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, DecodeOk,
                DecodeFailed, ChainMismatch, ReachNetwork, ReachWrongNetwork,
                ReachRateLimited, ReachUnavailable, ReachRefused, ReachMalformed,
                ReachFailed
            }
            Decoding {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, ReachNetwork,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable, ReachRefused,
                ReachMalformed, ReachFailed
            }
            Finalizing {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
                ChainMismatch
            }
        }
    }
}

machine! {
    /// ReadNonce operation: one profile-bound pending-nonce exchange answering the account nonce or wrong-chain/rate-limit/RPC refusal. Local validation happens before any dispatch; every other cell is an explicit reject returning `None` with no self-loop.
    pub read_nonce_flow {
        initial: Accepted;
        states { Accepted, Validating, Dispatching, Receiving, Decoding, Finalizing }
        terminal { Nonce, WrongNetwork, RateLimited, Unavailable, Refused, Malformed, Failed }
        events {
            Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
            EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
            TransportTimeout, TransportFailed, TransportReset, Receive,
            HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
            ChainMismatch, ReachNonce, ReachWrongNetwork, ReachRateLimited,
            ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
        }
        open {}
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                RequestValid => Dispatching,
                RequestInvalid => Finalizing,
                Unsupported => Finalizing,
                ProfileInvalid => Finalizing,
                EndpointInvalid => Finalizing,
                EndpointProfileInvalid => Finalizing,
            }
            Dispatching {
                Dispatch => Receiving,
                Refuse => Finalizing,
                TransportTimeout => Finalizing,
                TransportFailed => Finalizing,
                TransportReset => Finalizing,
            }
            Receiving {
                Receive => Decoding,
                HttpRateLimited => Finalizing,
                HttpServerFailed => Finalizing,
                HttpRefused => Finalizing,
            }
            Decoding {
                DecodeOk => Finalizing,
                DecodeFailed => Finalizing,
                ChainMismatch => Finalizing,
            }
            Finalizing {
                ReachNonce => Nonce,
                ReachWrongNetwork => WrongNetwork,
                ReachRateLimited => RateLimited,
                ReachUnavailable => Unavailable,
                ReachRefused => Refused,
                ReachMalformed => Malformed,
                ReachFailed => Failed,
            }
        }
        reject {
            Accepted {
                RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
                ChainMismatch, ReachNonce, ReachWrongNetwork, ReachRateLimited,
                ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
            }
            Validating {
                Accept, Dispatch, Refuse, TransportTimeout, TransportFailed,
                TransportReset, Receive, HttpRateLimited, HttpServerFailed,
                HttpRefused, DecodeOk, DecodeFailed, ChainMismatch, ReachNonce,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable, ReachRefused,
                ReachMalformed, ReachFailed
            }
            Dispatching {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Receive, HttpRateLimited,
                HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed, ChainMismatch,
                ReachNonce, ReachWrongNetwork, ReachRateLimited, ReachUnavailable,
                ReachRefused, ReachMalformed, ReachFailed
            }
            Receiving {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, DecodeOk,
                DecodeFailed, ChainMismatch, ReachNonce, ReachWrongNetwork,
                ReachRateLimited, ReachUnavailable, ReachRefused, ReachMalformed,
                ReachFailed
            }
            Decoding {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, ReachNonce,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable, ReachRefused,
                ReachMalformed, ReachFailed
            }
            Finalizing {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
                ChainMismatch
            }
        }
    }
}

machine! {
    /// EstimateGas operation: one profile-bound gas estimate exchange for one fixed allowed bridge call, answering the estimate or wrong-chain/rate-limit/refusal. Local validation happens before any dispatch; every other cell is an explicit reject returning `None` with no self-loop.
    pub estimate_gas_flow {
        initial: Accepted;
        states { Accepted, Validating, Dispatching, Receiving, Decoding, Finalizing }
        terminal { Estimate, WrongNetwork, RateLimited, Unavailable, Refused, Malformed, Failed }
        events {
            Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
            EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
            TransportTimeout, TransportFailed, TransportReset, Receive,
            HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
            ChainMismatch, ReachEstimate, ReachWrongNetwork, ReachRateLimited,
            ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
        }
        open {}
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                RequestValid => Dispatching,
                RequestInvalid => Finalizing,
                Unsupported => Finalizing,
                ProfileInvalid => Finalizing,
                EndpointInvalid => Finalizing,
                EndpointProfileInvalid => Finalizing,
            }
            Dispatching {
                Dispatch => Receiving,
                Refuse => Finalizing,
                TransportTimeout => Finalizing,
                TransportFailed => Finalizing,
                TransportReset => Finalizing,
            }
            Receiving {
                Receive => Decoding,
                HttpRateLimited => Finalizing,
                HttpServerFailed => Finalizing,
                HttpRefused => Finalizing,
            }
            Decoding {
                DecodeOk => Finalizing,
                DecodeFailed => Finalizing,
                ChainMismatch => Finalizing,
            }
            Finalizing {
                ReachEstimate => Estimate,
                ReachWrongNetwork => WrongNetwork,
                ReachRateLimited => RateLimited,
                ReachUnavailable => Unavailable,
                ReachRefused => Refused,
                ReachMalformed => Malformed,
                ReachFailed => Failed,
            }
        }
        reject {
            Accepted {
                RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
                ChainMismatch, ReachEstimate, ReachWrongNetwork, ReachRateLimited,
                ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
            }
            Validating {
                Accept, Dispatch, Refuse, TransportTimeout, TransportFailed,
                TransportReset, Receive, HttpRateLimited, HttpServerFailed,
                HttpRefused, DecodeOk, DecodeFailed, ChainMismatch, ReachEstimate,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable, ReachRefused,
                ReachMalformed, ReachFailed
            }
            Dispatching {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Receive, HttpRateLimited,
                HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed, ChainMismatch,
                ReachEstimate, ReachWrongNetwork, ReachRateLimited, ReachUnavailable,
                ReachRefused, ReachMalformed, ReachFailed
            }
            Receiving {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, DecodeOk,
                DecodeFailed, ChainMismatch, ReachEstimate, ReachWrongNetwork,
                ReachRateLimited, ReachUnavailable, ReachRefused, ReachMalformed,
                ReachFailed
            }
            Decoding {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, ReachEstimate,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable, ReachRefused,
                ReachMalformed, ReachFailed
            }
            Finalizing {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
                ChainMismatch
            }
        }
    }
}

machine! {
    /// ReadFeeQuote operation: read the latest block base fee and priority fee and apply EIP-1559 headroom (`maxFeePerGas = 2 * baseFee + priorityFee`) without hand defaults or duplicate base-fee checks. Transport, HTTP, JSON-RPC and decode failures terminate with the original typed classification; every other cell is an explicit reject returning `None` with no self-loop.
    pub read_fee_quote_flow {
        initial: Accepted;
        states { Accepted, Validating, DispatchingBase, ReceivingBase, DecodingBase, DispatchingPriority, ReceivingPriority, DecodingPriority, Finalizing }
        terminal { Fee, WrongNetwork, RateLimited, Unavailable, Refused, Malformed, Failed }
        events {
            Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
            EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
            TransportTimeout, TransportFailed, TransportReset, Receive,
            HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
            ChainMismatch, ReachFee, ReachWrongNetwork, ReachRateLimited,
            ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
        }
        open {}
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                RequestValid => DispatchingBase,
                RequestInvalid => Finalizing,
                Unsupported => Finalizing,
                ProfileInvalid => Finalizing,
                EndpointInvalid => Finalizing,
                EndpointProfileInvalid => Finalizing,
            }
            DispatchingBase {
                Dispatch => ReceivingBase,
                Refuse => Finalizing,
                TransportTimeout => Finalizing,
                TransportFailed => Finalizing,
                TransportReset => Finalizing,
            }
            ReceivingBase {
                Receive => DecodingBase,
                HttpRateLimited => Finalizing,
                HttpServerFailed => Finalizing,
                HttpRefused => Finalizing,
            }
            DecodingBase {
                DecodeOk => DispatchingPriority,
                DecodeFailed => Finalizing,
                ChainMismatch => Finalizing,
            }
            DispatchingPriority {
                Dispatch => ReceivingPriority,
                Refuse => Finalizing,
                TransportTimeout => Finalizing,
                TransportFailed => Finalizing,
                TransportReset => Finalizing,
            }
            ReceivingPriority {
                Receive => DecodingPriority,
                HttpRateLimited => Finalizing,
                HttpServerFailed => Finalizing,
                HttpRefused => Finalizing,
            }
            DecodingPriority {
                DecodeOk => Finalizing,
                DecodeFailed => Finalizing,
                ChainMismatch => Finalizing,
            }
            Finalizing {
                ReachFee => Fee,
                ReachWrongNetwork => WrongNetwork,
                ReachRateLimited => RateLimited,
                ReachUnavailable => Unavailable,
                ReachRefused => Refused,
                ReachMalformed => Malformed,
                ReachFailed => Failed,
            }
        }
        reject {
            Accepted {
                RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
                ChainMismatch, ReachFee, ReachWrongNetwork, ReachRateLimited,
                ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
            }
            Validating {
                Accept, Dispatch, Refuse, TransportTimeout, TransportFailed,
                TransportReset, Receive, HttpRateLimited, HttpServerFailed,
                HttpRefused, DecodeOk, DecodeFailed, ChainMismatch, ReachFee,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable, ReachRefused,
                ReachMalformed, ReachFailed
            }
            DispatchingBase {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Receive, HttpRateLimited,
                HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed, ChainMismatch,
                ReachFee, ReachWrongNetwork, ReachRateLimited, ReachUnavailable,
                ReachRefused, ReachMalformed, ReachFailed
            }
            ReceivingBase {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, DecodeOk,
                DecodeFailed, ChainMismatch, ReachFee, ReachWrongNetwork,
                ReachRateLimited, ReachUnavailable, ReachRefused, ReachMalformed,
                ReachFailed
            }
            DecodingBase {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, ReachFee,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable, ReachRefused,
                ReachMalformed, ReachFailed
            }
            DispatchingPriority {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Receive, HttpRateLimited,
                HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed, ChainMismatch,
                ReachFee, ReachWrongNetwork, ReachRateLimited, ReachUnavailable,
                ReachRefused, ReachMalformed, ReachFailed
            }
            ReceivingPriority {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, DecodeOk,
                DecodeFailed, ChainMismatch, ReachFee, ReachWrongNetwork,
                ReachRateLimited, ReachUnavailable, ReachRefused, ReachMalformed,
                ReachFailed
            }
            DecodingPriority {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, ReachFee,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable, ReachRefused,
                ReachMalformed, ReachFailed
            }
            Finalizing {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed,
                ChainMismatch
            }
        }
    }
}

machine! {
    /// SubmitRaw operation: one profile-bound `eth_sendRawTransaction`
    /// exchange of the exact frozen signed bytes. Local profile/call
    /// validation happens before any dispatch; accepted hash, definite
    /// rejection and possibly-sent ambiguity terminate as named outcomes.
    /// Every other cell is an explicit reject returning `None` with no
    /// self-loop.
    pub submit_raw_flow {
        initial: Requested;
        states { Requested, Submitting }
        terminal { Accepted, Rejected, PossiblySent }
        events { Begin, Accepted, Rejected, PossiblySent }
        open {}
        transitions {
            Requested {
                Begin => Submitting,
            }
            Submitting {
                Accepted => Accepted,
                Rejected => Rejected,
                PossiblySent => PossiblySent,
            }
        }
        reject {
            Requested { Accepted, Rejected, PossiblySent }
            Submitting { Begin }
        }
    }
}

machine! {
    /// ReadReceipt operation: one profile-bound `eth_getTransactionReceipt`
    /// exchange strictly parses the receipt and verifies the returned
    /// transaction hash matches the requested one. Transport, HTTP, JSON-RPC,
    /// parse and mismatch failures terminate with the original typed
    /// classification. Every other cell is an explicit reject returning `None`
    /// with no self-loop.
    pub read_receipt_flow {
        initial: Accepted;
        states { Accepted, Validating, Dispatching, Receiving, Decoding, Finalizing }
        terminal { Receipt, WrongNetwork, RateLimited, Unavailable, Refused, Malformed, Failed }
        events {
            Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
            EndpointInvalid, EndpointProfileInvalid,
            Dispatch, Refuse, TransportTimeout, TransportFailed, TransportReset,
            Receive, HttpRateLimited, HttpServerFailed, HttpRefused,
            DecodeOk, DecodeFailed, ChainMismatch,
            ReachReceipt, ReachWrongNetwork, ReachRateLimited,
            ReachUnavailable, ReachRefused, ReachMalformed, ReachFailed
        }
        open {}
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                RequestValid => Dispatching,
                RequestInvalid => Finalizing,
                Unsupported => Finalizing,
                ProfileInvalid => Finalizing,
                EndpointInvalid => Finalizing,
                EndpointProfileInvalid => Finalizing,
            }
            Dispatching {
                Dispatch => Receiving,
                Refuse => Finalizing,
                TransportTimeout => Finalizing,
                TransportFailed => Finalizing,
                TransportReset => Finalizing,
            }
            Receiving {
                Receive => Decoding,
                HttpRateLimited => Finalizing,
                HttpServerFailed => Finalizing,
                HttpRefused => Finalizing,
            }
            Decoding {
                DecodeOk => Finalizing,
                DecodeFailed => Finalizing,
                ChainMismatch => Finalizing,
            }
            Finalizing {
                ReachReceipt => Receipt,
                ReachWrongNetwork => WrongNetwork,
                ReachRateLimited => RateLimited,
                ReachUnavailable => Unavailable,
                ReachRefused => Refused,
                ReachMalformed => Malformed,
                ReachFailed => Failed,
            }
        }
        reject {
            Accepted {
                RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk,
                DecodeFailed, ChainMismatch, ReachReceipt, ReachWrongNetwork,
                ReachRateLimited, ReachUnavailable, ReachRefused, ReachMalformed,
                ReachFailed
            }
            Validating {
                Accept, Dispatch, Refuse, TransportTimeout, TransportFailed,
                TransportReset, Receive, HttpRateLimited, HttpServerFailed,
                HttpRefused, DecodeOk, DecodeFailed, ChainMismatch, ReachReceipt,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable,
                ReachRefused, ReachMalformed, ReachFailed
            }
            Dispatching {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Receive, HttpRateLimited,
                HttpServerFailed, HttpRefused, DecodeOk, DecodeFailed, ChainMismatch,
                ReachReceipt, ReachWrongNetwork, ReachRateLimited, ReachUnavailable,
                ReachRefused, ReachMalformed, ReachFailed
            }
            Receiving {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, DecodeOk,
                DecodeFailed, ChainMismatch, ReachReceipt, ReachWrongNetwork,
                ReachRateLimited, ReachUnavailable, ReachRefused, ReachMalformed,
                ReachFailed
            }
            Decoding {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, ReachReceipt,
                ReachWrongNetwork, ReachRateLimited, ReachUnavailable, ReachRefused,
                ReachMalformed, ReachFailed
            }
            Finalizing {
                Accept, RequestValid, RequestInvalid, Unsupported, ProfileInvalid,
                EndpointInvalid, EndpointProfileInvalid, Dispatch, Refuse,
                TransportTimeout, TransportFailed, TransportReset, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, DecodeOk,
                DecodeFailed, ChainMismatch
            }
        }
    }
}

/// Terminal result classes for one profile-bound EVM RPC call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EvmResultClass {
    Complete,
    InvalidRequest,
    UnsupportedNetwork,
    ProfileMismatch,
    EndpointRejected,
    EndpointProfileMismatch,
    WrongNetwork,
    RateLimited,
    ServerError,
    TimedOut,
    ConnectionFailed,
    ConnectionReset,
    HttpRejected,
    JsonRpcError,
    MalformedResponse,
    Refused,
    Failed,
}

impl EvmResultClass {
    pub fn terminal_state(self) -> evm_rpc_flow::State {
        match self {
            Self::Complete => evm_rpc_flow::State::Complete,
            Self::InvalidRequest => evm_rpc_flow::State::InvalidRequest,
            Self::UnsupportedNetwork => evm_rpc_flow::State::UnsupportedNetwork,
            Self::ProfileMismatch => evm_rpc_flow::State::ProfileMismatch,
            Self::EndpointRejected => evm_rpc_flow::State::EndpointRejected,
            Self::EndpointProfileMismatch => evm_rpc_flow::State::EndpointProfileMismatch,
            Self::WrongNetwork => evm_rpc_flow::State::WrongNetwork,
            Self::RateLimited => evm_rpc_flow::State::RateLimited,
            Self::ServerError => evm_rpc_flow::State::ServerError,
            Self::TimedOut => evm_rpc_flow::State::TimedOut,
            Self::ConnectionFailed => evm_rpc_flow::State::ConnectionFailed,
            Self::ConnectionReset => evm_rpc_flow::State::ConnectionReset,
            Self::HttpRejected => evm_rpc_flow::State::HttpRejected,
            Self::JsonRpcError => evm_rpc_flow::State::JsonRpcError,
            Self::MalformedResponse => evm_rpc_flow::State::MalformedResponse,
            Self::Refused => evm_rpc_flow::State::Refused,
            Self::Failed => evm_rpc_flow::State::Failed,
        }
    }

    pub fn from_terminal(state: evm_rpc_flow::State) -> Option<Self> {
        match state {
            evm_rpc_flow::State::Complete => Some(Self::Complete),
            evm_rpc_flow::State::InvalidRequest => Some(Self::InvalidRequest),
            evm_rpc_flow::State::UnsupportedNetwork => Some(Self::UnsupportedNetwork),
            evm_rpc_flow::State::ProfileMismatch => Some(Self::ProfileMismatch),
            evm_rpc_flow::State::EndpointRejected => Some(Self::EndpointRejected),
            evm_rpc_flow::State::EndpointProfileMismatch => Some(Self::EndpointProfileMismatch),
            evm_rpc_flow::State::WrongNetwork => Some(Self::WrongNetwork),
            evm_rpc_flow::State::RateLimited => Some(Self::RateLimited),
            evm_rpc_flow::State::ServerError => Some(Self::ServerError),
            evm_rpc_flow::State::TimedOut => Some(Self::TimedOut),
            evm_rpc_flow::State::ConnectionFailed => Some(Self::ConnectionFailed),
            evm_rpc_flow::State::ConnectionReset => Some(Self::ConnectionReset),
            evm_rpc_flow::State::HttpRejected => Some(Self::HttpRejected),
            evm_rpc_flow::State::JsonRpcError => Some(Self::JsonRpcError),
            evm_rpc_flow::State::MalformedResponse => Some(Self::MalformedResponse),
            evm_rpc_flow::State::Refused => Some(Self::Refused),
            evm_rpc_flow::State::Failed => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Farthest progress stage reached before the call terminated. Failures keep
/// the affected chain and this stage rather than discarding them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EvmProgress {
    Accepted,
    Validated,
    Dispatched,
    ResponseReceived,
    Decoded,
    ChainVerified,
    ReceiptParsed,
}

/// Outcome of one EVM RPC call. Success carries `result`; failure carries
/// `error`; both always carry the affected `chain` and `progress`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvmOutcome<T> {
    pub terminal: evm_rpc_flow::State,
    pub result_class: EvmResultClass,
    pub chain: BridgeChain,
    pub progress: EvmProgress,
    pub result: Option<T>,
    pub error: Option<EvmError>,
    pub error_detail: Option<EvmErrorDetail>,
}

/// Bounded bridge diagnostic projection owned by this EVM adapter. The Host
/// carries the projected `bridge-output/v1` diagnostics without re-judging
/// categories, messages, statuses or bounds.
pub trait EvmOutcomeDiagnostics {
    fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics>;
}

fn sanitize_diagnostic_text(raw: &str, max_chars: usize) -> Option<String> {
    let mut out = String::new();
    let mut pending_space = false;
    for token in raw.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let sensitive = token.contains("://")
            || token.contains('@')
            || token.contains('?')
            || token.contains('&')
            || token.contains('=')
            || lower.contains("authorization")
            || lower.contains("bearer");
        let token = if sensitive { "[redacted]" } else { token };
        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        if out.chars().count() >= max_chars {
            break;
        }
        let remaining = max_chars - out.chars().count();
        let piece: String = token
            .chars()
            .filter(|ch| !ch.is_control())
            .take(remaining)
            .collect();
        if !piece.is_empty() {
            out.push_str(&piece);
            pending_space = true;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn project_bridge_diagnostics(
    result_class: EvmResultClass,
    error: Option<EvmError>,
    detail: Option<&EvmErrorDetail>,
) -> Option<BridgeSimulationDiagnostics> {
    use BridgeSimulationDiagnosticCategory as C;
    if result_class == EvmResultClass::Complete {
        return None;
    }
    let (category, fallback) = match result_class {
        EvmResultClass::JsonRpcError => (C::RpcRejected, "EVM RPC rejected the request"),
        EvmResultClass::HttpRejected => (C::HttpRejected, "EVM RPC rejected the HTTP request"),
        EvmResultClass::RateLimited => (C::TransportError, "EVM RPC rate limited the request"),
        EvmResultClass::ServerError => (C::TransportError, "EVM RPC returned a server error"),
        EvmResultClass::TimedOut => (C::Timeout, "EVM RPC request timed out"),
        EvmResultClass::ConnectionFailed => (C::TransportError, "EVM RPC connection failed"),
        EvmResultClass::ConnectionReset => (C::TransportError, "EVM RPC connection reset"),
        EvmResultClass::MalformedResponse => {
            (C::MalformedResponse, "EVM RPC response was malformed")
        }
        EvmResultClass::InvalidRequest | EvmResultClass::Refused => {
            (C::LocalValidation, "EVM request failed local validation")
        }
        EvmResultClass::UnsupportedNetwork
        | EvmResultClass::ProfileMismatch
        | EvmResultClass::EndpointRejected
        | EvmResultClass::EndpointProfileMismatch
        | EvmResultClass::WrongNetwork => (
            C::Precondition,
            "EVM profile or endpoint precondition failed",
        ),
        _ => (C::Other, "EVM request failed"),
    };
    let message = detail
        .and_then(|value| value.message.as_deref())
        .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS))
        .or_else(|| sanitize_diagnostic_text(fallback, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS));
    let rpc_code = detail
        .and_then(|value| value.rpc_code)
        .or(match error {
            Some(EvmError::JsonRpcError { code }) => Some(code),
            _ => None,
        });
    let http_status = detail
        .and_then(|value| value.http_status)
        .or(match error {
            Some(EvmError::HttpRejected { status }) => Some(status),
            _ => None,
        });
    let mut diagnostics =
        BridgeSimulationDiagnostics::new(category, rpc_code, message, Vec::new(), None).ok()?;
    if let Some(status) = http_status {
        diagnostics = diagnostics.with_http_status(status);
    }
    if let Some(data) = detail
        .and_then(|value| value.data.as_deref())
        .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS))
    {
        diagnostics = diagnostics.with_rpc_error_data(data);
    }
    Some(diagnostics)
}

impl<T> EvmOutcomeDiagnostics for EvmOutcome<T> {
    fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics> {
        project_bridge_diagnostics(self.result_class, self.error, self.error_detail.as_ref())
    }
}

impl<T> EvmOutcome<T> {
    pub fn into_result(self) -> Result<T, EvmError> {
        match (self.result, self.error) {
            (Some(result), _) => Ok(result),
            (None, Some(error)) => Err(error),
            (None, None) => Err(EvmError::MalformedResponse),
        }
    }

    pub fn into_process_result(self) -> ProcessResult<T> {
        if let Some(result) = self.result {
            return ProcessResult::Completed(result);
        }
        let error = self.error.unwrap_or(EvmError::MalformedResponse);
        let safe = SafeError::new(safe_error_code(error), error.to_string());
        match error {
            EvmError::RateLimited
            | EvmError::ServerError
            | EvmError::TimedOut
            | EvmError::ConnectionFailed
            | EvmError::ConnectionReset
            | EvmError::HttpRejected { .. }
            | EvmError::JsonRpcError { .. } => ProcessResult::Unavailable(safe),
            EvmError::FeeUnavailable
            | EvmError::FeeBoundExceeded
            | EvmError::GasEstimateUnavailable
            | EvmError::NonceUnavailable
            | EvmError::MalformedResponse
            | EvmError::Failed => ProcessResult::Failed(safe),
            _ => ProcessResult::Refused(safe),
        }
    }
}

fn safe_error_code(error: EvmError) -> SafeErrorCode {
    match error {
        EvmError::UnsupportedNetwork
        | EvmError::ProfileMismatch
        | EvmError::WrongNetwork
        | EvmError::WrongAsset
        | EvmError::SpenderNotAllowed
        | EvmError::InfiniteApprovalNotAllowed
        | EvmError::UnsupportedCall => SafeErrorCode::UnsupportedSource,
        EvmError::TimedOut
        | EvmError::RateLimited
        | EvmError::ServerError
        | EvmError::ConnectionFailed
        | EvmError::ConnectionReset
        | EvmError::HttpRejected { .. }
        | EvmError::JsonRpcError { .. } => SafeErrorCode::SourceFailed,
        _ => SafeErrorCode::ContractViolation,
    }
}

fn step(state: evm_rpc_flow::State, event: evm_rpc_flow::Event) -> evm_rpc_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("evm_rpc_flow has no cell from {state:?} on {event:?}"))
}

fn reach_event(class: EvmResultClass) -> evm_rpc_flow::Event {
    match class {
        EvmResultClass::Complete => evm_rpc_flow::Event::ReachComplete,
        EvmResultClass::InvalidRequest => evm_rpc_flow::Event::ReachInvalidRequest,
        EvmResultClass::UnsupportedNetwork => evm_rpc_flow::Event::ReachUnsupported,
        EvmResultClass::ProfileMismatch => evm_rpc_flow::Event::ReachProfileMismatch,
        EvmResultClass::EndpointRejected => evm_rpc_flow::Event::ReachEndpointRejected,
        EvmResultClass::EndpointProfileMismatch => {
            evm_rpc_flow::Event::ReachEndpointProfileMismatch
        }
        EvmResultClass::WrongNetwork => evm_rpc_flow::Event::ReachWrongNetwork,
        EvmResultClass::RateLimited => evm_rpc_flow::Event::ReachRateLimited,
        EvmResultClass::ServerError => evm_rpc_flow::Event::ReachServerError,
        EvmResultClass::TimedOut => evm_rpc_flow::Event::ReachTimedOut,
        EvmResultClass::ConnectionFailed => evm_rpc_flow::Event::ReachConnectionFailed,
        EvmResultClass::ConnectionReset => evm_rpc_flow::Event::ReachConnectionReset,
        EvmResultClass::HttpRejected => evm_rpc_flow::Event::ReachHttpRejected,
        EvmResultClass::JsonRpcError => evm_rpc_flow::Event::ReachJsonRpcError,
        EvmResultClass::MalformedResponse => evm_rpc_flow::Event::ReachMalformed,
        EvmResultClass::Refused => evm_rpc_flow::Event::ReachRefused,
        EvmResultClass::Failed => evm_rpc_flow::Event::ReachFailed,
    }
}

fn class_for_error(error: EvmError) -> EvmResultClass {
    match error {
        EvmError::UnsupportedNetwork => EvmResultClass::UnsupportedNetwork,
        EvmError::InvalidRequest
        | EvmError::WrongAsset
        | EvmError::SpenderNotAllowed
        | EvmError::InfiniteApprovalNotAllowed
        | EvmError::InvalidAllowance
        | EvmError::UnsupportedCall
        | EvmError::InvalidCalldata
        | EvmError::InvalidSignature
        | EvmError::DecodeFailed
        | EvmError::TransactionMismatch
        | EvmError::ReceiptNotFound
        | EvmError::ReceiptReverted
        | EvmError::EventNotFound
        | EvmError::EventMismatch
        | EvmError::MultipleEvents
        | EvmError::Refused => EvmResultClass::Refused,
        EvmError::ProfileMismatch => EvmResultClass::ProfileMismatch,
        EvmError::EndpointRejected => EvmResultClass::EndpointRejected,
        EvmError::EndpointProfileMismatch | EvmError::EndpointSourceNotAllowed => {
            EvmResultClass::EndpointProfileMismatch
        }
        EvmError::WrongNetwork => EvmResultClass::WrongNetwork,
        EvmError::RateLimited => EvmResultClass::RateLimited,
        EvmError::ServerError => EvmResultClass::ServerError,
        EvmError::TimedOut => EvmResultClass::TimedOut,
        EvmError::ConnectionFailed => EvmResultClass::ConnectionFailed,
        EvmError::ConnectionReset => EvmResultClass::ConnectionReset,
        EvmError::HttpRejected { .. } => EvmResultClass::HttpRejected,
        EvmError::JsonRpcError { .. } => EvmResultClass::JsonRpcError,
        EvmError::MalformedResponse => EvmResultClass::MalformedResponse,
        EvmError::FeeUnavailable
        | EvmError::FeeBoundExceeded
        | EvmError::GasEstimateUnavailable
        | EvmError::NonceUnavailable
        | EvmError::Failed => EvmResultClass::Failed,
    }
}

fn validation_event(error: EvmError) -> evm_rpc_flow::Event {
    match error {
        EvmError::UnsupportedNetwork => evm_rpc_flow::Event::Unsupported,
        EvmError::ProfileMismatch => evm_rpc_flow::Event::ProfileInvalid,
        EvmError::EndpointRejected => evm_rpc_flow::Event::EndpointInvalid,
        EvmError::EndpointProfileMismatch | EvmError::EndpointSourceNotAllowed => {
            evm_rpc_flow::Event::EndpointProfileInvalid
        }
        _ => evm_rpc_flow::Event::RequestInvalid,
    }
}

fn finish<T>(
    finalizing: evm_rpc_flow::State,
    class: EvmResultClass,
    chain: BridgeChain,
    progress: EvmProgress,
    result: Option<T>,
    error: Option<EvmError>,
    error_detail: Option<EvmErrorDetail>,
) -> EvmOutcome<T> {
    let terminal = step(finalizing, reach_event(class));
    debug_assert_eq!(terminal, class.terminal_state());
    EvmOutcome {
        terminal,
        result_class: class,
        chain,
        progress,
        result,
        error,
        error_detail,
    }
}

/// Outcome of one ReadAllowance operation. Success carries the observation;
/// failure carries the original typed error detail; both keep the exact
/// result class, chain and progress for the Host retry table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadAllowanceOutcome {
    pub terminal: read_allowance_flow::State,
    pub result_class: EvmResultClass,
    pub chain: BridgeChain,
    pub progress: EvmProgress,
    pub result: Option<AllowanceObservation>,
    pub error: Option<EvmError>,
    pub error_detail: Option<EvmErrorDetail>,
}

impl EvmOutcomeDiagnostics for ReadAllowanceOutcome {
    fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics> {
        project_bridge_diagnostics(self.result_class, self.error, self.error_detail.as_ref())
    }
}

impl ReadAllowanceOutcome {
    pub fn terminal_state(&self) -> read_allowance_flow::State {
        self.terminal
    }

    pub fn into_result(self) -> Result<AllowanceObservation, EvmError> {
        match (self.result, self.error) {
            (Some(result), _) => Ok(result),
            (None, Some(error)) => Err(error),
            (None, None) => Err(EvmError::MalformedResponse),
        }
    }
}

fn read_allowance_step(
    state: read_allowance_flow::State,
    event: read_allowance_flow::Event,
) -> read_allowance_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!("read_allowance_flow has no cell from {state:?} on {event:?}")
    })
}

fn read_allowance_validation_event(error: EvmError) -> read_allowance_flow::Event {
    match error {
        EvmError::UnsupportedNetwork => read_allowance_flow::Event::Unsupported,
        EvmError::ProfileMismatch => read_allowance_flow::Event::ProfileInvalid,
        EvmError::EndpointRejected => read_allowance_flow::Event::EndpointInvalid,
        EvmError::EndpointProfileMismatch | EvmError::EndpointSourceNotAllowed => {
            read_allowance_flow::Event::EndpointProfileInvalid
        }
        _ => read_allowance_flow::Event::RequestInvalid,
    }
}

fn read_allowance_http_status(
    response: &EvmHttpResponse,
) -> Option<(read_allowance_flow::Event, EvmResultClass, EvmError)> {
    match response.status {
        200..=299 => None,
        429 => Some((
            read_allowance_flow::Event::HttpRateLimited,
            EvmResultClass::RateLimited,
            EvmError::RateLimited,
        )),
        500..=599 => Some((
            read_allowance_flow::Event::HttpServerFailed,
            EvmResultClass::ServerError,
            EvmError::ServerError,
        )),
        status => Some((
            read_allowance_flow::Event::HttpRefused,
            EvmResultClass::HttpRejected,
            EvmError::HttpRejected { status },
        )),
    }
}

fn read_allowance_reach(
    class: EvmResultClass,
) -> (read_allowance_flow::Event, read_allowance_flow::State) {
    use read_allowance_flow::{Event, State};
    match class {
        EvmResultClass::Complete => (Event::ReachAllowance, State::Allowance),
        EvmResultClass::UnsupportedNetwork
        | EvmResultClass::ProfileMismatch
        | EvmResultClass::WrongNetwork => (Event::ReachWrongNetwork, State::WrongNetwork),
        EvmResultClass::RateLimited => (Event::ReachRateLimited, State::RateLimited),
        EvmResultClass::ServerError
        | EvmResultClass::TimedOut
        | EvmResultClass::ConnectionFailed
        | EvmResultClass::ConnectionReset => (Event::ReachUnavailable, State::Unavailable),
        EvmResultClass::InvalidRequest
        | EvmResultClass::EndpointRejected
        | EvmResultClass::EndpointProfileMismatch
        | EvmResultClass::HttpRejected
        | EvmResultClass::JsonRpcError
        | EvmResultClass::Refused => (Event::ReachRefused, State::Refused),
        EvmResultClass::MalformedResponse => (Event::ReachMalformed, State::Malformed),
        EvmResultClass::Failed => (Event::ReachFailed, State::Failed),
    }
}

fn finish_read_allowance(
    finalizing: read_allowance_flow::State,
    class: EvmResultClass,
    chain: BridgeChain,
    progress: EvmProgress,
    result: Option<AllowanceObservation>,
    error: Option<EvmError>,
    error_detail: Option<EvmErrorDetail>,
) -> ReadAllowanceOutcome {
    let (reach, expected) = read_allowance_reach(class);
    let terminal = read_allowance_step(finalizing, reach);
    debug_assert_eq!(terminal, expected);
    ReadAllowanceOutcome {
        terminal,
        result_class: class,
        chain,
        progress,
        result,
        error,
        error_detail,
    }
}

const MAX_ERROR_DETAIL_CHARS: usize = 512;

fn bounded_error_text(text: &str) -> Option<String> {
    let clean: String = text
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_ERROR_DETAIL_CHARS)
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn local_validation_detail(error: EvmError) -> Option<EvmErrorDetail> {
    if matches!(
        error,
        EvmError::InvalidRequest
            | EvmError::InvalidSignature
            | EvmError::DecodeFailed
            | EvmError::UnsupportedCall
            | EvmError::InvalidCalldata
            | EvmError::ProfileMismatch
            | EvmError::WrongNetwork
            | EvmError::EndpointRejected
            | EvmError::EndpointProfileMismatch
            | EvmError::UnsupportedNetwork
            | EvmError::Refused
    ) {
        Some(EvmErrorDetail {
            message: Some(error.to_string()),
            ..EvmErrorDetail::default()
        })
    } else {
        None
    }
}

fn encode_request(method: &str, params: Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": RPC_ID,
        "method": method,
        "params": params,
    })
    .to_string()
}

/// The single public ReadAllowance operation handle: one closed machine
/// performs one `eth_call` allowance exchange over the profile-bound endpoint.
pub struct ReadAllowanceTask<'a> {
    transport: &'a dyn EvmRpcTransport,
    profile: &'static EvmProfile,
    endpoint: ResolvedEndpoint,
}

impl<'a> ReadAllowanceTask<'a> {
    pub fn new(
        transport: &'a dyn EvmRpcTransport,
        profile: &'static EvmProfile,
        endpoint: ResolvedEndpoint,
    ) -> Result<Self, EvmError> {
        endpoint.verify_profile(profile)?;
        Ok(Self {
            transport,
            profile,
            endpoint,
        })
    }

    pub fn profile(&self) -> &'static EvmProfile {
        self.profile
    }

    pub fn endpoint(&self) -> &ResolvedEndpoint {
        &self.endpoint
    }

    /// Read and decode the native USDC allowance for the designated spender.
    pub fn run(
        &self,
        owner: &EvmAddress,
        spender: &EvmAddress,
    ) -> ReadAllowanceOutcome {
        let profile = self.profile;
        let chain = profile.chain();
        let mut state = read_allowance_step(
            read_allowance_flow::State::Accepted,
            read_allowance_flow::Event::Accept,
        );
        let call = match build_allowance_call(profile, owner, spender) {
            Ok(call) => call,
            Err(error) => {
                state = read_allowance_step(state, read_allowance_validation_event(error));
                let class = class_for_error(error);
                return finish_read_allowance(
                    state,
                    class,
                    chain,
                    EvmProgress::Accepted,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        state = read_allowance_step(state, read_allowance_flow::Event::RequestValid);
        let params = json!([
            {
                "to": call.to().as_str(),
                "data": encode_hex_prefixed(call.data()),
            },
            "latest",
        ]);
        let request = EvmHttpRequest {
            url: self.endpoint.url().to_string(),
            body: encode_request("eth_call", params),
        };
        let response = match self.transport.post(&request) {
            Ok(response) => response,
            Err(error) => {
                let (event, class, mapped) = match error {
                    EvmTransportError::Timeout => (
                        read_allowance_flow::Event::TransportTimeout,
                        EvmResultClass::TimedOut,
                        EvmError::TimedOut,
                    ),
                    EvmTransportError::ConnectionFailed => (
                        read_allowance_flow::Event::TransportFailed,
                        EvmResultClass::ConnectionFailed,
                        EvmError::ConnectionFailed,
                    ),
                    EvmTransportError::ConnectionReset => (
                        read_allowance_flow::Event::TransportReset,
                        EvmResultClass::ConnectionReset,
                        EvmError::ConnectionReset,
                    ),
                };
                state = read_allowance_step(state, event);
                return finish_read_allowance(
                    state,
                    class,
                    chain,
                    EvmProgress::Dispatched,
                    None,
                    Some(mapped),
                    None,
                );
            }
        };
        state = read_allowance_step(state, read_allowance_flow::Event::Dispatch);
        let progress = EvmProgress::ResponseReceived;
        if let Some((event, class, error)) = read_allowance_http_status(&response) {
            state = read_allowance_step(state, event);
            let detail = EvmErrorDetail {
                rpc_code: None,
                http_status: Some(response.status),
                message: bounded_error_text(&response.body),
                data: None,
            };
            return finish_read_allowance(
                state,
                class,
                chain,
                progress,
                None,
                Some(error),
                Some(detail),
            );
        }
        state = read_allowance_step(state, read_allowance_flow::Event::Receive);
        let root: Value = match serde_json::from_str(&response.body) {
            Ok(root) => root,
            Err(_) => {
                state = read_allowance_step(state, read_allowance_flow::Event::DecodeFailed);
                return finish_read_allowance(
                    state,
                    EvmResultClass::MalformedResponse,
                    chain,
                    progress,
                    None,
                    Some(EvmError::MalformedResponse),
                    Some(EvmErrorDetail {
                        message: Some("RPC response is not valid JSON".to_string()),
                        ..EvmErrorDetail::default()
                    }),
                );
            }
        };
        let result = match extract_jsonrpc_result_detailed(&root) {
            Ok(result) => result,
            Err((error, detail)) => {
                state = read_allowance_step(state, read_allowance_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_read_allowance(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    detail,
                );
            }
        };
        let observation = match result.as_str().ok_or(EvmError::MalformedResponse).and_then(
            |text| {
                let allowance = decode_allowance_result(text)?;
                AllowanceObservation::new(profile, owner.clone(), spender.clone(), allowance)
            },
        ) {
            Ok(observation) => observation,
            Err(error) => {
                state = read_allowance_step(state, read_allowance_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_read_allowance(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        state = read_allowance_step(state, read_allowance_flow::Event::DecodeOk);
        finish_read_allowance(
            state,
            EvmResultClass::Complete,
            chain,
            EvmProgress::Decoded,
            Some(observation),
            None,
            None,
        )
    }
}

macro_rules! evm_operation_outcome {
    ($outcome:ident, $flow:ident, $success:ty) => {
        /// Outcome of one profile-bound EVM operation. Success carries the
        /// typed result; failure carries the original typed error detail; both
        /// keep the exact result class, chain and progress for the Host table.
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $outcome {
            pub terminal: $flow::State,
            pub result_class: EvmResultClass,
            pub chain: BridgeChain,
            pub progress: EvmProgress,
            pub result: Option<$success>,
            pub error: Option<EvmError>,
            pub error_detail: Option<EvmErrorDetail>,
        }

        impl $outcome {
            pub fn terminal_state(&self) -> $flow::State {
                self.terminal
            }

            pub fn into_result(self) -> Result<$success, EvmError> {
                match (self.result, self.error) {
                    (Some(result), _) => Ok(result),
                    (None, Some(error)) => Err(error),
                    (None, None) => Err(EvmError::MalformedResponse),
                }
            }
        }

        impl EvmOutcomeDiagnostics for $outcome {
            fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics> {
                project_bridge_diagnostics(
                    self.result_class,
                    self.error,
                    self.error_detail.as_ref(),
                )
            }
        }
    };
}

evm_operation_outcome!(VerifyNetworkOutcome, verify_network_flow, u64);
evm_operation_outcome!(ReadNonceOutcome, read_nonce_flow, u64);
evm_operation_outcome!(ReadFeeQuoteOutcome, read_fee_quote_flow, EvmFeeQuote);
evm_operation_outcome!(EstimateGasOutcome, estimate_gas_flow, u64);

macro_rules! evm_exchange_operation_helpers {
    (
        $flow:ident, $outcome:ident, $success:ty, $step:ident,
        $validation:ident, $http:ident, $reach:ident, $finish:ident,
        $success_event:ident, $success_state:ident
    ) => {
        fn $step(state: $flow::State, event: $flow::Event) -> $flow::State {
            state.step(event).unwrap_or_else(|| {
                panic!(
                    "{} has no cell from {:?} on {:?}",
                    stringify!($flow),
                    state,
                    event
                )
            })
        }

        #[allow(dead_code)]
        fn $validation(error: EvmError) -> $flow::Event {
            use $flow::Event;
            match error {
                EvmError::UnsupportedNetwork => Event::Unsupported,
                EvmError::ProfileMismatch => Event::ProfileInvalid,
                EvmError::EndpointRejected => Event::EndpointInvalid,
                EvmError::EndpointProfileMismatch | EvmError::EndpointSourceNotAllowed => {
                    Event::EndpointProfileInvalid
                }
                _ => Event::RequestInvalid,
            }
        }

        fn $http(
            response: &EvmHttpResponse,
        ) -> Option<($flow::Event, EvmResultClass, EvmError)> {
            use $flow::Event;
            let (class, error) = classify_http_failure(response)?;
            let event = match class {
                EvmResultClass::RateLimited => Event::HttpRateLimited,
                EvmResultClass::ServerError => Event::HttpServerFailed,
                _ => Event::HttpRefused,
            };
            Some((event, class, error))
        }

        fn $reach(class: EvmResultClass) -> ($flow::Event, $flow::State) {
            use $flow::{Event, State};
            match class {
                EvmResultClass::Complete => (Event::$success_event, State::$success_state),
                EvmResultClass::UnsupportedNetwork
                | EvmResultClass::ProfileMismatch
                | EvmResultClass::WrongNetwork => (Event::ReachWrongNetwork, State::WrongNetwork),
                EvmResultClass::RateLimited => (Event::ReachRateLimited, State::RateLimited),
                EvmResultClass::ServerError
                | EvmResultClass::TimedOut
                | EvmResultClass::ConnectionFailed
                | EvmResultClass::ConnectionReset => {
                    (Event::ReachUnavailable, State::Unavailable)
                }
                EvmResultClass::InvalidRequest
                | EvmResultClass::EndpointRejected
                | EvmResultClass::EndpointProfileMismatch
                | EvmResultClass::HttpRejected
                | EvmResultClass::JsonRpcError
                | EvmResultClass::Refused => (Event::ReachRefused, State::Refused),
                EvmResultClass::MalformedResponse => (Event::ReachMalformed, State::Malformed),
                EvmResultClass::Failed => (Event::ReachFailed, State::Failed),
            }
        }

        fn $finish(
            finalizing: $flow::State,
            class: EvmResultClass,
            chain: BridgeChain,
            progress: EvmProgress,
            result: Option<$success>,
            error: Option<EvmError>,
            error_detail: Option<EvmErrorDetail>,
        ) -> $outcome {
            let (reach, expected) = $reach(class);
            let terminal = $step(finalizing, reach);
            debug_assert_eq!(terminal, expected);
            $outcome {
                terminal,
                result_class: class,
                chain,
                progress,
                result,
                error,
                error_detail,
            }
        }
    };
}

evm_exchange_operation_helpers!(
    verify_network_flow,
    VerifyNetworkOutcome,
    u64,
    verify_network_step,
    verify_network_validation_event,
    verify_network_http_status,
    verify_network_reach,
    finish_verify_network,
    ReachNetwork,
    Network
);
evm_exchange_operation_helpers!(
    read_nonce_flow,
    ReadNonceOutcome,
    u64,
    read_nonce_step,
    read_nonce_validation_event,
    read_nonce_http_status,
    read_nonce_reach,
    finish_read_nonce,
    ReachNonce,
    Nonce
);
evm_exchange_operation_helpers!(
    read_fee_quote_flow,
    ReadFeeQuoteOutcome,
    EvmFeeQuote,
    read_fee_quote_step,
    read_fee_quote_validation_event,
    read_fee_quote_http_status,
    read_fee_quote_reach,
    finish_read_fee_quote,
    ReachFee,
    Fee
);
evm_exchange_operation_helpers!(
    estimate_gas_flow,
    EstimateGasOutcome,
    u64,
    estimate_gas_step,
    estimate_gas_validation_event,
    estimate_gas_http_status,
    estimate_gas_reach,
    finish_estimate_gas,
    ReachEstimate,
    Estimate
);
evm_operation_outcome!(ReadReceiptOutcome, read_receipt_flow, EvmReceipt);
evm_exchange_operation_helpers!(
    read_receipt_flow,
    ReadReceiptOutcome,
    EvmReceipt,
    read_receipt_step,
    read_receipt_validation_event,
    read_receipt_http_status,
    read_receipt_reach,
    finish_read_receipt,
    ReachReceipt,
    Receipt
);

fn transport_failure(error: EvmTransportError) -> (EvmResultClass, EvmError) {
    match error {
        EvmTransportError::Timeout => (EvmResultClass::TimedOut, EvmError::TimedOut),
        EvmTransportError::ConnectionFailed => {
            (EvmResultClass::ConnectionFailed, EvmError::ConnectionFailed)
        }
        EvmTransportError::ConnectionReset => {
            (EvmResultClass::ConnectionReset, EvmError::ConnectionReset)
        }
    }
}

fn classify_http_failure(response: &EvmHttpResponse) -> Option<(EvmResultClass, EvmError)> {
    match response.status {
        200..=299 => None,
        429 => Some((EvmResultClass::RateLimited, EvmError::RateLimited)),
        500..=599 => Some((EvmResultClass::ServerError, EvmError::ServerError)),
        status => Some((
            EvmResultClass::HttpRejected,
            EvmError::HttpRejected { status },
        )),
    }
}

fn decode_rpc_value(
    response: &EvmHttpResponse,
) -> Result<Value, (EvmResultClass, EvmError, Option<EvmErrorDetail>)> {
    let root: Value = match serde_json::from_str(&response.body) {
        Ok(root) => root,
        Err(_) => {
            return Err((
                EvmResultClass::MalformedResponse,
                EvmError::MalformedResponse,
                Some(EvmErrorDetail {
                    message: Some("RPC response is not valid JSON".to_string()),
                    ..EvmErrorDetail::default()
                }),
            ));
        }
    };
    match extract_jsonrpc_result_detailed(&root) {
        Ok(result) => Ok(result.clone()),
        Err((error, detail)) => Err((class_for_error(error), error, detail)),
    }
}

fn http_error_detail(response: &EvmHttpResponse) -> EvmErrorDetail {
    EvmErrorDetail {
        rpc_code: None,
        http_status: Some(response.status),
        message: bounded_error_text(&response.body),
        data: None,
    }
}

/// The single public VerifyNetwork operation handle: one closed machine
/// performs one `eth_chainId` exchange over the profile-bound endpoint.
pub struct VerifyNetworkTask<'a> {
    transport: &'a dyn EvmRpcTransport,
    profile: &'static EvmProfile,
    endpoint: ResolvedEndpoint,
}

impl<'a> VerifyNetworkTask<'a> {
    pub fn new(
        transport: &'a dyn EvmRpcTransport,
        profile: &'static EvmProfile,
        endpoint: ResolvedEndpoint,
    ) -> Result<Self, EvmError> {
        endpoint.verify_profile(profile)?;
        Ok(Self {
            transport,
            profile,
            endpoint,
        })
    }

    pub fn profile(&self) -> &'static EvmProfile {
        self.profile
    }

    pub fn endpoint(&self) -> &ResolvedEndpoint {
        &self.endpoint
    }

    /// Verify the RPC endpoint reports the profile chain id.
    pub fn run(&self) -> VerifyNetworkOutcome {
        let profile = self.profile;
        let chain = profile.chain();
        let mut state = verify_network_step(
            verify_network_flow::State::Accepted,
            verify_network_flow::Event::Accept,
        );
        state = verify_network_step(state, verify_network_flow::Event::RequestValid);
        let request = EvmHttpRequest {
            url: self.endpoint.url().to_string(),
            body: encode_request("eth_chainId", json!([])),
        };
        let response = match self.transport.post(&request) {
            Ok(response) => response,
            Err(error) => {
                let (class, mapped) = transport_failure(error);
                let event = match mapped {
                    EvmError::TimedOut => verify_network_flow::Event::TransportTimeout,
                    EvmError::ConnectionFailed => verify_network_flow::Event::TransportFailed,
                    EvmError::ConnectionReset => verify_network_flow::Event::TransportReset,
                    _ => unreachable!("transport failure maps to a transport event"),
                };
                state = verify_network_step(state, event);
                return finish_verify_network(
                    state,
                    class,
                    chain,
                    EvmProgress::Dispatched,
                    None,
                    Some(mapped),
                    None,
                );
            }
        };
        state = verify_network_step(state, verify_network_flow::Event::Dispatch);
        let progress = EvmProgress::ResponseReceived;
        if let Some((event, class, error)) = verify_network_http_status(&response) {
            state = verify_network_step(state, event);
            return finish_verify_network(
                state,
                class,
                chain,
                progress,
                None,
                Some(error),
                Some(http_error_detail(&response)),
            );
        }
        state = verify_network_step(state, verify_network_flow::Event::Receive);
        let value = match decode_rpc_value(&response) {
            Ok(value) => value,
            Err((class, error, detail)) => {
                state = verify_network_step(state, verify_network_flow::Event::DecodeFailed);
                return finish_verify_network(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    detail,
                );
            }
        };
        let observed = match value
            .as_str()
            .ok_or(EvmError::MalformedResponse)
            .and_then(parse_hex_quantity_u64)
        {
            Ok(observed) => observed,
            Err(error) => {
                state = verify_network_step(state, verify_network_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_verify_network(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        let progress = EvmProgress::Decoded;
        let observed = match profile
            .verify_chain_id(observed)
            .map_err(|_| EvmError::WrongNetwork)
            .map(|_| observed)
        {
            Ok(observed) => observed,
            Err(error) => {
                state = verify_network_step(state, verify_network_flow::Event::ChainMismatch);
                let class = class_for_error(error);
                return finish_verify_network(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        state = verify_network_step(state, verify_network_flow::Event::DecodeOk);
        finish_verify_network(
            state,
            EvmResultClass::Complete,
            chain,
            EvmProgress::ChainVerified,
            Some(observed),
            None,
            None,
        )
    }
}

/// The single public ReadNonce operation handle: one closed machine performs
/// one pending-nonce exchange over the profile-bound endpoint.
pub struct ReadNonceTask<'a> {
    transport: &'a dyn EvmRpcTransport,
    profile: &'static EvmProfile,
    endpoint: ResolvedEndpoint,
}

impl<'a> ReadNonceTask<'a> {
    pub fn new(
        transport: &'a dyn EvmRpcTransport,
        profile: &'static EvmProfile,
        endpoint: ResolvedEndpoint,
    ) -> Result<Self, EvmError> {
        endpoint.verify_profile(profile)?;
        Ok(Self {
            transport,
            profile,
            endpoint,
        })
    }

    pub fn profile(&self) -> &'static EvmProfile {
        self.profile
    }

    pub fn endpoint(&self) -> &ResolvedEndpoint {
        &self.endpoint
    }

    /// Read the pending nonce for one owner address.
    pub fn run(&self, owner: &EvmAddress) -> ReadNonceOutcome {
        let profile = self.profile;
        let chain = profile.chain();
        let mut state = read_nonce_step(
            read_nonce_flow::State::Accepted,
            read_nonce_flow::Event::Accept,
        );
        state = read_nonce_step(state, read_nonce_flow::Event::RequestValid);
        let params = json!([owner.as_str(), "pending"]);
        let request = EvmHttpRequest {
            url: self.endpoint.url().to_string(),
            body: encode_request("eth_getTransactionCount", params),
        };
        let response = match self.transport.post(&request) {
            Ok(response) => response,
            Err(error) => {
                let (class, mapped) = transport_failure(error);
                let event = match mapped {
                    EvmError::TimedOut => read_nonce_flow::Event::TransportTimeout,
                    EvmError::ConnectionFailed => read_nonce_flow::Event::TransportFailed,
                    EvmError::ConnectionReset => read_nonce_flow::Event::TransportReset,
                    _ => unreachable!("transport failure maps to a transport event"),
                };
                state = read_nonce_step(state, event);
                return finish_read_nonce(
                    state,
                    class,
                    chain,
                    EvmProgress::Dispatched,
                    None,
                    Some(mapped),
                    None,
                );
            }
        };
        state = read_nonce_step(state, read_nonce_flow::Event::Dispatch);
        let progress = EvmProgress::ResponseReceived;
        if let Some((event, class, error)) = read_nonce_http_status(&response) {
            state = read_nonce_step(state, event);
            return finish_read_nonce(
                state,
                class,
                chain,
                progress,
                None,
                Some(error),
                Some(http_error_detail(&response)),
            );
        }
        state = read_nonce_step(state, read_nonce_flow::Event::Receive);
        let value = match decode_rpc_value(&response) {
            Ok(value) => value,
            Err((class, error, detail)) => {
                state = read_nonce_step(state, read_nonce_flow::Event::DecodeFailed);
                return finish_read_nonce(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    detail,
                );
            }
        };
        let nonce = match value
            .as_str()
            .ok_or(EvmError::MalformedResponse)
            .and_then(parse_hex_quantity_u64)
        {
            Ok(nonce) => nonce,
            Err(error) => {
                state = read_nonce_step(state, read_nonce_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_read_nonce(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        state = read_nonce_step(state, read_nonce_flow::Event::DecodeOk);
        finish_read_nonce(
            state,
            EvmResultClass::Complete,
            chain,
            EvmProgress::Decoded,
            Some(nonce),
            None,
            None,
        )
    }
}

/// The single public ReadFeeQuote operation handle: one closed machine reads
/// the latest base fee and priority fee and applies EIP-1559 headroom.
pub struct ReadFeeQuoteTask<'a> {
    transport: &'a dyn EvmRpcTransport,
    profile: &'static EvmProfile,
    endpoint: ResolvedEndpoint,
}

impl<'a> ReadFeeQuoteTask<'a> {
    pub fn new(
        transport: &'a dyn EvmRpcTransport,
        profile: &'static EvmProfile,
        endpoint: ResolvedEndpoint,
    ) -> Result<Self, EvmError> {
        endpoint.verify_profile(profile)?;
        Ok(Self {
            transport,
            profile,
            endpoint,
        })
    }

    pub fn profile(&self) -> &'static EvmProfile {
        self.profile
    }

    pub fn endpoint(&self) -> &ResolvedEndpoint {
        &self.endpoint
    }

    /// Read the latest block base fee and priority fee and apply EIP-1559
    /// headroom (`maxFeePerGas = 2 * baseFee + priorityFee`).
    pub fn run(&self) -> ReadFeeQuoteOutcome {
        let chain = self.profile.chain();
        let mut state = read_fee_quote_step(
            read_fee_quote_flow::State::Accepted,
            read_fee_quote_flow::Event::Accept,
        );
        state = read_fee_quote_step(state, read_fee_quote_flow::Event::RequestValid);
        let base_request = EvmHttpRequest {
            url: self.endpoint.url().to_string(),
            body: encode_request("eth_getBlockByNumber", json!(["latest", false])),
        };
        let base_response = match self.transport.post(&base_request) {
            Ok(response) => response,
            Err(error) => {
                let (class, mapped) = transport_failure(error);
                let event = match mapped {
                    EvmError::TimedOut => read_fee_quote_flow::Event::TransportTimeout,
                    EvmError::ConnectionFailed => read_fee_quote_flow::Event::TransportFailed,
                    EvmError::ConnectionReset => read_fee_quote_flow::Event::TransportReset,
                    _ => unreachable!("transport failure maps to a transport event"),
                };
                state = read_fee_quote_step(state, event);
                return finish_read_fee_quote(
                    state,
                    class,
                    chain,
                    EvmProgress::Dispatched,
                    None,
                    Some(mapped),
                    None,
                );
            }
        };
        state = read_fee_quote_step(state, read_fee_quote_flow::Event::Dispatch);
        let progress = EvmProgress::ResponseReceived;
        if let Some((event, class, error)) = read_fee_quote_http_status(&base_response) {
            state = read_fee_quote_step(state, event);
            return finish_read_fee_quote(
                state,
                class,
                chain,
                progress,
                None,
                Some(error),
                Some(http_error_detail(&base_response)),
            );
        }
        state = read_fee_quote_step(state, read_fee_quote_flow::Event::Receive);
        let base_value = match decode_rpc_value(&base_response) {
            Ok(value) => value,
            Err((class, error, detail)) => {
                state = read_fee_quote_step(state, read_fee_quote_flow::Event::DecodeFailed);
                return finish_read_fee_quote(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    detail,
                );
            }
        };
        let base_fee = match base_value
            .as_object()
            .and_then(|object| object.get("baseFeePerGas"))
            .and_then(Value::as_str)
            .ok_or(EvmError::MalformedResponse)
            .and_then(parse_hex_quantity_u128)
        {
            Ok(base_fee) => base_fee,
            Err(error) => {
                state = read_fee_quote_step(state, read_fee_quote_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_read_fee_quote(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        let base_fee = match EvmFeeQuote::checked_base_fee(base_fee) {
            Ok(base_fee) => base_fee,
            Err(error) => {
                state = read_fee_quote_step(state, read_fee_quote_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_read_fee_quote(
                    state,
                    class,
                    chain,
                    EvmProgress::Decoded,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        state = read_fee_quote_step(state, read_fee_quote_flow::Event::DecodeOk);
        let priority_request = EvmHttpRequest {
            url: self.endpoint.url().to_string(),
            body: encode_request("eth_maxPriorityFeePerGas", json!([])),
        };
        let priority_response = match self.transport.post(&priority_request) {
            Ok(response) => response,
            Err(error) => {
                let (class, mapped) = transport_failure(error);
                let event = match mapped {
                    EvmError::TimedOut => read_fee_quote_flow::Event::TransportTimeout,
                    EvmError::ConnectionFailed => read_fee_quote_flow::Event::TransportFailed,
                    EvmError::ConnectionReset => read_fee_quote_flow::Event::TransportReset,
                    _ => unreachable!("transport failure maps to a transport event"),
                };
                state = read_fee_quote_step(state, event);
                return finish_read_fee_quote(
                    state,
                    class,
                    chain,
                    EvmProgress::Dispatched,
                    None,
                    Some(mapped),
                    None,
                );
            }
        };
        state = read_fee_quote_step(state, read_fee_quote_flow::Event::Dispatch);
        let progress = EvmProgress::ResponseReceived;
        if let Some((event, class, error)) = read_fee_quote_http_status(&priority_response) {
            state = read_fee_quote_step(state, event);
            return finish_read_fee_quote(
                state,
                class,
                chain,
                progress,
                None,
                Some(error),
                Some(http_error_detail(&priority_response)),
            );
        }
        state = read_fee_quote_step(state, read_fee_quote_flow::Event::Receive);
        let priority_value = match decode_rpc_value(&priority_response) {
            Ok(value) => value,
            Err((class, error, detail)) => {
                state = read_fee_quote_step(state, read_fee_quote_flow::Event::DecodeFailed);
                return finish_read_fee_quote(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    detail,
                );
            }
        };
        let priority_fee = match priority_value
            .as_str()
            .ok_or(EvmError::MalformedResponse)
            .and_then(parse_hex_quantity_u128)
        {
            Ok(priority_fee) => priority_fee,
            Err(error) => {
                state = read_fee_quote_step(state, read_fee_quote_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_read_fee_quote(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        let quote = match EvmFeeQuote::from_base_fee_and_priority(base_fee, priority_fee) {
            Ok(quote) => quote,
            Err(error) => {
                state = read_fee_quote_step(state, read_fee_quote_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_read_fee_quote(
                    state,
                    class,
                    chain,
                    EvmProgress::Decoded,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        state = read_fee_quote_step(state, read_fee_quote_flow::Event::DecodeOk);
        finish_read_fee_quote(
            state,
            EvmResultClass::Complete,
            chain,
            EvmProgress::Decoded,
            Some(quote),
            None,
            None,
        )
    }
}

/// The single public EstimateGas operation handle: one closed machine
/// estimates gas for one fixed allowed bridge call over the profile endpoint.
pub struct EstimateGasTask<'a> {
    transport: &'a dyn EvmRpcTransport,
    profile: &'static EvmProfile,
    endpoint: ResolvedEndpoint,
}

impl<'a> EstimateGasTask<'a> {
    pub fn new(
        transport: &'a dyn EvmRpcTransport,
        profile: &'static EvmProfile,
        endpoint: ResolvedEndpoint,
    ) -> Result<Self, EvmError> {
        endpoint.verify_profile(profile)?;
        Ok(Self {
            transport,
            profile,
            endpoint,
        })
    }

    pub fn profile(&self) -> &'static EvmProfile {
        self.profile
    }

    pub fn endpoint(&self) -> &ResolvedEndpoint {
        &self.endpoint
    }

    /// Estimate gas for one fixed bridge call from one owner address.
    pub fn run(&self, from: &EvmAddress, call: &crate::EvmCall) -> EstimateGasOutcome {
        let profile = self.profile;
        let chain = profile.chain();
        let mut state = estimate_gas_step(
            estimate_gas_flow::State::Accepted,
            estimate_gas_flow::Event::Accept,
        );
        let from_text = from.as_str().to_string();
        let call_clone = call.clone();
        let prepared = validate_call_parts(profile, call_clone.to(), call_clone.data(), call_clone.value()).map(|()| {
            let params = json!([
                {
                    "from": from_text,
                    "to": call_clone.to().as_str(),
                    "value": "0x0",
                    "data": encode_hex_prefixed(call_clone.data()),
                }
            ]);
            ("eth_estimateGas", params)
        });
        let (method, params) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                state = estimate_gas_step(state, estimate_gas_validation_event(error));
                let class = class_for_error(error);
                return finish_estimate_gas(
                    state,
                    class,
                    chain,
                    EvmProgress::Accepted,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        state = estimate_gas_step(state, estimate_gas_flow::Event::RequestValid);
        let request = EvmHttpRequest {
            url: self.endpoint.url().to_string(),
            body: encode_request(method, params),
        };
        let response = match self.transport.post(&request) {
            Ok(response) => response,
            Err(error) => {
                let (class, mapped) = transport_failure(error);
                let event = match mapped {
                    EvmError::TimedOut => estimate_gas_flow::Event::TransportTimeout,
                    EvmError::ConnectionFailed => estimate_gas_flow::Event::TransportFailed,
                    EvmError::ConnectionReset => estimate_gas_flow::Event::TransportReset,
                    _ => unreachable!("transport failure maps to a transport event"),
                };
                state = estimate_gas_step(state, event);
                return finish_estimate_gas(
                    state,
                    class,
                    chain,
                    EvmProgress::Dispatched,
                    None,
                    Some(mapped),
                    None,
                );
            }
        };
        state = estimate_gas_step(state, estimate_gas_flow::Event::Dispatch);
        let progress = EvmProgress::ResponseReceived;
        if let Some((event, class, error)) = estimate_gas_http_status(&response) {
            state = estimate_gas_step(state, event);
            return finish_estimate_gas(
                state,
                class,
                chain,
                progress,
                None,
                Some(error),
                Some(http_error_detail(&response)),
            );
        }
        state = estimate_gas_step(state, estimate_gas_flow::Event::Receive);
        let value = match decode_rpc_value(&response) {
            Ok(value) => value,
            Err((class, error, detail)) => {
                state = estimate_gas_step(state, estimate_gas_flow::Event::DecodeFailed);
                return finish_estimate_gas(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    detail,
                );
            }
        };
        let gas = match value
            .as_str()
            .ok_or(EvmError::MalformedResponse)
            .and_then(parse_hex_quantity_u64)
        {
            Ok(gas) => gas,
            Err(error) => {
                state = estimate_gas_step(state, estimate_gas_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_estimate_gas(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        if gas == 0 {
            let error = EvmError::GasEstimateUnavailable;
            state = estimate_gas_step(state, estimate_gas_flow::Event::DecodeFailed);
            let class = class_for_error(error);
            return finish_estimate_gas(
                state,
                class,
                chain,
                EvmProgress::Decoded,
                None,
                Some(error),
                local_validation_detail(error),
            );
        }
        state = estimate_gas_step(state, estimate_gas_flow::Event::DecodeOk);
        finish_estimate_gas(
            state,
            EvmResultClass::Complete,
            chain,
            EvmProgress::Decoded,
            Some(gas),
            None,
            None,
        )
    }
}

/// The single public ReadReceipt operation handle: one closed machine reads
/// and strictly validates one transaction receipt over the profile bind.
pub struct ReadReceiptTask<'a> {
    transport: &'a dyn EvmRpcTransport,
    profile: &'static EvmProfile,
    endpoint: ResolvedEndpoint,
}

impl<'a> ReadReceiptTask<'a> {
    pub fn new(
        transport: &'a dyn EvmRpcTransport,
        profile: &'static EvmProfile,
        endpoint: ResolvedEndpoint,
    ) -> Result<Self, EvmError> {
        endpoint.verify_profile(profile)?;
        Ok(Self {
            transport,
            profile,
            endpoint,
        })
    }

    pub fn profile(&self) -> &'static EvmProfile {
        self.profile
    }

    pub fn endpoint(&self) -> &ResolvedEndpoint {
        &self.endpoint
    }

    /// Read and strictly parse one transaction receipt and verify its hash.
    pub fn run(&self, hash: &EvmTransactionHash) -> ReadReceiptOutcome {
        let profile = self.profile;
        let chain = profile.chain();
        let mut state = read_receipt_step(
            read_receipt_flow::State::Accepted,
            read_receipt_flow::Event::Accept,
        );
        state = read_receipt_step(state, read_receipt_flow::Event::RequestValid);
        let request = EvmHttpRequest {
            url: self.endpoint.url().to_string(),
            body: encode_request("eth_getTransactionReceipt", json!([hash.as_str()])),
        };
        let response = match self.transport.post(&request) {
            Ok(response) => response,
            Err(error) => {
                let (class, mapped) = transport_failure(error);
                let event = match mapped {
                    EvmError::TimedOut => read_receipt_flow::Event::TransportTimeout,
                    EvmError::ConnectionFailed => read_receipt_flow::Event::TransportFailed,
                    EvmError::ConnectionReset => read_receipt_flow::Event::TransportReset,
                    _ => unreachable!("transport failure maps to a transport event"),
                };
                state = read_receipt_step(state, event);
                return finish_read_receipt(
                    state,
                    class,
                    chain,
                    EvmProgress::Dispatched,
                    None,
                    Some(mapped),
                    None,
                );
            }
        };
        state = read_receipt_step(state, read_receipt_flow::Event::Dispatch);
        let progress = EvmProgress::ResponseReceived;
        if let Some((event, class, error)) = read_receipt_http_status(&response) {
            state = read_receipt_step(state, event);
            return finish_read_receipt(
                state,
                class,
                chain,
                progress,
                None,
                Some(error),
                Some(http_error_detail(&response)),
            );
        }
        state = read_receipt_step(state, read_receipt_flow::Event::Receive);
        let root: Value = match serde_json::from_str(&response.body) {
            Ok(root) => root,
            Err(_) => {
                state = read_receipt_step(state, read_receipt_flow::Event::DecodeFailed);
                return finish_read_receipt(
                    state,
                    EvmResultClass::MalformedResponse,
                    chain,
                    progress,
                    None,
                    Some(EvmError::MalformedResponse),
                    Some(EvmErrorDetail {
                        message: Some("RPC response is not valid JSON".to_string()),
                        ..EvmErrorDetail::default()
                    }),
                );
            }
        };
        let result = match extract_jsonrpc_result_detailed(&root) {
            Ok(result) => result,
            Err((error, detail)) => {
                state = read_receipt_step(state, read_receipt_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_read_receipt(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    detail,
                );
            }
        };
        let receipt = match ParseReceiptTask::new().run(ParseReceiptInput { value: result }) {
            ParseReceiptOutcome::Parsed(receipt) => receipt,
            outcome => {
                let error = match outcome {
                    ParseReceiptOutcome::ReceiptNotFound => EvmError::ReceiptNotFound,
                    ParseReceiptOutcome::MalformedResponse | ParseReceiptOutcome::Parsed(_) => {
                        EvmError::MalformedResponse
                    }
                };
                state = read_receipt_step(state, read_receipt_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish_read_receipt(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        let progress = EvmProgress::Decoded;
        if receipt.transaction_hash() != hash {
            state = read_receipt_step(state, read_receipt_flow::Event::DecodeFailed);
            let error = EvmError::TransactionMismatch;
            return finish_read_receipt(
                state,
                class_for_error(error),
                chain,
                progress,
                None,
                Some(error),
                local_validation_detail(error),
            );
        }
        state = read_receipt_step(state, read_receipt_flow::Event::DecodeOk);
        finish_read_receipt(
            state,
            EvmResultClass::Complete,
            chain,
            EvmProgress::ReceiptParsed,
            Some(receipt),
            None,
            None,
        )
    }
}

fn run_submit_raw(
    task: &EvmTask<'_>,
    signed_bytes: &[u8],
) -> EvmOutcome<EvmTransactionHash> {
    let profile = task.profile;
    let freeze = || {
        VerifyAndFreezeTask::new()
            .run(VerifyAndFreezeInput {
                profile,
                bytes: signed_bytes,
            })
            .into_result()
    };
    task.run_call(
        || {
            freeze()?;
            Ok((
                "eth_sendRawTransaction",
                json!([encode_hex_prefixed(signed_bytes)]),
            ))
        },
        |result| {
            let text = result.as_str().ok_or(EvmError::MalformedResponse)?;
            EvmTransactionHash::parse(text).map_err(|_| EvmError::MalformedResponse)
        },
        |returned| {
            let expected = freeze()?.transaction_hash();
            if returned == expected {
                Ok(returned)
            } else {
                Err(EvmError::TransactionMismatch)
            }
        },
        EvmProgress::Decoded,
    )
}

/// Outcome of one SubmitRaw operation with the unchanged EVM classification,
/// chain, progress and error detail for the Host retry/diagnostic tables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmitRawOutcome {
    pub terminal: submit_raw_flow::State,
    pub result_class: EvmResultClass,
    pub chain: BridgeChain,
    pub progress: EvmProgress,
    pub result: Option<EvmTransactionHash>,
    pub error: Option<EvmError>,
    pub error_detail: Option<EvmErrorDetail>,
}

impl EvmOutcomeDiagnostics for SubmitRawOutcome {
    fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics> {
        project_bridge_diagnostics(self.result_class, self.error, self.error_detail.as_ref())
    }
}

impl SubmitRawOutcome {
    pub fn into_result(self) -> Result<EvmTransactionHash, EvmError> {
        match (self.result, self.error) {
            (Some(result), _) => Ok(result),
            (None, Some(error)) => Err(error),
            (None, None) => Err(EvmError::MalformedResponse),
        }
    }
}

/// The single public SubmitRaw operation handle: one closed machine submits
/// the exact frozen signed transaction once over the profile-bound endpoint.
pub struct SubmitRawTask<'a> {
    transport: &'a dyn EvmRpcTransport,
    profile: &'static EvmProfile,
    endpoint: ResolvedEndpoint,
}

impl<'a> SubmitRawTask<'a> {
    pub fn new(
        transport: &'a dyn EvmRpcTransport,
        profile: &'static EvmProfile,
        endpoint: ResolvedEndpoint,
    ) -> Result<Self, EvmError> {
        endpoint.verify_profile(profile)?;
        Ok(Self {
            transport,
            profile,
            endpoint,
        })
    }

    pub fn run(&self, signed_bytes: &[u8]) -> SubmitRawOutcome {
        let state = submit_raw_flow::State::Requested
            .step(submit_raw_flow::Event::Begin)
            .expect("submit_raw_flow accepts Begin from Requested");
        let inner = EvmTask {
            transport: self.transport,
            profile: self.profile,
            endpoint: self.endpoint.clone(),
        };
        let outcome = run_submit_raw(&inner, signed_bytes);
        let (event, terminal) = match (&outcome.result, outcome.result_class) {
            (Some(_), EvmResultClass::Complete) => (
                submit_raw_flow::Event::Accepted,
                submit_raw_flow::State::Accepted,
            ),
            (None, EvmResultClass::Complete)
            | (
                _,
                EvmResultClass::RateLimited
                | EvmResultClass::ServerError
                | EvmResultClass::TimedOut
                | EvmResultClass::ConnectionFailed
                | EvmResultClass::ConnectionReset
                | EvmResultClass::MalformedResponse
                | EvmResultClass::Failed,
            ) => (
                submit_raw_flow::Event::PossiblySent,
                submit_raw_flow::State::PossiblySent,
            ),
            _ => (
                submit_raw_flow::Event::Rejected,
                submit_raw_flow::State::Rejected,
            ),
        };
        let terminal_state = state
            .step(event)
            .expect("submit_raw_flow declares the classified terminal");
        debug_assert_eq!(terminal_state, terminal);
        SubmitRawOutcome {
            terminal,
            result_class: outcome.result_class,
            chain: outcome.chain,
            progress: outcome.progress,
            result: outcome.result,
            error: outcome.error,
            error_detail: outcome.error_detail,
        }
    }
}

/// One profile-bound EVM RPC task over an injected transport. Construction
/// rejects an endpoint resolved for the other EVM profile.
pub struct EvmTask<'a> {
    transport: &'a dyn EvmRpcTransport,
    profile: &'static EvmProfile,
    endpoint: ResolvedEndpoint,
}

impl<'a> EvmTask<'a> {
    pub fn new(
        transport: &'a dyn EvmRpcTransport,
        profile: &'static EvmProfile,
        endpoint: ResolvedEndpoint,
    ) -> Result<Self, EvmError> {
        endpoint.verify_profile(profile)?;
        Ok(Self {
            transport,
            profile,
            endpoint,
        })
    }

    pub fn profile(&self) -> &'static EvmProfile {
        self.profile
    }

    pub fn endpoint(&self) -> &ResolvedEndpoint {
        &self.endpoint
    }

    /// Broadcast one frozen signed transaction after validating its profile
    /// chain and fixed allowed call. The returned hash must equal the local
    /// Keccak-256 hash of the exact signed bytes.
    pub fn send_raw_transaction(&self, signed_bytes: &[u8]) -> EvmOutcome<EvmTransactionHash> {
        run_submit_raw(self, signed_bytes)
    }

    fn run_call<T>(
        &self,
        prepare: impl FnOnce() -> Result<(&'static str, Value), EvmError>,
        parse: impl FnOnce(&Value) -> Result<T, EvmError>,
        post_validate: impl FnOnce(T) -> Result<T, EvmError>,
        success_progress: EvmProgress,
    ) -> EvmOutcome<T> {
        let chain = self.profile.chain();
        let mut state = step(evm_rpc_flow::State::Accepted, evm_rpc_flow::Event::Accept);
        let (method, params) = match prepare() {
            Ok(prepared) => prepared,
            Err(error) => {
                state = step(state, validation_event(error));
                let class = class_for_error(error);
                return finish(
                    state,
                    class,
                    chain,
                    EvmProgress::Accepted,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        state = step(state, evm_rpc_flow::Event::RequestValid);
        let request = EvmHttpRequest {
            url: self.endpoint.url().to_string(),
            body: encode_request(method, params),
        };
        let progress = EvmProgress::Dispatched;
        let response = match self.transport.post(&request) {
            Ok(response) => response,
            Err(error) => {
                let (event, class, mapped) = match error {
                    EvmTransportError::Timeout => (
                        evm_rpc_flow::Event::TransportTimeout,
                        EvmResultClass::TimedOut,
                        EvmError::TimedOut,
                    ),
                    EvmTransportError::ConnectionFailed => (
                        evm_rpc_flow::Event::TransportFailed,
                        EvmResultClass::ConnectionFailed,
                        EvmError::ConnectionFailed,
                    ),
                    EvmTransportError::ConnectionReset => (
                        evm_rpc_flow::Event::TransportReset,
                        EvmResultClass::ConnectionReset,
                        EvmError::ConnectionReset,
                    ),
                };
                state = step(state, event);
                return finish(state, class, chain, progress, None, Some(mapped), None);
            }
        };
        state = step(state, evm_rpc_flow::Event::Dispatch);
        let mut progress = EvmProgress::ResponseReceived;
        if let Some((event, class, error)) = classify_http_status(&response) {
            state = step(state, event);
            let detail = EvmErrorDetail {
                rpc_code: None,
                http_status: Some(response.status),
                message: bounded_error_text(&response.body),
                data: None,
            };
            return finish(
                state,
                class,
                chain,
                progress,
                None,
                Some(error),
                Some(detail),
            );
        }
        state = step(state, evm_rpc_flow::Event::Receive);
        let root: Value = match serde_json::from_str(&response.body) {
            Ok(root) => root,
            Err(_) => {
                state = step(state, evm_rpc_flow::Event::DecodeFailed);
                return finish(
                    state,
                    EvmResultClass::MalformedResponse,
                    chain,
                    progress,
                    None,
                    Some(EvmError::MalformedResponse),
                    Some(EvmErrorDetail {
                        message: Some("RPC response is not valid JSON".to_string()),
                        ..EvmErrorDetail::default()
                    }),
                );
            }
        };
        let result = match extract_jsonrpc_result_detailed(&root) {
            Ok(result) => result,
            Err((error, detail)) => {
                state = step(state, evm_rpc_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish(state, class, chain, progress, None, Some(error), detail);
            }
        };
        let parsed = match parse(result) {
            Ok(parsed) => parsed,
            Err(error) => {
                state = step(state, evm_rpc_flow::Event::DecodeFailed);
                let class = class_for_error(error);
                return finish(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        progress = EvmProgress::Decoded;
        let validated = match post_validate(parsed) {
            Ok(validated) => validated,
            Err(error) => {
                let event = if error == EvmError::WrongNetwork {
                    evm_rpc_flow::Event::ChainMismatch
                } else {
                    evm_rpc_flow::Event::DecodeFailed
                };
                state = step(state, event);
                let class = class_for_error(error);
                return finish(
                    state,
                    class,
                    chain,
                    progress,
                    None,
                    Some(error),
                    local_validation_detail(error),
                );
            }
        };
        state = step(state, evm_rpc_flow::Event::DecodeOk);
        finish(
            state,
            EvmResultClass::Complete,
            chain,
            success_progress,
            Some(validated),
            None,
            None,
        )
    }
}

fn classify_http_status(
    response: &EvmHttpResponse,
) -> Option<(evm_rpc_flow::Event, EvmResultClass, EvmError)> {
    match response.status {
        200..=299 => None,
        429 => Some((
            evm_rpc_flow::Event::HttpRateLimited,
            EvmResultClass::RateLimited,
            EvmError::RateLimited,
        )),
        500..=599 => Some((
            evm_rpc_flow::Event::HttpServerFailed,
            EvmResultClass::ServerError,
            EvmError::ServerError,
        )),
        status => Some((
            evm_rpc_flow::Event::HttpRefused,
            EvmResultClass::HttpRejected,
            EvmError::HttpRejected { status },
        )),
    }
}

fn extract_jsonrpc_result_detailed(
    root: &Value,
) -> Result<&Value, (EvmError, Option<EvmErrorDetail>)> {
    let object = root
        .as_object()
        .ok_or((EvmError::MalformedResponse, None))?;
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err((EvmError::MalformedResponse, None));
    }
    if object.get("id").and_then(Value::as_u64) != Some(RPC_ID) {
        return Err((EvmError::MalformedResponse, None));
    }
    if let Some(error) = object.get("error")
        && !error.is_null()
    {
        let code = error
            .get("code")
            .and_then(Value::as_i64)
            .ok_or((EvmError::MalformedResponse, None))?;
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .and_then(bounded_error_text);
        let data =
            error
                .get("data")
                .filter(|value| !value.is_null())
                .and_then(|value| match value {
                    Value::String(text) => bounded_error_text(text),
                    other => bounded_error_text(&other.to_string()),
                });
        return Err((
            EvmError::JsonRpcError { code },
            Some(EvmErrorDetail {
                rpc_code: Some(code),
                http_status: None,
                message,
                data,
            }),
        ));
    }
    object
        .get("result")
        .ok_or((EvmError::MalformedResponse, None))
}
