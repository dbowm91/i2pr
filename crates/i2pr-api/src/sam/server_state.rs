//! SAM v3.1 connection state machine.
//!
//! Each accepted TCP socket progresses through a deterministic
//! state machine:
//!
//! ```text
//! AwaitHello
//!   -- HELLO VERSION compatible --> UtilityReady
//! UtilityReady
//!   -- DEST GENERATE --> UtilityReady (reply only)
//!   -- SESSION CREATE --> SessionControl { session_id, destination_id }
//!   -- PING --> UtilityReady (echo reply)
//!   -- QUIT | STOP | EXIT --> Closed
//!   -- STREAM CONNECT --> RequireStreamConnect
//!   -- STREAM ACCEPT --> RequireStreamAccept
//!   -- STREAM FORWARD --> UtilityReady (daemon-owned registration)
//!   -- NAMING LOOKUP --> UtilityReady (daemon-owned local lookup)
//! SessionControl
//!   -- QUIT | STOP | EXIT --> Closed (caller must tear session down)
//!   -- PING --> SessionControl (echo reply)
//!   -- DEST GENERATE --> SessionControl (reply only)
//!   -- second SESSION CREATE --> SessionControl (DUPLICATED_ID /
//!     DUPLICATED_DESTINATION / I2P_ERROR)
//!   -- STREAM CONNECT --> RequireStreamConnect
//!   -- STREAM ACCEPT --> RequireStreamAccept
//!   -- STREAM FORWARD --> SessionControl (daemon-owned registration)
//!   -- NAMING LOOKUP --> SessionControl (daemon-owned local lookup)
//! ```
//!
//! The state machine itself is runtime-neutral. The TCP reader, the
//! per-connection cancellation, the destination/runtime insertion,
//! and the actual session-create / stream-connect / stream-accept
//! transactions live in `i2pr-daemon`.

use i2pr_client::DestinationId;

use crate::sam::command::{
    Command, CommandKind, CommandOutcome, MalformedReason, StreamAcceptError, StreamAcceptRequest,
    StreamConnectError, StreamConnectRequest, UnsupportedReason, extract_versions,
    parse_stream_accept, parse_stream_connect,
};
use crate::sam::forward::{StreamForwardRequest, parse_stream_forward};
use crate::sam::naming::{NamingLookupRequest, parse_naming_lookup};
use crate::sam::reply::{Reply, SessionStatus, StreamStatus};
use crate::sam::session::SamSessionId;
use crate::sam::session_create::SessionCreateRequest;
use crate::sam::version::{MAX_SUPPORTED_VERSION, MIN_SUPPORTED_VERSION};

/// Typed outcome of dispatching one [`CommandOutcome`] against the
/// current [`ServerConnectionState`].
#[derive(Debug)]
pub enum DispatchOutcome {
    /// Stay in the same state, send `reply` (if any) to the client.
    Stay {
        /// Optional reply to send before waiting for the next line.
        reply: Option<Reply>,
    },
    /// Advance to `state`, send `reply` (if any).
    Advance {
        /// New state.
        state: ServerConnectionState,
        /// Optional reply.
        reply: Option<Reply>,
    },
    /// Close the connection after sending `reply` (if any). The
    /// daemon is responsible for tearing the session down.
    Close {
        /// Reason code (never observed by the client directly; used
        /// for diagnostic logging).
        close_reason: CloseReason,
        /// Optional reply.
        reply: Option<Reply>,
    },
    /// The command required opening a new session. The runtime must
    /// drive the SAM/DestinationRegistry transaction and then call
    /// [`apply_session_outcome`] to finish the dispatch.
    RequireSessionCreate {
        /// Validated `SESSION CREATE` request.
        request: Box<SessionCreateRequest>,
    },
    /// The runtime must register a child under an existing PRIMARY.
    RequireSessionAdd {
        /// Owning PRIMARY session id.
        primary_id: SamSessionId,
        /// Validated child request.
        request: Box<crate::sam::command::SessionAddRequest>,
    },
    RequirePrivateDatagramChild {
        primary_id: SamSessionId,
        child: Box<crate::sam::command::PrivateDatagramChild>,
    },
    /// The runtime must remove a child from an existing PRIMARY.
    RequireSessionRemove {
        /// Owning PRIMARY session id.
        primary_id: SamSessionId,
        /// Child id to remove.
        child_id: String,
    },
    /// The command required driving a `STREAM CONNECT` transaction.
    /// The runtime executes the underlying `StreamingManager::connect`
    /// call, drives the per-stream SAM raw-mode transition, and then
    /// calls [`apply_stream_connect_outcome`] to finalise the reply.
    RequireStreamConnect {
        /// Validated `STREAM CONNECT` request.
        request: Box<StreamConnectRequest>,
    },
    /// The command required driving a `STREAM ACCEPT` transaction.
    /// The runtime registers one pending-accept waiter, drives the
    /// inbound SYN observation, captures the peer destination, and
    /// then calls [`apply_stream_accept_outcome`] to finalise the
    /// reply.
    RequireStreamAccept {
        /// Validated `STREAM ACCEPT` request.
        request: Box<StreamAcceptRequest>,
    },
    /// The runtime has finished the pre-raw STREAM STATUS
    /// exchange and is now handing the underlying TCP socket to the
    /// per-stream raw-mode driver. The connection state machine
    /// stops tracking line mode after this outcome; the TCP reader
    /// returns the socket to the caller and the per-stream driver
    /// owns the remaining lifetime. The [`StreamRawTransition`]
    /// payload carries the data the daemon needs to construct the
    /// raw driver handoff (the daemon owns the handoff type, which is
    /// why it is not re-exported from `i2pr-api`).
    StreamRawMode {
        /// Stream id assigned by the registry.
        stream_id: u32,
        /// Raw-mode transition payload.
        transition: StreamRawTransition,
    },
    /// The command requires a daemon-owned forward registration.
    RequireStreamForward {
        /// Validated STREAM FORWARD request.
        request: Box<StreamForwardRequest>,
    },
    /// The command requires a local naming lookup.
    RequireNamingLookup {
        /// Validated NAMING LOOKUP request.
        request: Box<NamingLookupRequest>,
    },
    /// The command was rejected as a malformed line. Send `reply`
    /// and close.
    Malformed {
        /// The reason.
        reason: MalformedReason,
        /// Reply to send (typically `I2P_ERROR`).
        reply: Reply,
    },
    /// The command was recognised as unsupported at the M7 baseline
    /// (e.g. DATAGRAM). Send `reply` and stay in the same state.
    Unsupported {
        /// Reason.
        reason: UnsupportedReason,
        /// Reply to send.
        reply: Reply,
    },
}

impl DispatchOutcome {
    /// Returns the optional reply carried by this outcome.
    pub fn reply(&self) -> Option<&Reply> {
        match self {
            Self::Stay { reply } => reply.as_ref(),
            Self::Advance { reply, .. } => reply.as_ref(),
            Self::Close { reply, .. } => reply.as_ref(),
            Self::Malformed { reply, .. } => Some(reply),
            Self::Unsupported { reply, .. } => Some(reply),
            Self::RequireSessionCreate { .. } => None,
            Self::RequireSessionAdd { .. } | Self::RequirePrivateDatagramChild { .. } => None,
            Self::RequireSessionRemove { .. } => None,
            Self::RequireStreamConnect { .. } => None,
            Self::RequireStreamAccept { .. } => None,
            Self::StreamRawMode { .. } => None,
            Self::RequireStreamForward { .. } => None,
            Self::RequireNamingLookup { .. } => None,
        }
    }
}

