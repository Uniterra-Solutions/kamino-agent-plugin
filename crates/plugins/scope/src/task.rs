//! Scope price decode task machine.
//!
//! The machine describes only the discrete transitions of one decode round:
//! accept the checked request, check each feed identity/header, consume one
//! requested entry per step, seal exact coverage and terminate in one of seven
//! mutually exclusive terminal states. It contains no waiting, network,
//! clock, retry, persistence or shared mutable state.

uniclaviger_kernel::machine! {
    /// One Scope OraclePrices decode round over a single observed batch.
    pub scope_decode_flow {
        initial: Accepted;
        states { Accepted, CheckingFeed, DecodingEntry, Sealing }
        terminal {
            Decoded, InvalidRequest, Incomplete, WrongFeed,
            UnsupportedFormat, MissingPrice, InvalidData
        }
        events {
            RequestValid, RequestInvalid,
            HeaderValid, MissingBytes, IdentityMismatch, UnsupportedLayout,
            MalformedHeader,
            MoreEntries, FeedFinished, AllFinished, BadIndex, EntryAbsent, BadValue,
            ExactCoverage, CoverageMismatch
        }
        open {}
        transitions {
            Accepted {
                RequestValid => CheckingFeed,
                RequestInvalid => InvalidRequest,
            }
            CheckingFeed {
                HeaderValid => DecodingEntry,
                MissingBytes => Incomplete,
                IdentityMismatch => WrongFeed,
                UnsupportedLayout => UnsupportedFormat,
                MalformedHeader => InvalidData,
            }
            DecodingEntry {
                MoreEntries => DecodingEntry,
                FeedFinished => CheckingFeed,
                AllFinished => Sealing,
                BadIndex => InvalidRequest,
                EntryAbsent => MissingPrice,
                BadValue => InvalidData,
            }
            Sealing {
                ExactCoverage => Decoded,
                CoverageMismatch => Incomplete,
            }
        }
        reject {
            Accepted {
                HeaderValid, MissingBytes, IdentityMismatch, UnsupportedLayout,
                MalformedHeader, MoreEntries, FeedFinished, AllFinished, BadIndex,
                EntryAbsent, BadValue, ExactCoverage, CoverageMismatch
            }
            CheckingFeed {
                RequestValid, RequestInvalid, MoreEntries, FeedFinished, AllFinished,
                BadIndex, EntryAbsent, BadValue, ExactCoverage, CoverageMismatch
            }
            DecodingEntry {
                RequestValid, RequestInvalid, HeaderValid, MissingBytes,
                IdentityMismatch, UnsupportedLayout, MalformedHeader, ExactCoverage,
                CoverageMismatch
            }
            Sealing {
                RequestValid, RequestInvalid, HeaderValid, MissingBytes,
                IdentityMismatch, UnsupportedLayout, MalformedHeader, MoreEntries,
                FeedFinished, AllFinished, BadIndex, EntryAbsent, BadValue
            }
        }
    }
}
