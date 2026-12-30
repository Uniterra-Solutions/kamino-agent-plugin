//! Terminal plugin task state machines: address input read, output
//! projection and rendered output write.
//!
//! Address input never echoes rejected raw text; outcomes carry only safe
//! redacted candidates or fixed errors. Output projection returns rendered
//! text or JSON with declared terminal classes.

use uniclaviger_data::contracts::{ProcessResult, RenderedOutput};

uniclaviger_kernel::machine! {
    /// Address input read: prompt -> read -> validate (optional) -> terminal.
    pub address_input_flow {
        initial: Accepted;
        states { Accepted, Prompting, Reading, Validating }
        terminal { AddressAccepted, Refused, Unavailable, Failed }
        events {
            Begin, PromptWritten, PromptFailed, LineRead, EndOfInput,
            ReadFailed, CandidateRead, InputAccepted, InputRejected,
            InputUnavailable
        }
        open {}
        transitions {
            Accepted {
                Begin => Prompting,
            }
            Prompting {
                PromptWritten => Reading,
                PromptFailed => Failed,
            }
            Reading {
                LineRead => Validating,
                EndOfInput => Refused,
                ReadFailed => Failed,
                CandidateRead => AddressAccepted,
            }
            Validating {
                InputAccepted => AddressAccepted,
                InputRejected => Refused,
                InputUnavailable => Unavailable,
            }
        }
        reject {
            Accepted {
                PromptWritten, PromptFailed, LineRead, EndOfInput, ReadFailed,
                CandidateRead, InputAccepted, InputRejected, InputUnavailable
            }
            Prompting {
                Begin, LineRead, EndOfInput, ReadFailed, CandidateRead,
                InputAccepted, InputRejected, InputUnavailable
            }
            Reading {
                Begin, PromptWritten, PromptFailed,
                InputAccepted, InputRejected, InputUnavailable
            }
            Validating {
                Begin, PromptWritten, PromptFailed,
                LineRead, EndOfInput, ReadFailed, CandidateRead
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Output projection: one sealed report -> text or JSON document.
    pub output_projection_flow {
        initial: Accepted;
        states { Accepted, Rendering }
        terminal { TextRendered, JsonRendered, Failed }
        events { Begin, RenderText, RenderJson, RenderFailed }
        open {}
        transitions {
            Accepted {
                Begin => Rendering,
            }
            Rendering {
                RenderText => TextRendered,
                RenderJson => JsonRendered,
                RenderFailed => Failed,
            }
        }
        reject {
            Accepted {
                RenderText, RenderJson, RenderFailed
            }
            Rendering {
                Begin
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Rendered output write: accepted -> writing -> written or failed.
    pub output_write_flow {
        initial: Accepted;
        states { Accepted, Writing }
        terminal { Written, Failed }
        events { Begin, Wrote, WriteFailed }
        open {}
        transitions {
            Accepted {
                Begin => Writing,
            }
            Writing {
                Wrote => Written,
                WriteFailed => Failed,
            }
        }
        reject {
            Accepted {
                Wrote, WriteFailed
            }
            Writing {
                Begin
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Rebind confirmation input: prompt -> read -> decide -> terminal answer.
    pub confirmation_input_flow {
        initial: Accepted;
        states { Accepted, Prompting, Reading, Deciding }
        terminal { Confirmed, Cancelled, Unconfirmed, Failed }
        events {
            Begin, PromptWritten, PromptFailed, LineRead, EndOfInput,
            ReadFailed, AnsweredConfirmed, AnsweredCancelled, AnsweredUnconfirmed
        }
        open {}
        transitions {
            Accepted {
                Begin => Prompting,
            }
            Prompting {
                PromptWritten => Reading,
                PromptFailed => Failed,
            }
            Reading {
                LineRead => Deciding,
                EndOfInput => Unconfirmed,
                ReadFailed => Failed,
            }
            Deciding {
                AnsweredConfirmed => Confirmed,
                AnsweredCancelled => Cancelled,
                AnsweredUnconfirmed => Unconfirmed,
            }
        }
        reject {
            Accepted {
                PromptWritten, PromptFailed, LineRead, EndOfInput, ReadFailed,
                AnsweredConfirmed, AnsweredCancelled, AnsweredUnconfirmed
            }
            Prompting {
                Begin, LineRead, EndOfInput, ReadFailed,
                AnsweredConfirmed, AnsweredCancelled, AnsweredUnconfirmed
            }
            Reading {
                Begin, PromptWritten, PromptFailed,
                AnsweredConfirmed, AnsweredCancelled, AnsweredUnconfirmed
            }
            Deciding {
                Begin, PromptWritten, PromptFailed, LineRead, EndOfInput, ReadFailed
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Write-preview confirmation input: prompt only on an interactive TTY in
    /// text mode; otherwise the request needs the two-stage digest. Blank or
    /// mismatched answers never confirm.
    pub write_confirmation_input_flow {
        initial: Accepted;
        states { Accepted, Prompting, Reading, Deciding }
        terminal { Confirmed, Declined, RequiresDigest, DigestMismatch, Failed }
        events {
            Begin, PromptWritten, PromptFailed, LineRead, EndOfInput, ReadFailed,
            NonInteractive, AnsweredConfirmed, AnsweredDeclined, AnsweredMismatch
        }
        open {}
        transitions {
            Accepted {
                Begin => Prompting,
                PromptWritten => Prompting,
                PromptFailed => Failed,
                LineRead => Accepted,
                EndOfInput => RequiresDigest,
                ReadFailed => Failed,
                NonInteractive => RequiresDigest,
                AnsweredConfirmed => Confirmed,
                AnsweredDeclined => Declined,
                AnsweredMismatch => DigestMismatch,
            }
            Prompting {
                Begin => Prompting,
                PromptWritten => Reading,
                PromptFailed => Failed,
                LineRead => Prompting,
                EndOfInput => RequiresDigest,
                ReadFailed => Failed,
                NonInteractive => RequiresDigest,
                AnsweredConfirmed => Confirmed,
                AnsweredDeclined => Declined,
                AnsweredMismatch => DigestMismatch,
            }
            Reading {
                Begin => Reading,
                PromptWritten => Reading,
                PromptFailed => Failed,
                LineRead => Deciding,
                EndOfInput => RequiresDigest,
                ReadFailed => Failed,
                NonInteractive => RequiresDigest,
                AnsweredConfirmed => Confirmed,
                AnsweredDeclined => Declined,
                AnsweredMismatch => DigestMismatch,
            }
            Deciding {
                Begin => Deciding,
                PromptWritten => Deciding,
                PromptFailed => Failed,
                LineRead => Deciding,
                EndOfInput => RequiresDigest,
                ReadFailed => Failed,
                NonInteractive => RequiresDigest,
                AnsweredConfirmed => Confirmed,
                AnsweredDeclined => Declined,
                AnsweredMismatch => DigestMismatch,
            }
        }
    }
}

/// Answer class of a write-preview confirmation input task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteConfirmationAnswer {
    Confirmed,
    Declined,
    RequiresDigest,
    DigestMismatch,
}

/// Terminal outcome of a write-preview confirmation input task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteConfirmationInputOutcome {
    pub terminal: write_confirmation_input_flow::State,
    pub result: ProcessResult<WriteConfirmationAnswer>,
}

impl WriteConfirmationInputOutcome {
    pub(crate) fn new_write(
        terminal: write_confirmation_input_flow::State,
        result: ProcessResult<WriteConfirmationAnswer>,
    ) -> Self {
        Self { terminal, result }
    }
}

/// Terminal outcome of a rebind confirmation input task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmationInputOutcome {
    pub terminal: confirmation_input_flow::State,
    pub result: ProcessResult<uniclaviger_data::contracts::ConfirmationOutcome>,
}

impl ConfirmationInputOutcome {
    pub(crate) fn new(
        terminal: confirmation_input_flow::State,
        result: ProcessResult<uniclaviger_data::contracts::ConfirmationOutcome>,
    ) -> Self {
        Self { terminal, result }
    }
}

/// Terminal outcome of an address input task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressInputOutcome<T> {
    pub terminal: address_input_flow::State,
    pub result: ProcessResult<T>,
}

impl<T> AddressInputOutcome<T> {
    pub(crate) fn new(terminal: address_input_flow::State, result: ProcessResult<T>) -> Self {
        Self { terminal, result }
    }
}

/// Terminal outcome of an output projection task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputProjectionOutcome {
    pub terminal: output_projection_flow::State,
    pub result: ProcessResult<RenderedOutput>,
}

impl OutputProjectionOutcome {
    pub(crate) fn new(
        terminal: output_projection_flow::State,
        result: ProcessResult<RenderedOutput>,
    ) -> Self {
        Self { terminal, result }
    }
}

/// Terminal outcome of writing one rendered output document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputWriteOutcome {
    pub terminal: output_write_flow::State,
    pub result: ProcessResult<()>,
}

impl OutputWriteOutcome {
    pub(crate) fn new(terminal: output_write_flow::State, result: ProcessResult<()>) -> Self {
        Self { terminal, result }
    }
}

pub(crate) fn advance_confirmation(
    state: confirmation_input_flow::State,
    event: confirmation_input_flow::Event,
) -> confirmation_input_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "confirmation_input_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

pub(crate) fn advance_address(
    state: address_input_flow::State,
    event: address_input_flow::Event,
) -> address_input_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "address_input_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

pub(crate) fn advance_projection(
    state: output_projection_flow::State,
    event: output_projection_flow::Event,
) -> output_projection_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "output_projection_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

pub(crate) fn advance_write(
    state: output_write_flow::State,
    event: output_write_flow::Event,
) -> output_write_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "output_write_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

pub(crate) fn advance_write_confirmation(
    state: write_confirmation_input_flow::State,
    event: write_confirmation_input_flow::Event,
) -> write_confirmation_input_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "write_confirmation_input_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}