/// Reason a connection was closed by the state machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloseReason {
    /// Client sent `QUIT` / `STOP` / `EXIT`.
    ClientQuit,
    /// Client sent `HELLO VERSION` with an incompatible range.
    VersionMismatch,
    /// Parser reported a malformed line that must terminate the
    /// connection.
    MalformedLine,
    /// Parser reported an unknown command that must terminate the
    /// connection.
    UnknownCommand,
    /// Parser reported an unsupported command that must terminate
    /// the connection.
    UnsupportedCommand,
    /// The runtime reported that the per-socket line buffer
    /// overflowed.
    LineOverflow,
    /// The runtime reported a control byte inside a command line.
    ControlByte,
}

/// Deterministic per-connection state. A future attachment-socket
/// surface will extend the `AttachReady` variant; for now the variant
/// stays unreachable from `AwaitHello`/`UtilityReady` so the
/// state-machine contract is explicit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ServerConnectionState {
    /// Waiting for the canonical HELLO VERSION 3.1 handshake.
    AwaitHello,
    /// HELLO succeeded; DEST GENERATE / SESSION CREATE / utility
    /// commands are accepted.
    UtilityReady {
        /// Successfully negotiated protocol version.
        version: crate::sam::version::SamVersion,
    },
    /// SESSION CREATE succeeded; the per-socket task owns one
    /// session until the connection closes.
    SessionControl {
        /// Session identifier (`ID=`).
        session_id: SamSessionId,
        /// Owning destination identifier.
        destination_id: DestinationId,
        /// Version negotiated on this owning control connection.
        version: crate::sam::version::SamVersion,
        /// `true` only when this control connection owns a PRIMARY.
        primary: bool,
    },
    /// Connection is closed. State transitions to this are terminal.
    Closed,
}

impl ServerConnectionState {
    /// Returns `true` when the connection is in the terminal
    /// `Closed` state.
    pub const fn is_closed(&self) -> bool {
        matches!(self, Self::Closed)
    }
}

/// Dispatch a single [`CommandOutcome`] against the supplied state.
///
/// The function is pure: it consumes no I/O, no runtime resources,
/// and never blocks. Callers (the daemon's per-socket task) drive the
/// state machine once per command.
pub fn dispatch(state: ServerConnectionState, command: &CommandOutcome) -> DispatchOutcome {
    dispatch_with_server_max(state, command, MAX_SUPPORTED_VERSION)
}

/// Dispatches using an explicit server maximum version. The production
/// dispatcher uses [`dispatch`]; the daemon's loopback profile harness uses
/// this entry point to exercise later SAM versions before promoting them to
/// the default advertised range.
pub fn dispatch_with_server_max(
    state: ServerConnectionState,
    command: &CommandOutcome,
    server_max: crate::sam::version::SamVersion,
) -> DispatchOutcome {
    dispatch_with_child_profile(state, command, server_max, false)
}

pub fn dispatch_with_private_datagram_children(
    state: ServerConnectionState,
    command: &CommandOutcome,
    server_max: crate::sam::version::SamVersion,
) -> DispatchOutcome {
    dispatch_with_child_profile(state, command, server_max, true)
}

fn dispatch_with_child_profile(
    state: ServerConnectionState,
    command: &CommandOutcome,
    server_max: crate::sam::version::SamVersion,
    private_datagram_children: bool,
) -> DispatchOutcome {
    if state.is_closed() {
        return DispatchOutcome::Close {
            close_reason: CloseReason::MalformedLine,
            reply: None,
        };
    }

    match command {
        CommandOutcome::UnknownCommand(observed) => {
            tracing_warn_unknown(observed);
            DispatchOutcome::Close {
                close_reason: CloseReason::UnknownCommand,
                reply: Some(Reply::Session(SessionStatus::error(
                    crate::sam::reply::ReplyResult::I2pError,
                    Some(format!("unknown command {}", observed.observed)),
                ))),
            }
        }
        CommandOutcome::UnknownAction(observed) => {
            tracing_warn_unknown_action(observed);
            DispatchOutcome::Close {
                close_reason: CloseReason::UnknownCommand,
                reply: Some(Reply::Session(SessionStatus::error(
                    crate::sam::reply::ReplyResult::I2pError,
                    Some(format!("unknown action {}", observed.observed)),
                ))),
            }
        }
        CommandOutcome::Malformed(malformed) => DispatchOutcome::Malformed {
            reason: malformed.reason,
            reply: Reply::Session(SessionStatus::error(
                crate::sam::reply::ReplyResult::I2pError,
                Some(format!("malformed command: {:?}", malformed.reason)),
            )),
        },
        CommandOutcome::Unsupported(unsupported) => handle_unsupported(&state, unsupported),
        CommandOutcome::Recognised(command) => {
            handle_recognised(state, command, server_max, private_datagram_children)
        }
    }
}

fn tracing_warn_unknown(_observed: &crate::sam::command::UnknownCommand) {}
fn tracing_warn_unknown_action(_observed: &crate::sam::command::UnknownCommand) {}

fn handle_recognised(
    state: ServerConnectionState,
    command: &Command,
    server_max: crate::sam::version::SamVersion,
    private_datagram_children: bool,
) -> DispatchOutcome {
    match command.kind() {
        CommandKind::HelloVersion => handle_hello(state, command, server_max),
        CommandKind::DestGenerate => handle_dest_generate(state),
        CommandKind::SessionCreate => handle_session_create(state, command),
        CommandKind::SessionAdd => handle_session_add(state, command, private_datagram_children),
        CommandKind::SessionRemove => handle_session_remove(state, command),
        CommandKind::StreamConnect => handle_stream_connect(state, command),
        CommandKind::StreamAccept => handle_stream_accept(command),
        CommandKind::StreamForward => handle_stream_forward(state, command),
        CommandKind::NamingLookup => handle_naming_lookup(state, command),
        CommandKind::Ping => handle_ping(state, command),
        CommandKind::Pong => handle_pong(state),
        CommandKind::Quit => DispatchOutcome::Close {
            close_reason: CloseReason::ClientQuit,
            reply: None,
        },
        CommandKind::Auth | CommandKind::Datagram | CommandKind::Raw => {
            handle_recognized_unsupported(state, command.kind())
        }
    }
}

fn handle_recognized_unsupported(
    state: ServerConnectionState,
    kind: CommandKind,
) -> DispatchOutcome {
    let _ = state;
    DispatchOutcome::Unsupported {
        reason: UnsupportedReason::UnsupportedCommandFamily(kind.as_str().to_owned()),
        reply: Reply::Session(SessionStatus::error(
            crate::sam::reply::ReplyResult::NotImplemented,
            Some("SAM 3.1 command is not supported".to_owned()),
        )),
    }
}

