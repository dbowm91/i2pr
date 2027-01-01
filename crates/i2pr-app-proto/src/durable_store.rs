//! Offline candidate only: bounded DurableStore vocabulary and host ownership model.
//! Not connected to the managed-app or manager protocol, filesystem, or SDK.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{AdministratorPrincipal, AppId, AppInstanceId, AppPrincipal, PublisherId, RequestId};

pub const CANDIDATE_VERSION: u8 = 1;
pub const CANDIDATE_APP_MINOR: u8 = 3;
pub const CANDIDATE_MANAGER_MINOR: u8 = 2;
pub const MAX_WIRE_BYTES: usize = 16_384;
pub const MAX_CHUNK: usize = 2_048;
pub const MAX_RECORD_BYTES: usize = 64 * 1024;
pub const MAX_SCOPE_BYTES: usize = 128 * 1024;
pub const MAX_TOTAL_BYTES: usize = 256 * 1024;
pub const MAX_SCOPES: usize = 4;
pub const MAX_RECORDS: u32 = 8;
pub const MAX_OPERATIONS: usize = 16;
pub const MAX_DEADLINE_MS: u32 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceProfile {
    Irc,
    Mail,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum StoreError {
    #[error("candidate version or grant unavailable")]
    Denied,
    #[error("invalid or unsupported operation")]
    Invalid,
    #[error("resource limit reached")]
    Capacity,
    #[error("session fence expired")]
    Fenced,
    #[error("conflicting operation or revision")]
    Conflict,
    #[error("record not found")]
    NotFound,
    #[error("clock or arithmetic invalid")]
    Clock,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Scope {
    publisher: PublisherId,
    app: AppId,
}

/// Non-serializable model attribution; only a trusted host may establish it.
/// It is not a live router grant or an authentication token.
#[derive(Clone, Debug)]
pub struct CandidateGrant {
    scope: Scope,
    instance: AppInstanceId,
    policy_generation: u64,
    owner_epoch: u64,
    profile: ReferenceProfile,
}

#[derive(Clone, Copy, Debug)]
pub struct CandidatePolicy {
    pub policy_generation: u64,
    pub owner_epoch: u64,
    pub profile: ReferenceProfile,
    pub advertised_minors: (u8, u8),
    pub explicitly_requested: bool,
    pub explicitly_granted: bool,
}

impl CandidateGrant {
    pub fn from_verified_policy(
        administrator: &AdministratorPrincipal,
        verified_principal: &AppPrincipal,
        policy: CandidatePolicy,
    ) -> Result<Self, StoreError> {
        if policy.advertised_minors != (CANDIDATE_APP_MINOR, CANDIDATE_MANAGER_MINOR)
            || !policy.explicitly_requested
            || !policy.explicitly_granted
            || policy.policy_generation == 0
            || policy.owner_epoch == 0
            || administrator.policy_generation() != Some(policy.policy_generation)
        {
            return Err(StoreError::Denied);
        }
        let publisher = verified_principal
            .publisher_id
            .clone()
            .ok_or(StoreError::Denied)?;
        if publisher.as_str().len() != 64
            || !publisher
                .as_str()
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(StoreError::Denied);
        }
        Ok(Self {
            scope: Scope {
                publisher,
                app: verified_principal.app_id.clone(),
            },
            instance: verified_principal.instance_id.clone(),
            policy_generation: policy.policy_generation,
            owner_epoch: policy.owner_epoch,
            profile: policy.profile,
        })
    }

    pub fn publisher(&self) -> &PublisherId {
        &self.scope.publisher
    }
    pub fn app(&self) -> &AppId {
        &self.scope.app
    }
    pub fn instance(&self) -> &AppInstanceId {
        &self.instance
    }
    pub const fn policy_generation(&self) -> u64 {
        self.policy_generation
    }
    pub const fn owner_epoch(&self) -> u64 {
        self.owner_epoch
    }
    pub const fn profile(&self) -> ReferenceProfile {
        self.profile
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Read {
        slot: u32,
        offset: u32,
        max_bytes: u32,
    },
    BeginReplace {
        operation: u32,
        slot: u32,
        expected_revision: u32,
        total_bytes: u32,
        timeout_ms: u32,
    },
    Append {
        operation: u32,
        offset: u32,
        bytes: Vec<u8>,
    },
    Commit {
        operation: u32,
    },
    Abort {
        operation: u32,
    },
    Status {
        operation: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u8,
    pub request_id: RequestId,
    pub command: Command,
}

impl Request {
    pub fn encode(&self) -> Result<Vec<u8>, StoreError> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|_| StoreError::Invalid)?;
        if bytes.len() > MAX_WIRE_BYTES {
            return Err(StoreError::Capacity);
        }
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, StoreError> {
        if bytes.is_empty() || bytes.len() > MAX_WIRE_BYTES {
            return Err(StoreError::Capacity);
        }
        let value: Self = serde_json::from_slice(bytes).map_err(|_| StoreError::Invalid)?;
        value.validate()?;
        Ok(value)
    }

    fn validate(&self) -> Result<(), StoreError> {
        if self.version != CANDIDATE_VERSION {
            return Err(StoreError::Denied);
        }
        let valid_slot = |slot: u32| (1..=MAX_RECORDS).contains(&slot);
        match &self.command {
            Command::Read {
                slot,
                offset,
                max_bytes,
            } if valid_slot(*slot)
                && (*offset as usize) <= MAX_RECORD_BYTES
                && (1..=MAX_CHUNK as u32).contains(max_bytes) => {}
            Command::BeginReplace {
                operation,
                slot,
                total_bytes,
                timeout_ms,
                ..
            } if *operation != 0
                && valid_slot(*slot)
                && (1..=MAX_RECORD_BYTES as u32).contains(total_bytes)
                && (1..=MAX_DEADLINE_MS).contains(timeout_ms) => {}
            Command::Append {
                operation,
                offset,
                bytes,
            } if *operation != 0
                && (*offset as usize) <= MAX_RECORD_BYTES
                && !bytes.is_empty()
                && bytes.len() <= MAX_CHUNK => {}
            Command::Commit { operation }
            | Command::Abort { operation }
            | Command::Status { operation }
                if *operation != 0 => {}
            _ => return Err(StoreError::Invalid),
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum OperationState {
    NotStarted,
    Staged,
    RolledBack,
    Committed { revision: u32 },
    Unknown,
}

/// If a submitted mutation's reply is lost, no local assertion of rollback
/// or success is possible. Reconcile against the trusted owner; never replay.
pub const fn lost_mutation_reply() -> OperationState {
    OperationState::Unknown
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    Data {
        revision: u32,
        offset: u32,
        bytes: Vec<u8>,
        eof: bool,
    },
    Outcome(OperationState),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    pub version: u8,
    pub request_id: RequestId,
    pub reply: Reply,
}

impl Response {
    pub fn encode(&self) -> Result<Vec<u8>, StoreError> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|_| StoreError::Invalid)?;
        if bytes.len() > MAX_WIRE_BYTES {
            return Err(StoreError::Capacity);
        }
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> Result<Self, StoreError> {
        if bytes.is_empty() || bytes.len() > MAX_WIRE_BYTES {
            return Err(StoreError::Capacity);
        }
        let value: Self = serde_json::from_slice(bytes).map_err(|_| StoreError::Invalid)?;
        value.validate()?;
        Ok(value)
    }
    fn validate(&self) -> Result<(), StoreError> {
        if self.version != CANDIDATE_VERSION {
            return Err(StoreError::Denied);
        }
        match &self.reply {
            Reply::Data {
                revision,
                offset,
                bytes,
                eof,
            } if *revision != 0
                && bytes.len() <= MAX_CHUNK
                && (*offset as usize).saturating_add(bytes.len()) <= MAX_RECORD_BYTES
                && (!bytes.is_empty() || *eof) =>
            {
                Ok(())
            }
            Reply::Outcome(OperationState::Committed { revision: 0 }) => Err(StoreError::Invalid),
            Reply::Outcome(_) => Ok(()),
            _ => Err(StoreError::Invalid),
        }
    }
}

#[cfg(test)]
mod model;