fn handle_hello(
    state: ServerConnectionState,
    command: &Command,
    server_max: crate::sam::version::SamVersion,
) -> DispatchOutcome {
    if !matches!(state, ServerConnectionState::AwaitHello) {
        return DispatchOutcome::Close {
            close_reason: CloseReason::MalformedLine,
            reply: Some(Reply::Hello(crate::sam::reply::HelloReply::no_version(
                Some("HELLO VERSION already negotiated".to_owned()),
            ))),
        };
    }
    let versions = match extract_versions(command) {
        Ok(versions) => versions,
        Err(reason) => {
            return DispatchOutcome::Malformed {
                reason,
                reply: Reply::Hello(crate::sam::reply::HelloReply::no_version(Some(
                    "bad version literal".to_owned(),
                ))),
            };
        }
    };
    let (min, max) = versions;
    let requested_min = min.unwrap_or(MIN_SUPPORTED_VERSION);
    let requested_max = max.unwrap_or(server_max);
    let overlap = crate::sam::version::negotiate_with_server_range(
        requested_min,
        requested_max,
        MIN_SUPPORTED_VERSION,
        server_max,
    );
    match overlap {
        crate::sam::version::NegotiatedVersion::Agreed(version) => DispatchOutcome::Advance {
            state: ServerConnectionState::UtilityReady { version },
            reply: Some(Reply::Hello(crate::sam::reply::HelloReply::ok(version))),
        },
        crate::sam::version::NegotiatedVersion::NoOverlap { .. } => {
            tracing_warn_no_version(requested_min, requested_max);
            DispatchOutcome::Close {
                close_reason: CloseReason::VersionMismatch,
                reply: Some(Reply::Hello(crate::sam::reply::HelloReply::no_version(
                    Some("no overlap with server version set".to_owned()),
                ))),
            }
        }
    }
}

fn tracing_warn_no_version(
    _min: crate::sam::version::SamVersion,
    _max: crate::sam::version::SamVersion,
) {
}

fn handle_dest_generate(state: ServerConnectionState) -> DispatchOutcome {
    match state {
        ServerConnectionState::AwaitHello => DispatchOutcome::Close {
            close_reason: CloseReason::MalformedLine,
            reply: Some(Reply::Dest(crate::sam::reply::DestReply::error(
                crate::sam::reply::ReplyResult::I2pError,
                Some("DEST GENERATE before HELLO".to_owned()),
            ))),
        },
        ServerConnectionState::UtilityReady { .. }
        | ServerConnectionState::SessionControl { .. } => {
            // DEST GENERATE is a utility command; the daemon is
            // responsible for executing `dest_generate` and replying
            // with the real `PUB`/`PRIV`. We mark Stay so the caller
            // can drop the command into a separate codepath that
            // bypasses session ownership.
            DispatchOutcome::Stay { reply: None }
        }
        ServerConnectionState::Closed => DispatchOutcome::Close {
            close_reason: CloseReason::MalformedLine,
            reply: None,
        },
    }
}

fn handle_session_create(state: ServerConnectionState, command: &Command) -> DispatchOutcome {
    match state {
        ServerConnectionState::AwaitHello => DispatchOutcome::Close {
            close_reason: CloseReason::MalformedLine,
            reply: Some(Reply::Session(SessionStatus::error(
                crate::sam::reply::ReplyResult::I2pError,
                Some("SESSION CREATE before HELLO".to_owned()),
            ))),
        },
        ServerConnectionState::UtilityReady { version } => {
            if (command.value("FROM_PORT").is_some() || command.value("TO_PORT").is_some())
                && version < crate::sam::version::SamVersion::const_new(3, 2)
            {
                return DispatchOutcome::Unsupported {
                    reason: UnsupportedReason::UnsupportedCommandFamily(
                        "SESSION CREATE I2CP ports require SAM 3.2".to_owned(),
                    ),
                    reply: Reply::Session(SessionStatus::error(
                        crate::sam::reply::ReplyResult::NotImplemented,
                        Some("FROM_PORT and TO_PORT require SAM 3.2 or newer".to_owned()),
                    )),
                };
            }
            let request = match build_session_create_request(command) {
                Ok(request) => request,
                Err(error) => {
                    return DispatchOutcome::Malformed {
                        reason: MalformedReason::InvalidQuoting,
                        reply: Reply::Session(SessionStatus::error(
                            map_session_create_error_to_result(&error),
                            Some(format!("{error}")),
                        )),
                    };
                }
            };
            if command.value("sam.udp.host").is_some() || command.value("sam.udp.port").is_some() {
                return DispatchOutcome::Unsupported {
                    reason: UnsupportedReason::UnsupportedCommandFamily(
                        "per-session SAM UDP bind options are not supported".to_owned(),
                    ),
                    reply: Reply::Session(SessionStatus::error(
                        crate::sam::reply::ReplyResult::NotImplemented,
                        Some("SAM UDP binding is configured at the daemon level".to_owned()),
                    )),
                };
            }
            if request.style == crate::sam::session_create::SessionCreateStyle::Stream
                && [
                    "PORT",
                    "HOST",
                    "PROTOCOL",
                    "HEADER",
                    "LISTEN_PORT",
                    "LISTEN_PROTOCOL",
                ]
                .iter()
                .any(|key| command.value(key).is_some())
            {
                return DispatchOutcome::Malformed {
                    reason: MalformedReason::InvalidPort,
                    reply: Reply::Session(SessionStatus::error(
                        crate::sam::reply::ReplyResult::I2pError,
                        Some("datagram routing options are invalid for STYLE=STREAM".to_owned()),
                    )),
                };
            }
            if request.style == crate::sam::session_create::SessionCreateStyle::Primary
                && version < crate::sam::version::SamVersion::const_new(3, 3)
            {
                return DispatchOutcome::Unsupported {
                    reason: UnsupportedReason::UnsupportedCommandFamily(
                        "SESSION CREATE STYLE=PRIMARY requires SAM 3.3".to_owned(),
                    ),
                    reply: Reply::Session(SessionStatus::error(
                        crate::sam::reply::ReplyResult::NotImplemented,
                        Some("PRIMARY sessions require SAM 3.3".to_owned()),
                    )),
                };
            }
            if request.style == crate::sam::session_create::SessionCreateStyle::Primary
                && [
                    "FROM_PORT",
                    "TO_PORT",
                    "PORT",
                    "HOST",
                    "PROTOCOL",
                    "LISTEN_PORT",
                    "LISTEN_PROTOCOL",
                    "HEADER",
                ]
                .iter()
                .any(|key| command.value(key).is_some())
            {
                return DispatchOutcome::Malformed {
                    reason: MalformedReason::InvalidPort,
                    reply: Reply::Session(SessionStatus::error(
                        crate::sam::reply::ReplyResult::I2pError,
                        Some(
                            "PRIMARY sessions cannot set per-subsesson routing options".to_owned(),
                        ),
                    )),
                };
            }
            DispatchOutcome::RequireSessionCreate {
                request: Box::new(request),
            }
        }
        ServerConnectionState::SessionControl { .. } => DispatchOutcome::Stay {
            reply: Some(Reply::Session(SessionStatus::error(
                crate::sam::reply::ReplyResult::I2pError,
                Some("SESSION CREATE already executed on this control socket".to_owned()),
            ))),
        },
        ServerConnectionState::Closed => DispatchOutcome::Close {
            close_reason: CloseReason::MalformedLine,
            reply: None,
        },
    }
}

fn build_session_create_request(
    command: &Command,
) -> Result<SessionCreateRequest, crate::sam::session_create::SessionCreateError> {
    let id = command.value("ID").unwrap_or("");
    let style = command.value("STYLE").unwrap_or("");
    let destination = command.value("DESTINATION").unwrap_or("");
    crate::sam::session_create::parse_session_create_with_ports(
        id,
        style,
        destination,
        command.value("FROM_PORT"),
        command.value("TO_PORT"),
    )
}

fn handle_session_add(
    state: ServerConnectionState,
    command: &Command,
    private_datagram_children: bool,
) -> DispatchOutcome {
    let ServerConnectionState::SessionControl {
        session_id,
        version,
        primary: true,
        ..
    } = state
    else {
        return DispatchOutcome::Unsupported {
            reason: UnsupportedReason::UnsupportedCommandFamily(
                "SESSION ADD requires PRIMARY".to_owned(),
            ),
            reply: Reply::Session(SessionStatus::error(
                crate::sam::reply::ReplyResult::InvalidId,
                Some("SESSION ADD requires a live PRIMARY control session".to_owned()),
            )),
        };
    };
    if version < crate::sam::version::SamVersion::const_new(3, 3) {
        return DispatchOutcome::Unsupported {
            reason: UnsupportedReason::UnsupportedCommandFamily(
                "SESSION ADD requires SAM 3.3".to_owned(),
            ),
            reply: Reply::Session(SessionStatus::error(
                crate::sam::reply::ReplyResult::NotImplemented,
                Some("SESSION ADD requires SAM 3.3".to_owned()),
            )),
        };
    }
    if private_datagram_children
        && !command
            .value("STYLE")
            .is_some_and(|style| style.eq_ignore_ascii_case("STREAM"))
    {
        return match crate::sam::command::parse_private_datagram_child(command) {
            Ok(child) => DispatchOutcome::RequirePrivateDatagramChild {
                primary_id: session_id,
                child: Box::new(child),
            },
            Err(error) => DispatchOutcome::Malformed {
                reason: MalformedReason::InvalidQuoting,
                reply: Reply::Session(SessionStatus::error(
                    crate::sam::reply::ReplyResult::I2pError,
                    Some(format!("invalid private SESSION ADD: {error:?}")),
                )),
            },
        };
    }
    match crate::sam::command::parse_session_add(command) {
        Ok(request) => DispatchOutcome::RequireSessionAdd {
            primary_id: session_id,
            request: Box::new(request),
        },
        Err(error) => DispatchOutcome::Malformed {
            reason: MalformedReason::InvalidQuoting,
            reply: Reply::Session(SessionStatus::error(
                crate::sam::reply::ReplyResult::I2pError,
                Some(format!("invalid SESSION ADD: {error:?}")),
            )),
        },
    }
}

fn handle_session_remove(state: ServerConnectionState, command: &Command) -> DispatchOutcome {
    let ServerConnectionState::SessionControl {
        session_id,
        version,
        primary: true,
        ..
    } = state
    else {
        return DispatchOutcome::Unsupported {
            reason: UnsupportedReason::UnsupportedCommandFamily(
                "SESSION REMOVE requires PRIMARY".to_owned(),
            ),
            reply: Reply::Session(SessionStatus::error(
                crate::sam::reply::ReplyResult::InvalidId,
                Some("SESSION REMOVE requires a live PRIMARY control session".to_owned()),
            )),
        };
    };
    if version < crate::sam::version::SamVersion::const_new(3, 3) {
        return DispatchOutcome::Unsupported {
            reason: UnsupportedReason::UnsupportedCommandFamily(
                "SESSION REMOVE requires SAM 3.3".to_owned(),
            ),
            reply: Reply::Session(SessionStatus::error(
                crate::sam::reply::ReplyResult::NotImplemented,
                Some("SESSION REMOVE requires SAM 3.3".to_owned()),
            )),
        };
    }
    if command.options().len() != 1 || command.value("ID").is_none() {
        return DispatchOutcome::Malformed {
            reason: MalformedReason::InvalidQuoting,
            reply: Reply::Session(SessionStatus::error(
                crate::sam::reply::ReplyResult::I2pError,
                Some("SESSION REMOVE accepts only ID".to_owned()),
            )),
        };
    }
    match command.value("ID") {
        Some(child_id)
            if !child_id.is_empty() && child_id.len() <= crate::sam::MAX_SAM_SESSION_ID_BYTES =>
        {
            DispatchOutcome::RequireSessionRemove {
                primary_id: session_id,
                child_id: child_id.to_owned(),
            }
        }
        _ => DispatchOutcome::Malformed {
            reason: MalformedReason::MissingRequiredOption(
                crate::sam::command::MissingOption::SessionId,
            ),
            reply: Reply::Session(SessionStatus::error(
                crate::sam::reply::ReplyResult::I2pError,
                Some("SESSION REMOVE requires ID".to_owned()),
            )),
        },
    }
}

fn map_session_create_error_to_result(
    error: &crate::sam::session_create::SessionCreateError,
) -> crate::sam::reply::ReplyResult {
    use crate::sam::session_create::SessionCreateError;
    match error {
        SessionCreateError::MissingId
        | SessionCreateError::MissingStyle
        | SessionCreateError::MissingDestination
        | SessionCreateError::UnsupportedStyle(_)
        | SessionCreateError::InvalidDestination(_) => crate::sam::reply::ReplyResult::I2pError,
        SessionCreateError::PrivateDestination(_) | SessionCreateError::Base64(_) => {
            crate::sam::reply::ReplyResult::InvalidKey
        }
        SessionCreateError::InvalidFromPort(_) | SessionCreateError::InvalidToPort(_) => {
            crate::sam::reply::ReplyResult::I2pError
        }
    }
}

fn handle_stream_forward(state: ServerConnectionState, command: &Command) -> DispatchOutcome {
    if matches!(state, ServerConnectionState::AwaitHello) {
        return DispatchOutcome::Close {
            close_reason: CloseReason::MalformedLine,
            reply: Some(Reply::Stream(StreamStatus::error(
                crate::sam::reply::ReplyResult::I2pError,
                Some("STREAM FORWARD before HELLO".to_owned()),
            ))),
        };
    }
    match parse_stream_forward(command) {
        Ok(request) => DispatchOutcome::RequireStreamForward {
            request: Box::new(request),
        },
        Err(error) => DispatchOutcome::Malformed {
            reason: MalformedReason::InvalidQuoting,
            reply: Reply::Stream(StreamStatus::error(
                match error {
                    crate::sam::forward::StreamForwardError::UnsupportedSsl => {
                        crate::sam::reply::ReplyResult::NotImplemented
                    }
                    crate::sam::forward::StreamForwardError::InvalidId => {
                        crate::sam::reply::ReplyResult::InvalidId
                    }
                    crate::sam::forward::StreamForwardError::InvalidHost(_)
                    | crate::sam::forward::StreamForwardError::InvalidPort(_) => {
                        crate::sam::reply::ReplyResult::InvalidKey
                    }
                    _ => crate::sam::reply::ReplyResult::I2pError,
                },
                Some(error.to_string()),
            )),
        },
    }
}

fn handle_stream_connect(state: ServerConnectionState, command: &Command) -> DispatchOutcome {
    let version = match state {
        ServerConnectionState::UtilityReady { version }
        | ServerConnectionState::SessionControl { version, .. } => version,
        ServerConnectionState::AwaitHello | ServerConnectionState::Closed => {
            return DispatchOutcome::Close {
                close_reason: CloseReason::MalformedLine,
                reply: Some(Reply::Stream(StreamStatus::error(
                    crate::sam::reply::ReplyResult::I2pError,
                    Some("STREAM CONNECT before HELLO".to_owned()),
                ))),
            };
        }
    };
    if (command.value("FROM_PORT").is_some() || command.value("TO_PORT").is_some())
        && version < crate::sam::version::SamVersion::const_new(3, 2)
    {
        return DispatchOutcome::Unsupported {
            reason: UnsupportedReason::StreamConnectPortOptionUnsupported,
            reply: Reply::Stream(StreamStatus::error(
                crate::sam::reply::ReplyResult::NotImplemented,
                Some("FROM_PORT and TO_PORT require SAM 3.2 or newer".to_owned()),
            )),
        };
    }
    match parse_stream_connect(command) {
        Ok(request) => DispatchOutcome::RequireStreamConnect {
            request: Box::new(request),
        },
        Err(error) => DispatchOutcome::Malformed {
            reason: stream_connect_error_to_malformed(&error),
            reply: Reply::Stream(StreamStatus::error(
                stream_connect_error_to_result(&error),
                Some(format!("{error}")),
            )),
        },
    }
}

fn handle_stream_accept(command: &Command) -> DispatchOutcome {
    match parse_stream_accept(command) {
        Ok(request) => DispatchOutcome::RequireStreamAccept {
            request: Box::new(request),
        },
        Err(error) => DispatchOutcome::Malformed {
            reason: stream_accept_error_to_malformed(&error),
            reply: Reply::Stream(StreamStatus::error(
                stream_accept_error_to_result(&error),
                Some(format!("{error}")),
            )),
        },
    }
}

fn stream_connect_error_to_malformed(error: &StreamConnectError) -> MalformedReason {
    match error {
        StreamConnectError::MissingId => {
            MalformedReason::MissingRequiredOption(crate::sam::command::MissingOption::SessionId)
        }
        StreamConnectError::MissingDestination => MalformedReason::MissingRequiredOption(
            crate::sam::command::MissingOption::SessionDestination,
        ),
        StreamConnectError::InvalidSilent(_) | StreamConnectError::InvalidId => {
            MalformedReason::InvalidQuoting
        }
        StreamConnectError::InvalidFromPort(_) | StreamConnectError::InvalidToPort(_) => {
            MalformedReason::InvalidPort
        }
    }
}

fn stream_connect_error_to_result(error: &StreamConnectError) -> crate::sam::reply::ReplyResult {
    match error {
        StreamConnectError::MissingId
        | StreamConnectError::MissingDestination
        | StreamConnectError::InvalidSilent(_)
        | StreamConnectError::InvalidFromPort(_)
        | StreamConnectError::InvalidToPort(_) => crate::sam::reply::ReplyResult::I2pError,
        StreamConnectError::InvalidId => crate::sam::reply::ReplyResult::InvalidId,
    }
}

fn stream_accept_error_to_malformed(error: &StreamAcceptError) -> MalformedReason {
    match error {
        StreamAcceptError::MissingId => {
            MalformedReason::MissingRequiredOption(crate::sam::command::MissingOption::SessionId)
        }
        StreamAcceptError::InvalidSilent(_) | StreamAcceptError::InvalidId => {
            MalformedReason::InvalidQuoting
        }
    }
}

fn stream_accept_error_to_result(error: &StreamAcceptError) -> crate::sam::reply::ReplyResult {
    match error {
        StreamAcceptError::MissingId | StreamAcceptError::InvalidSilent(_) => {
            crate::sam::reply::ReplyResult::I2pError
        }
        StreamAcceptError::InvalidId => crate::sam::reply::ReplyResult::InvalidId,
    }
}

/// Successful outcome of a `STREAM CONNECT` follow-up executed by the
/// daemon. The runtime already advanced the per-stream state machine
/// to `Established`; this payload carries the data the per-stream
/// socket task uses to drive the raw-mode transition.
#[derive(Debug)]
pub struct StreamConnectApplied {
    /// Stream id assigned by the registry.
    pub stream_id: u32,
    /// Destination identifier (forwarded to the raw-mode handoff).
    pub destination_id: DestinationId,
    /// Owning SAM session identifier.
    pub session_id: SamSessionId,
    /// Streaming connection id on the local `StreamingManager`.
    pub connection_id: i2pr_client::streaming::connection::ConnectionId,
    /// Peer destination supplied to STREAM CONNECT.
    pub peer_destination: i2pr_client::streaming::manager::RemoteDestination,
    /// `true` when `SILENT=true` was supplied on STREAM CONNECT.
    pub silent: bool,
}

/// Failed outcome of a `STREAM CONNECT` follow-up.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StreamConnectFailed {
    /// Protocol-level result vocabulary.
    pub result: crate::sam::reply::ReplyResult,
    /// Human-readable diagnostic message.
    pub message: String,
}

/// Successful outcome of a `STREAM ACCEPT` follow-up.
#[derive(Debug)]
pub struct StreamAcceptApplied {
    /// Stream id assigned by the registry.
    pub stream_id: u32,
    /// Destination identifier (forwarded to the raw-mode handoff).
    pub destination_id: DestinationId,
    /// Owning SAM session identifier.
    pub session_id: SamSessionId,
    /// Streaming connection id on the receiver-mirror
    /// `StreamingManager`.
    pub connection_id: i2pr_client::streaming::connection::ConnectionId,
    /// Authenticated peer destination extracted from the inbound SYN.
    pub peer_destination: i2pr_client::streaming::manager::RemoteDestination,
    /// Optional public Destination Base64 text from the locally-owned
    /// peer bridge, when the inbound SYN came from another destination
    /// the SAM service already manages. The non-silent ACCEPT path
    /// must write this line before raw bytes;
    /// the SAM service produces it from the peer's `Arc<DestinationIdentity>`,
    /// never from the inbound request or any test fixture.
    pub peer_destination_b64: Option<String>,
    /// `true` when `SILENT=true` was supplied on STREAM ACCEPT.
    pub silent: bool,
}

/// Failed outcome of a `STREAM ACCEPT` follow-up.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StreamAcceptFailed {
    /// Protocol-level result vocabulary.
    pub result: crate::sam::reply::ReplyResult,
    /// Human-readable diagnostic message.
    pub message: String,
}

/// Successful outcome of a STREAM FORWARD registration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StreamForwardApplied {
    /// Opaque owner token held by the forwarding control socket.
    pub owner: u64,
}

/// Failed outcome of a STREAM FORWARD registration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StreamForwardFailed {
    /// Protocol-level result vocabulary.
    pub result: crate::sam::reply::ReplyResult,
    /// Human-readable diagnostic message.
    pub message: String,
}

/// Successful outcome of a local naming lookup.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamingLookupApplied {
    /// Canonical public Destination text.
    pub value: String,
    /// Validated LeaseSet options to include when requested.
    pub options: Vec<(String, String)>,
}

/// Failed outcome of a local naming lookup.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamingLookupFailed {
    /// Protocol-level result vocabulary.
    pub result: crate::sam::reply::ReplyResult,
    /// Human-readable diagnostic message.
    pub message: String,
}

/// Encode the per-connection raw-mode handoff into the
/// dispatch outcome.
#[derive(Debug)]
pub enum StreamRawTransition {
    /// STREAM CONNECT succeeded; the runtime is `Established` and the
    /// socket should be handed to the raw driver.
    Connect {
        /// Stream id assigned by the registry.
        stream_id: u32,
        /// Destination identifier.
        destination_id: DestinationId,
        /// Owning SAM session identifier.
        session_id: SamSessionId,
        /// Streaming connection id on the local `StreamingManager`.
        connection_id: i2pr_client::streaming::connection::ConnectionId,
        /// Peer destination supplied to STREAM CONNECT.
        peer_destination: i2pr_client::streaming::manager::RemoteDestination,
        /// `true` when `SILENT=true` was supplied on STREAM CONNECT.
        silent: bool,
    },
    /// STREAM ACCEPT observed an inbound SYN, accepted it, and the
    /// receiver-mirror connection is `Established`; the socket should
    /// be handed to the raw driver.
    Accept {
        /// Stream id assigned by the registry.
        stream_id: u32,
        /// Destination identifier.
        destination_id: DestinationId,
        /// Owning SAM session identifier.
        session_id: SamSessionId,
        /// Streaming connection id on the receiver-mirror
        /// `StreamingManager`.
        connection_id: i2pr_client::streaming::connection::ConnectionId,
        /// Authenticated peer destination extracted from the inbound SYN.
        peer_destination: i2pr_client::streaming::manager::RemoteDestination,
        /// Optional public Destination Base64 text from the locally-owned
        /// peer bridge. The non-silent ACCEPT path writes this line
        /// before raw bytes when `silent == false`.
        peer_destination_b64: Option<String>,
        /// `true` when `SILENT=true` was supplied on STREAM ACCEPT.
        silent: bool,
    },
}

/// Convert the daemon's `STREAM CONNECT` follow-up outcome into the
/// per-connection dispatch outcome. The runtime returns
/// [`DispatchOutcome::StreamRawMode`] on success so the daemon
/// transitions to raw byte mode after writing the `STREAM STATUS
/// RESULT=OK` reply; the previous Stay-only behaviour is retained
/// for callers that explicitly want to stay in line mode.
pub fn apply_stream_connect_outcome(
    outcome: Result<StreamConnectApplied, StreamConnectFailed>,
) -> DispatchOutcome {
    match outcome {
        Ok(applied) => DispatchOutcome::StreamRawMode {
            stream_id: applied.stream_id,
            transition: StreamRawTransition::Connect {
                stream_id: applied.stream_id,
                destination_id: applied.destination_id,
                session_id: applied.session_id,
                connection_id: applied.connection_id,
                peer_destination: applied.peer_destination,
                silent: applied.silent,
            },
        },
        Err(failed) => DispatchOutcome::Close {
            close_reason: CloseReason::MalformedLine,
            reply: Some(Reply::Stream(StreamStatus::error(
                failed.result,
                Some(failed.message),
            ))),
        },
    }
}

/// Convert the daemon's `STREAM ACCEPT` follow-up outcome into the
/// per-connection dispatch outcome.
pub fn apply_stream_accept_outcome(
    outcome: Result<StreamAcceptApplied, StreamAcceptFailed>,
) -> DispatchOutcome {
    match outcome {
        Ok(applied) => DispatchOutcome::StreamRawMode {
            stream_id: applied.stream_id,
            transition: StreamRawTransition::Accept {
                stream_id: applied.stream_id,
                destination_id: applied.destination_id,
                session_id: applied.session_id,
                connection_id: applied.connection_id,
                peer_destination: applied.peer_destination,
                peer_destination_b64: applied.peer_destination_b64,
                silent: applied.silent,
            },
        },
        Err(failed) => DispatchOutcome::Close {
            close_reason: CloseReason::MalformedLine,
            reply: Some(Reply::Stream(StreamStatus::error(
                failed.result,
                Some(failed.message),
            ))),
        },
    }
}

/// Converts a daemon forward-registration result to a STREAM STATUS reply.
pub fn apply_stream_forward_outcome(
    outcome: Result<StreamForwardApplied, StreamForwardFailed>,
) -> DispatchOutcome {
    match outcome {
        Ok(_) => DispatchOutcome::Stay {
            reply: Some(Reply::Stream(StreamStatus::ok())),
        },
        Err(failed) => DispatchOutcome::Stay {
            reply: Some(Reply::Stream(StreamStatus::error(
                failed.result,
                Some(failed.message),
            ))),
        },
    }
}

/// Converts a local naming result to a NAMING REPLY.
pub fn apply_naming_lookup_outcome(
    name: String,
    outcome: Result<NamingLookupApplied, NamingLookupFailed>,
) -> DispatchOutcome {
    match outcome {
        Ok(applied) => DispatchOutcome::Stay {
            reply: Some(Reply::Naming(
                crate::sam::reply::NamingReply::ok_with_options(applied.value, applied.options)
                    .with_name(name),
            )),
        },
        Err(failed) => DispatchOutcome::Stay {
            reply: Some(Reply::Naming(
                crate::sam::reply::NamingReply::error(failed.result, Some(failed.message))
                    .with_name(name),
            )),
        },
    }
}

fn handle_naming_lookup(state: ServerConnectionState, command: &Command) -> DispatchOutcome {
    if matches!(state, ServerConnectionState::AwaitHello) {
        return DispatchOutcome::Close {
            close_reason: CloseReason::MalformedLine,
            reply: Some(Reply::Naming(crate::sam::reply::NamingReply::error(
                crate::sam::reply::ReplyResult::I2pError,
                Some("NAMING LOOKUP before HELLO".to_owned()),
            ))),
        };
    }
    match parse_naming_lookup(command) {
        Ok(request) => DispatchOutcome::RequireNamingLookup {
            request: Box::new(request),
        },
        Err(error) => DispatchOutcome::Stay {
            reply: Some(Reply::Naming(crate::sam::reply::NamingReply::error(
                match error {
                    crate::sam::naming::NamingLookupError::InvalidOptions => {
                        crate::sam::reply::ReplyResult::NotImplemented
                    }
                    crate::sam::naming::NamingLookupError::InvalidName => {
                        crate::sam::reply::ReplyResult::InvalidName
                    }
                    crate::sam::naming::NamingLookupError::InvalidKey => {
                        crate::sam::reply::ReplyResult::InvalidKey
                    }
                    crate::sam::naming::NamingLookupError::KeyNotFound => {
                        crate::sam::reply::ReplyResult::KeyNotFound
                    }
                },
                Some(error.to_string()),
            ))),
        },
    }
}

fn handle_ping(state: ServerConnectionState, command: &Command) -> DispatchOutcome {
    let _ = state;
    let payload = command.action_target();
    let reply = match payload {
        Some(payload) => Reply::Pong(crate::sam::reply::PongReply::echo(payload.to_owned())),
        None => Reply::Pong(crate::sam::reply::PongReply::empty()),
    };
    DispatchOutcome::Stay { reply: Some(reply) }
}

fn handle_pong(_state: ServerConnectionState) -> DispatchOutcome {
    DispatchOutcome::Stay { reply: None }
}

fn handle_unsupported(
    _state: &ServerConnectionState,
    unsupported: &crate::sam::command::Unsupported,
) -> DispatchOutcome {
    let reply = match unsupported.kind {
        CommandKind::SessionCreate => Reply::Session(SessionStatus::error(
            crate::sam::reply::ReplyResult::NotImplemented,
            Some(format!("{:?}", unsupported.reason)),
        )),
        CommandKind::StreamConnect | CommandKind::StreamAccept | CommandKind::StreamForward => {
            Reply::Stream(StreamStatus::error(
                crate::sam::reply::ReplyResult::NotImplemented,
                Some(format!("{:?}", unsupported.reason)),
            ))
        }
        CommandKind::NamingLookup => Reply::Naming(crate::sam::reply::NamingReply::error(
            crate::sam::reply::ReplyResult::NotImplemented,
            Some(format!("{:?}", unsupported.reason)),
        )),
        _ => Reply::Session(SessionStatus::error(
            crate::sam::reply::ReplyResult::NotImplemented,
            Some(format!("{:?}", unsupported.reason)),
        )),
    };
    DispatchOutcome::Stay { reply: Some(reply) }
}

/// Apply a successful or failed session-create transaction result to
/// the current state. Used by the daemon to convert the result of a
/// [`DispatchOutcome::RequireSessionCreate`] follow-up into the
/// final reply.
pub fn apply_session_outcome(
    state: ServerConnectionState,
    outcome: Result<SessionCreateApplied, SessionCreateFailed>,
) -> DispatchOutcome {
    match outcome {
        Ok(applied) => DispatchOutcome::Advance {
            state: ServerConnectionState::SessionControl {
                session_id: applied.session_id,
                destination_id: applied.destination_id,
                version: match state {
                    ServerConnectionState::UtilityReady { version } => version,
                    _ => crate::sam::version::MAX_SUPPORTED_VERSION,
                },
                primary: applied.style == crate::sam::session_create::SessionCreateStyle::Primary,
            },
            reply: Some(Reply::Session(SessionStatus::ok(
                &applied.private_destination_b64,
            ))),
        },
        Err(failed) => DispatchOutcome::Stay {
            reply: Some(Reply::Session(SessionStatus::error(
                failed.result,
                Some(failed.message),
            ))),
        },
    }
}

/// Successful session-create payload returned by the daemon.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionCreateApplied {
    /// Newly-created session identifier.
    pub session_id: SamSessionId,
    /// Newly-created destination identifier.
    pub destination_id: DestinationId,
    /// SAM public-destination Base64 text used for the session
    /// registry's peer-routing cache.
    pub public_destination_b64: String,
    /// SAM private-destination Base64 text used for the wire
    /// `SESSION STATUS RESULT=OK DESTINATION=...` reply.
    ///
    /// Per the SAM 3.1 specification, this is the **private**
    /// destination so the client can persist it for reconnect;
    /// clients retrieve the matching public key with
    /// `NAMING LOOKUP NAME=ME`.
    pub private_destination_b64: String,
    /// The owner style created on this control connection.
    pub style: crate::sam::session_create::SessionCreateStyle,
}

/// Failed session-create payload returned by the daemon.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionCreateFailed {
    /// Protocol-level result vocabulary.
    pub result: crate::sam::reply::ReplyResult,
    /// Human-readable diagnostic message.
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sam::parser::parse_line;
    use crate::sam::reply::ReplyResult;
    use crate::sam::version::SamVersion;

    fn hello() -> CommandOutcome {
        parse_line("HELLO VERSION MIN=3.1 MAX=3.1").expect("parse")
    }

    fn dest_generate() -> CommandOutcome {
        parse_line("DEST GENERATE SIGNATURE_TYPE=7").expect("parse")
    }

    fn session_create_transient(id: &str) -> CommandOutcome {
        parse_line(&format!(
            "SESSION CREATE STYLE=STREAM ID={id} DESTINATION=TRANSIENT"
        ))
        .expect("parse")
    }

    #[test]
    fn hello_from_await_hello_advances() {
        let outcome = dispatch(ServerConnectionState::AwaitHello, &hello());
        match outcome {
            DispatchOutcome::Advance {
                state: ServerConnectionState::UtilityReady { version },
                reply: Some(Reply::Hello(reply)),
            } => {
                assert_eq!(version, SamVersion::const_new(3, 1));
                assert_eq!(reply.result(), ReplyResult::Ok);
                assert_eq!(reply.version(), Some(SamVersion::const_new(3, 1)));
            }
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    #[test]
    fn hello_after_utility_ready_closes() {
        let state = ServerConnectionState::UtilityReady {
            version: crate::sam::version::MAX_SUPPORTED_VERSION,
        };
        let outcome = dispatch(state, &hello());
        assert!(matches!(
            outcome,
            DispatchOutcome::Close {
                close_reason: CloseReason::MalformedLine,
                ..
            }
        ));
    }

    #[test]
    fn session_create_before_hello_closes() {
        let outcome = dispatch(
            ServerConnectionState::AwaitHello,
            &session_create_transient("alpha"),
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::Close {
                close_reason: CloseReason::MalformedLine,
                ..
            }
        ));
    }

    #[test]
    fn session_create_in_utility_ready_requires_runtime() {
        let outcome = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            &session_create_transient("alpha"),
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::RequireSessionCreate { .. }
        ));
    }

    #[test]
    fn session_create_rejects_per_session_udp_bind_that_daemon_cannot_honor() {
        let command = parse_line(
            "SESSION CREATE STYLE=PRIMARY ID=primary DESTINATION=TRANSIENT sam.udp.port=7657",
        )
        .expect("parse command");
        let outcome = dispatch(
            ServerConnectionState::UtilityReady {
                version: SamVersion::const_new(3, 3),
            },
            &command,
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::Unsupported {
                reply: Reply::Session(_),
                ..
            }
        ));
    }

    #[test]
    fn primary_create_rejects_every_subsession_routing_option() {
        for option in ["LISTEN_PORT=1", "LISTEN_PROTOCOL=42"] {
            let command = parse_line(&format!(
                "SESSION CREATE STYLE=PRIMARY ID=primary DESTINATION=TRANSIENT {option}"
            ))
            .expect("parse primary command");
            assert!(matches!(
                dispatch(
                    ServerConnectionState::UtilityReady {
                        version: SamVersion::const_new(3, 3),
                    },
                    &command,
                ),
                DispatchOutcome::Malformed { .. }
            ));
        }
    }

    #[test]
    fn session_add_is_primary_scoped_and_preserves_datagram_routing() {
        let command = parse_line(
            "SESSION ADD STYLE=RAW ID=raw42 PORT=7655 PROTOCOL=42 LISTEN_PROTOCOL=43 LISTEN_PORT=44 HEADER=true",
        )
        .expect("parse SESSION ADD");
        let state = ServerConnectionState::SessionControl {
            session_id: SamSessionId::new("primary").expect("primary id"),
            destination_id: DestinationId::from_hash(i2pr_proto::Hash::from_bytes([4; 32])),
            version: SamVersion::const_new(3, 3),
            primary: true,
        };
        assert!(matches!(
            dispatch(state, &command),
            DispatchOutcome::RequireSessionAdd {
                request,
                primary_id,
            } if primary_id.as_str() == "primary"
                && request.id == "raw42"
                && request.protocol == 42
                && request.listen_protocol == 43
                && request.listen_port == 44
                && request.raw_header
        ));

        let non_primary = ServerConnectionState::SessionControl {
            session_id: SamSessionId::new("stream").expect("session id"),
            destination_id: DestinationId::from_hash(i2pr_proto::Hash::from_bytes([5; 32])),
            version: SamVersion::const_new(3, 3),
            primary: false,
        };
        assert!(matches!(
            dispatch(non_primary, &command),
            DispatchOutcome::Unsupported { .. }
        ));
    }

    #[test]
    fn session_remove_requires_only_a_bounded_child_id() {
        let state = || ServerConnectionState::SessionControl {
            session_id: SamSessionId::new("primary").expect("primary id"),
            destination_id: DestinationId::from_hash(i2pr_proto::Hash::from_bytes([6; 32])),
            version: SamVersion::const_new(3, 3),
            primary: true,
        };
        let valid = parse_line("SESSION REMOVE ID=child").expect("valid remove");
        assert!(matches!(
            dispatch(state(), &valid),
            DispatchOutcome::RequireSessionRemove { child_id, .. } if child_id == "child"
        ));
        let invalid_id = format!(
            "SESSION REMOVE ID={}",
            "x".repeat(crate::sam::MAX_SAM_SESSION_ID_BYTES + 1)
        );
        for invalid in ["SESSION REMOVE ID=child EXTRA=value", invalid_id.as_str()] {
            let command = parse_line(invalid).expect("parse remove");
            assert!(matches!(
                dispatch(state(), &command),
                DispatchOutcome::Malformed { .. }
            ));
        }
    }

    #[test]
    fn session_create_port_defaults_are_version_gated_and_typed() {
        let command = crate::sam::parser::parse_line(
            "SESSION CREATE STYLE=STREAM ID=alpha DESTINATION=TRANSIENT FROM_PORT=25 TO_PORT=110",
        )
        .expect("parse");
        let v31 = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::SamVersion::const_new(3, 1),
            },
            &command,
        );
        assert!(matches!(v31, DispatchOutcome::Unsupported { .. }));

        let v33 = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::SamVersion::const_new(3, 3),
            },
            &command,
        );
        assert!(matches!(
            v33,
            DispatchOutcome::RequireSessionCreate { request }
                if request.from_port == 25 && request.to_port == 110
        ));
    }

    #[test]
    fn session_create_in_session_control_is_rejected() {
        let session_id = SamSessionId::new("alpha").unwrap();
        let destination_id = DestinationId::from_hash(i2pr_proto::Hash::from_bytes([1_u8; 32]));
        let state = ServerConnectionState::SessionControl {
            session_id,
            destination_id,
            version: crate::sam::version::MAX_SUPPORTED_VERSION,
            primary: false,
        };
        let outcome = dispatch(state, &session_create_transient("beta"));
        match outcome {
            DispatchOutcome::Stay {
                reply: Some(Reply::Session(reply)),
            } => {
                assert_eq!(reply.result(), ReplyResult::I2pError);
            }
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    #[test]
    fn dest_generate_before_hello_closes() {
        let outcome = dispatch(ServerConnectionState::AwaitHello, &dest_generate());
        assert!(matches!(
            outcome,
            DispatchOutcome::Close {
                close_reason: CloseReason::MalformedLine,
                ..
            }
        ));
    }

    #[test]
    fn dest_generate_in_utility_ready_stays() {
        let outcome = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            &dest_generate(),
        );
        assert!(matches!(outcome, DispatchOutcome::Stay { reply: None }));
    }

    #[test]
    fn quit_closes() {
        let outcome = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            &parse_line("QUIT").expect("parse"),
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::Close {
                close_reason: CloseReason::ClientQuit,
                ..
            }
        ));
    }

    #[test]
    fn ping_echoes_payload() {
        let outcome = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            &parse_line("PING hello").expect("parse"),
        );
        match outcome {
            DispatchOutcome::Stay {
                reply: Some(Reply::Pong(reply)),
            } => {
                assert_eq!(reply.payload(), Some("hello"));
            }
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    #[test]
    fn stream_connect_returns_require_runtime_handshake() {
        let outcome = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            &parse_line("STREAM CONNECT ID=alpha DESTINATION=foo").expect("parse"),
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::RequireStreamConnect { .. }
        ));
    }

    #[test]
    fn stream_connect_port_options_require_sam_32_negotiation() {
        let command =
            crate::sam::parser::parse_line("STREAM CONNECT ID=alpha DESTINATION=foo TO_PORT=110")
                .expect("parse command");
        let outcome = dispatch(
            ServerConnectionState::SessionControl {
                session_id: SamSessionId::new("alpha").unwrap(),
                destination_id: DestinationId::from_hash(i2pr_proto::Hash::from_bytes([2; 32])),
                version: crate::sam::version::SamVersion::const_new(3, 1),
                primary: false,
            },
            &command,
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::Unsupported {
                reason: UnsupportedReason::StreamConnectPortOptionUnsupported,
                ..
            }
        ));

        let outcome = dispatch(
            ServerConnectionState::SessionControl {
                session_id: SamSessionId::new("alpha").unwrap(),
                destination_id: DestinationId::from_hash(i2pr_proto::Hash::from_bytes([2; 32])),
                version: crate::sam::version::SamVersion::const_new(3, 3),
                primary: false,
            },
            &command,
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::RequireStreamConnect { request }
                if request.from_port.is_none() && request.to_port == Some(110)
        ));
    }

    #[test]
    fn stream_accept_returns_require_runtime_handshake() {
        let outcome = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            &parse_line("STREAM ACCEPT ID=alpha").expect("parse"),
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::RequireStreamAccept { .. }
        ));
    }

    #[test]
    fn stream_forward_requires_daemon_registration() {
        let outcome = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            &parse_line("STREAM FORWARD ID=alpha PORT=1234 HOST=127.0.0.1").expect("parse"),
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::RequireStreamForward { .. }
        ));
    }

    #[test]
    fn stream_connect_missing_destination_is_malformed() {
        let outcome = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            &parse_line("STREAM CONNECT ID=alpha").expect("parse"),
        );
        match outcome {
            DispatchOutcome::Malformed {
                reply: Reply::Stream(_),
                ..
            } => {}
            other => panic!("expected malformed stream reply, got {other:?}"),
        }
    }

    #[test]
    fn unknown_command_closes() {
        let outcome = dispatch(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            &parse_line("WHAT AM I").expect("parse"),
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::Close {
                close_reason: CloseReason::UnknownCommand,
                ..
            }
        ));
    }

    #[test]
    fn apply_session_outcome_advances() {
        let session_id = SamSessionId::new("alpha").unwrap();
        let destination_id = DestinationId::from_hash(i2pr_proto::Hash::from_bytes([7_u8; 32]));
        let outcome = apply_session_outcome(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            Ok(SessionCreateApplied {
                session_id: session_id.clone(),
                destination_id,
                public_destination_b64: "PUB".to_owned(),
                private_destination_b64: "PRIV".to_owned(),
                style: crate::sam::session_create::SessionCreateStyle::Stream,
            }),
        );
        match outcome {
            DispatchOutcome::Advance {
                state:
                    ServerConnectionState::SessionControl {
                        session_id: ref advanced_id,
                        destination_id: advanced_dest,
                        ..
                    },
                reply: Some(Reply::Session(reply)),
            } => {
                assert_eq!(advanced_id, &session_id);
                assert_eq!(advanced_dest, destination_id);
                assert_eq!(reply.result(), ReplyResult::Ok);
                assert_eq!(reply.destination(), Some("PRIV"));
            }
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    #[test]
    fn apply_session_outcome_stays_on_failure() {
        let outcome = apply_session_outcome(
            ServerConnectionState::UtilityReady {
                version: crate::sam::version::MAX_SUPPORTED_VERSION,
            },
            Err(SessionCreateFailed {
                result: ReplyResult::DuplicatedId,
                message: "duplicate id".to_owned(),
            }),
        );
        match outcome {
            DispatchOutcome::Stay {
                reply: Some(Reply::Session(reply)),
            } => {
                assert_eq!(reply.result(), ReplyResult::DuplicatedId);
            }
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    #[test]
    fn no_overlap_hello_closes() {
        let outcome = dispatch(
            ServerConnectionState::AwaitHello,
            &parse_line("HELLO VERSION MIN=2.0 MAX=2.0").expect("parse"),
        );
        assert!(matches!(
            outcome,
            DispatchOutcome::Close {
                close_reason: CloseReason::VersionMismatch,
                ..
            }
        ));
    }
}
