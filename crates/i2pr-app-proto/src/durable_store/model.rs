use super::*;
use std::collections::BTreeMap;

#[derive(Clone)]
struct Record {
    revision: u32,
    bytes: Vec<u8>,
}

struct Pending {
    operation: u32,
    slot: u32,
    total: usize,
    deadline: u64,
    bytes: Vec<u8>,
}

struct Namespace {
    instance: AppInstanceId,
    policy_generation: u64,
    owner_epoch: u64,
    profile: ReferenceProfile,
    active: bool,
    last_clock: u64,
    records: BTreeMap<u32, Record>,
    pending: Option<Pending>,
    history: BTreeMap<u32, OperationState>,
}

impl Namespace {
    fn reserved_bytes(&self) -> usize {
        self.records.values().map(|r| r.bytes.len()).sum::<usize>()
            + self.pending.as_ref().map_or(0, |p| p.total)
    }

    fn rollback(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.history
                .insert(pending.operation, OperationState::RolledBack);
        }
    }

    fn status(&self, operation: u32) -> OperationState {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.operation == operation)
        {
            return OperationState::Staged;
        }
        self.history
            .get(&operation)
            .copied()
            .unwrap_or(OperationState::NotStarted)
    }

    fn check_clock(&mut self, now: u64) -> Result<(), StoreError> {
        if now < self.last_clock {
            return Err(StoreError::Clock);
        }
        self.last_clock = now;
        if self.pending.as_ref().is_some_and(|p| now >= p.deadline) {
            self.rollback();
        }
        Ok(())
    }
}

/// Single-owner in-memory qualification model. No persistence, I/O, network,
/// encryption, live grant or router integration. Numeric slots are synthetic
/// fixture identities, never file paths or application database selectors.
#[derive(Default)]
struct HostModel {
    scopes: BTreeMap<Scope, Namespace>,
}

impl HostModel {
    fn activate(&mut self, grant: &CandidateGrant) -> Result<(), StoreError> {
        if let Some(namespace) = self.scopes.get_mut(&grant.scope) {
            if grant.owner_epoch <= namespace.owner_epoch
                || grant.policy_generation < namespace.policy_generation
                || grant.profile != namespace.profile
            {
                return Err(StoreError::Fenced);
            }
            namespace.rollback();
            namespace.policy_generation = grant.policy_generation;
            namespace.owner_epoch = grant.owner_epoch;
            namespace.instance = grant.instance.clone();
            namespace.active = true;
            return Ok(());
        }
        if self.scopes.len() >= MAX_SCOPES {
            return Err(StoreError::Capacity);
        }
        self.scopes.insert(
            grant.scope.clone(),
            Namespace {
                instance: grant.instance.clone(),
                policy_generation: grant.policy_generation,
                owner_epoch: grant.owner_epoch,
                profile: grant.profile,
                active: true,
                last_clock: 0,
                records: BTreeMap::new(),
                pending: None,
                history: BTreeMap::new(),
            },
        );
        Ok(())
    }

    fn owner(&mut self, grant: &CandidateGrant) -> Result<&mut Namespace, StoreError> {
        let namespace = self
            .scopes
            .get_mut(&grant.scope)
            .ok_or(StoreError::Denied)?;
        if !namespace.active
            || namespace.owner_epoch != grant.owner_epoch
            || namespace.policy_generation != grant.policy_generation
            || namespace.instance != grant.instance
            || namespace.profile != grant.profile
        {
            return Err(StoreError::Fenced);
        }
        Ok(namespace)
    }

    /// Revoke/close the current exact session, retaining past terminal outcomes.
    fn revoke(&mut self, grant: &CandidateGrant) -> Result<(), StoreError> {
        let namespace = self.owner(grant)?;
        namespace.rollback();
        namespace.active = false;
        Ok(())
    }

    fn apply(
        &mut self,
        grant: &CandidateGrant,
        request: &Request,
        monotonic_ms: u64,
    ) -> Result<Reply, StoreError> {
        request.validate()?;
        let reserved = self
            .scopes
            .values()
            .map(Namespace::reserved_bytes)
            .sum::<usize>();
        let namespace = self.owner(grant)?;
        // Expire first, including the reservation's contribution to global bytes.
        let previous = namespace.reserved_bytes();
        namespace.check_clock(monotonic_ms)?;
        let reserved = reserved - previous + namespace.reserved_bytes();
        match &request.command {
            Command::Read {
                slot,
                offset,
                max_bytes,
            } => {
                let record = namespace.records.get(slot).ok_or(StoreError::NotFound)?;
                let start = *offset as usize;
                if start > record.bytes.len() {
                    return Err(StoreError::Invalid);
                }
                let end = (start + *max_bytes as usize).min(record.bytes.len());
                Ok(Reply::Data {
                    revision: record.revision,
                    offset: *offset,
                    bytes: record.bytes[start..end].to_vec(),
                    eof: end == record.bytes.len(),
                })
            }
            Command::BeginReplace {
                operation,
                slot,
                expected_revision,
                total_bytes,
                timeout_ms,
            } => {
                if namespace.pending.is_some() || namespace.history.contains_key(operation) {
                    return Err(StoreError::Conflict);
                }
                if namespace.history.len() >= MAX_OPERATIONS {
                    return Err(StoreError::Capacity);
                }
                let revision = namespace.records.get(slot).map_or(0, |r| r.revision);
                if revision != *expected_revision || revision == u32::MAX {
                    return Err(StoreError::Conflict);
                }
                let total = *total_bytes as usize;
                if namespace.reserved_bytes() + total > MAX_SCOPE_BYTES
                    || reserved + total > MAX_TOTAL_BYTES
                {
                    return Err(StoreError::Capacity);
                }
                let deadline = monotonic_ms
                    .checked_add(u64::from(*timeout_ms))
                    .ok_or(StoreError::Clock)?;
                namespace.pending = Some(Pending {
                    operation: *operation,
                    slot: *slot,
                    total,
                    deadline,
                    bytes: Vec::new(),
                });
                Ok(Reply::Outcome(OperationState::Staged))
            }
            Command::Append {
                operation,
                offset,
                bytes,
            } => {
                let pending = namespace.pending.as_mut().ok_or(StoreError::Conflict)?;
                if pending.operation != *operation
                    || pending.bytes.len() != *offset as usize
                    || pending.bytes.len() + bytes.len() > pending.total
                {
                    return Err(StoreError::Conflict);
                }
                pending.bytes.extend_from_slice(bytes);
                Ok(Reply::Outcome(OperationState::Staged))
            }
            Command::Commit { operation } => {
                let pending = namespace.pending.as_ref().ok_or(StoreError::Conflict)?;
                if pending.operation != *operation || pending.bytes.len() != pending.total {
                    return Err(StoreError::Conflict);
                }
                let revision = namespace
                    .records
                    .get(&pending.slot)
                    .map_or(1, |r| r.revision + 1);
                let pending = namespace.pending.take().ok_or(StoreError::Conflict)?;
                namespace.records.insert(
                    pending.slot,
                    Record {
                        revision,
                        bytes: pending.bytes,
                    },
                );
                let outcome = OperationState::Committed { revision };
                namespace.history.insert(*operation, outcome);
                Ok(Reply::Outcome(outcome))
            }
            Command::Abort { operation } => {
                if namespace.status(*operation) == OperationState::Staged {
                    namespace.rollback();
                }
                Ok(Reply::Outcome(namespace.status(*operation)))
            }
            Command::Status { operation } => Ok(Reply::Outcome(namespace.status(*operation))),
        }
    }
}

fn principal(publisher: char, app: &str, instance: u128) -> AppPrincipal {
    AppPrincipal {
        app_id: AppId::parse(app).unwrap(),
        instance_id: AppInstanceId::new(instance).unwrap(),
        publisher_id: Some(PublisherId::parse(publisher.to_string().repeat(64)).unwrap()),
    }
}

fn policy(epoch: u64, profile: ReferenceProfile) -> CandidatePolicy {
    CandidatePolicy {
        policy_generation: 7,
        owner_epoch: epoch,
        profile,
        advertised_minors: (CANDIDATE_APP_MINOR, CANDIDATE_MANAGER_MINOR),
        explicitly_requested: true,
        explicitly_granted: true,
    }
}

fn grant(publisher: char, app: &str, epoch: u64, profile: ReferenceProfile) -> CandidateGrant {
    CandidateGrant::from_verified_policy(
        &AdministratorPrincipal::from_trusted_local_policy(7).unwrap(),
        &principal(publisher, app, u128::from(epoch)),
        policy(epoch, profile),
    )
    .unwrap()
}

fn apply(
    host: &mut HostModel,
    grant: &CandidateGrant,
    command: Command,
    now: u64,
) -> Result<Reply, StoreError> {
    let request = Request {
        version: CANDIDATE_VERSION,
        request_id: RequestId::new(1).unwrap(),
        command,
    };
    let decoded = Request::decode(&request.encode()?)?;
    let reply = host.apply(grant, &decoded, now)?;
    let response = Response {
        version: CANDIDATE_VERSION,
        request_id: RequestId::new(1).unwrap(),
        reply,
    };
    let decoded_response = Response::decode(&response.encode()?)?;
    assert_eq!(decoded_response.request_id, decoded.request_id);
    Ok(decoded_response.reply)
}

fn begin(operation: u32, slot: u32, revision: u32, bytes: u32, timeout: u32) -> Command {
    Command::BeginReplace {
        operation,
        slot,
        expected_revision: revision,
        total_bytes: bytes,
        timeout_ms: timeout,
    }
}

fn outcome(state: OperationState) -> Result<Reply, StoreError> {
    Ok(Reply::Outcome(state))
}

fn write(
    host: &mut HostModel,
    grant: &CandidateGrant,
    operation: u32,
    slot: u32,
    revision: u32,
    bytes: &[u8],
    now: u64,
) {
    assert_eq!(
        apply(
            host,
            grant,
            begin(operation, slot, revision, bytes.len() as u32, 100),
            now
        ),
        outcome(OperationState::Staged)
    );
    for (index, chunk) in bytes.chunks(MAX_CHUNK).enumerate() {
        assert_eq!(
            apply(
                host,
                grant,
                Command::Append {
                    operation,
                    offset: (index * MAX_CHUNK) as u32,
                    bytes: chunk.to_vec()
                },
                now
            ),
            outcome(OperationState::Staged)
        );
    }
    assert_eq!(
        apply(host, grant, Command::Commit { operation }, now),
        outcome(OperationState::Committed {
            revision: revision + 1
        })
    );
}

#[test]
fn only_exact_new_minors_and_explicit_verified_policy_are_eligible() {
    assert_eq!(crate::MAX_PROTOCOL_MINOR, crate::DATAGRAM_PROTOCOL_MINOR);
    assert!(serde_json::from_str::<crate::Capability>("\"durable_store\"").is_err());
    assert!(serde_json::from_str::<crate::AppService>("\"durable_store\"").is_err());
    let admin = AdministratorPrincipal::from_trusted_local_policy(7).unwrap();
    let principal = principal('a', "irc", 1);
    let base = policy(1, ReferenceProfile::Irc);
    for bad in [
        CandidatePolicy {
            advertised_minors: (1, CANDIDATE_MANAGER_MINOR),
            ..base
        },
        CandidatePolicy {
            advertised_minors: (2, CANDIDATE_MANAGER_MINOR),
            ..base
        },
        CandidatePolicy {
            advertised_minors: (CANDIDATE_APP_MINOR, 1),
            ..base
        },
        CandidatePolicy {
            advertised_minors: (4, 2),
            ..base
        },
        CandidatePolicy {
            explicitly_requested: false,
            ..base
        },
        CandidatePolicy {
            explicitly_granted: false,
            ..base
        },
        CandidatePolicy {
            owner_epoch: 0,
            ..base
        },
        CandidatePolicy {
            policy_generation: 8,
            ..base
        },
    ] {
        assert_eq!(
            CandidateGrant::from_verified_policy(&admin, &principal, bad).err(),
            Some(StoreError::Denied)
        );
    }
    let missing = AppPrincipal {
        publisher_id: None,
        ..principal.clone()
    };
    let wrong = AppPrincipal {
        publisher_id: Some(PublisherId::parse("not-a-digest").unwrap()),
        ..principal.clone()
    };
    for invalid in [missing, wrong] {
        assert_eq!(
            CandidateGrant::from_verified_policy(&admin, &invalid, base).err(),
            Some(StoreError::Denied)
        );
    }
    let grant = CandidateGrant::from_verified_policy(&admin, &principal, base).unwrap();
    assert_eq!(grant.publisher(), principal.publisher_id.as_ref().unwrap());
    assert_eq!(grant.app(), &principal.app_id);
    assert_eq!(grant.instance(), &principal.instance_id);
    assert_eq!(grant.policy_generation(), 7);
    assert_eq!(grant.owner_epoch(), 1);
    assert_eq!(grant.profile(), ReferenceProfile::Irc);
}

#[test]
fn closed_wire_refuses_ambiguous_and_oversized_shapes() {
    let request = Request {
        version: CANDIDATE_VERSION,
        request_id: RequestId::new(1).unwrap(),
        command: Command::Append {
            operation: 2,
            offset: 0,
            bytes: vec![255; MAX_CHUNK],
        },
    };
    let bytes = request.encode().unwrap();
    assert!(bytes.len() <= MAX_WIRE_BYTES);
    assert_eq!(Request::decode(&bytes), Ok(request));
    for invalid in [
        br#"{"version":2,"request_id":1,"command":{"op":"status","operation":1}}"#.as_slice(),
        br#"{"version":1,"request_id":1,"command":{"op":"status","operation":0}}"#,
        br#"{"version":1,"request_id":0,"command":{"op":"status","operation":1}}"#,
        br#"{"version":1,"request_id":1,"command":{"op":"sql","query":"SELECT 1"}}"#,
        br#"{"version":1,"request_id":1,"command":{"op":"read","slot":1,"offset":0,"max_bytes":1,"path":"other"}}"#,
        br#"{"version":1,"request_id":1,"command":{"op":"status","operation":1,"publisher":"other"}}"#,
        br#"{"version":1,"version":1,"request_id":1,"command":{"op":"status","operation":1}}"#,
        br#"{"version":1,"request_id":1,"command":{"op":"status","operation":1,"operation":2}}"#,
        br#"{"version":1,"request_id":1,"command":{"op":"status","operation":1}}{}"#,
    ] { assert!(Request::decode(invalid).is_err()); }
    assert_eq!(
        Request::decode(&vec![b' '; MAX_WIRE_BYTES + 1]),
        Err(StoreError::Capacity)
    );
    assert!(
        Request {
            version: CANDIDATE_VERSION,
            request_id: RequestId::new(1).unwrap(),
            command: Command::Append {
                operation: 1,
                offset: 0,
                bytes: vec![0; MAX_CHUNK + 1]
            }
        }
        .encode()
        .is_err()
    );
    let reply = Response {
        version: CANDIDATE_VERSION,
        request_id: RequestId::new(1).unwrap(),
        reply: Reply::Data {
            revision: 1,
            offset: 0,
            bytes: vec![255; MAX_CHUNK],
            eof: false,
        },
    };
    assert_eq!(Response::decode(&reply.encode().unwrap()), Ok(reply));
    assert!(
        Response {
            version: CANDIDATE_VERSION,
            request_id: RequestId::new(1).unwrap(),
            reply: Reply::Outcome(OperationState::Committed { revision: 0 })
        }
        .encode()
        .is_err()
    );
    assert!(Response::decode(br#"{"version":1,"request_id":1,"reply":{"reply":"outcome","state":"committed","revision":1,"app":"other"}}"#).is_err());
}

#[test]
fn independent_verified_scopes_never_share_slots_or_receipts() {
    let mut host = HostModel::default();
    let irc = grant('a', "irc", 1, ReferenceProfile::Irc);
    let other_publisher = grant('b', "irc", 1, ReferenceProfile::Irc);
    let mail = grant('a', "mail", 1, ReferenceProfile::Mail);
    for g in [&irc, &other_publisher, &mail] {
        host.activate(g).unwrap();
    }
    write(&mut host, &irc, 1, 1, 0, b"irc fixture", 10);
    let read = Command::Read {
        slot: 1,
        offset: 0,
        max_bytes: MAX_CHUNK as u32,
    };
    assert_eq!(
        apply(&mut host, &other_publisher, read.clone(), 10),
        Err(StoreError::NotFound)
    );
    assert_eq!(
        apply(&mut host, &mail, Command::Status { operation: 1 }, 10),
        outcome(OperationState::NotStarted)
    );
    write(&mut host, &other_publisher, 1, 1, 0, b"other fixture", 10);
    write(&mut host, &mail, 1, 1, 0, b"mail fixture", 10);
    for (g, bytes) in [
        (&irc, b"irc fixture".as_slice()),
        (&other_publisher, b"other fixture"),
        (&mail, b"mail fixture"),
    ] {
        assert_eq!(
            apply(&mut host, g, read.clone(), 10),
            Ok(Reply::Data {
                revision: 1,
                offset: 0,
                bytes: bytes.to_vec(),
                eof: true
            })
        );
    }
    host.revoke(&irc).unwrap();
    assert_eq!(
        apply(&mut host, &irc, read.clone(), 11),
        Err(StoreError::Fenced)
    );
    assert!(apply(&mut host, &mail, read, 11).is_ok());
}

#[test]
fn generation_and_instance_fence_retains_commit_and_rolls_back_staging() {
    let mut host = HostModel::default();
    let old = grant('a', "irc", 1, ReferenceProfile::Irc);
    host.activate(&old).unwrap();
    write(&mut host, &old, 1, 1, 0, b"first", 20);
    assert_eq!(
        apply(&mut host, &old, begin(2, 1, 1, 4, 100), 21),
        outcome(OperationState::Staged)
    );
    assert_eq!(lost_mutation_reply(), OperationState::Unknown);
    let next = grant('a', "irc", 2, ReferenceProfile::Irc);
    host.activate(&next).unwrap();
    assert_eq!(host.activate(&old), Err(StoreError::Fenced));
    assert_eq!(
        apply(&mut host, &old, Command::Commit { operation: 2 }, 22),
        Err(StoreError::Fenced)
    );
    assert_eq!(
        apply(&mut host, &next, Command::Status { operation: 1 }, 22),
        outcome(OperationState::Committed { revision: 1 })
    );
    assert_eq!(
        apply(&mut host, &next, Command::Status { operation: 2 }, 22),
        outcome(OperationState::RolledBack)
    );
    assert_eq!(
        apply(&mut host, &next, begin(1, 1, 1, 4, 100), 23),
        Err(StoreError::Conflict)
    );
    let wrong_instance = CandidateGrant::from_verified_policy(
        &AdministratorPrincipal::from_trusted_local_policy(7).unwrap(),
        &principal('a', "irc", 99),
        policy(2, ReferenceProfile::Irc),
    )
    .unwrap();
    assert_eq!(
        apply(
            &mut host,
            &wrong_instance,
            Command::Status { operation: 1 },
            23
        ),
        Err(StoreError::Fenced)
    );
    write(&mut host, &next, 3, 1, 1, b"next", 24);
    host.revoke(&next).unwrap();
    let after_restart = grant('a', "irc", 3, ReferenceProfile::Irc);
    host.activate(&after_restart).unwrap();
    assert_eq!(
        apply(
            &mut host,
            &after_restart,
            Command::Status { operation: 3 },
            25
        ),
        outcome(OperationState::Committed { revision: 2 })
    );
}

#[test]
fn exact_deadline_and_abort_never_publish_partial_data_or_replay() {
    let mut host = HostModel::default();
    let g = grant('a', "mail", 1, ReferenceProfile::Mail);
    host.activate(&g).unwrap();
    assert_eq!(
        apply(&mut host, &g, begin(1, 1, 0, 3, 10), 100),
        outcome(OperationState::Staged)
    );
    assert_eq!(
        apply(
            &mut host,
            &g,
            Command::Append {
                operation: 1,
                offset: 1,
                bytes: vec![1]
            },
            101
        ),
        Err(StoreError::Conflict)
    );
    assert_eq!(
        apply(
            &mut host,
            &g,
            Command::Append {
                operation: 1,
                offset: 0,
                bytes: vec![1]
            },
            101
        ),
        outcome(OperationState::Staged)
    );
    assert_eq!(
        apply(&mut host, &g, Command::Commit { operation: 1 }, 109),
        Err(StoreError::Conflict)
    );
    assert_eq!(
        apply(&mut host, &g, Command::Status { operation: 1 }, 110),
        outcome(OperationState::RolledBack)
    );
    assert_eq!(
        apply(&mut host, &g, Command::Commit { operation: 1 }, 111),
        Err(StoreError::Conflict)
    );
    assert_eq!(
        apply(
            &mut host,
            &g,
            Command::Read {
                slot: 1,
                offset: 0,
                max_bytes: 1
            },
            111
        ),
        Err(StoreError::NotFound)
    );
    assert_eq!(
        apply(&mut host, &g, Command::Status { operation: 1 }, 109),
        Err(StoreError::Clock)
    );
    assert_eq!(
        apply(&mut host, &g, begin(2, 1, 0, 1, 10), 112),
        outcome(OperationState::Staged)
    );
    assert_eq!(
        apply(&mut host, &g, Command::Abort { operation: 2 }, 112),
        outcome(OperationState::RolledBack)
    );
    write(&mut host, &g, 3, 1, 0, b"x", 113);
    assert_eq!(
        apply(&mut host, &g, Command::Abort { operation: 3 }, 114),
        outcome(OperationState::Committed { revision: 1 })
    );
}

#[test]
fn reservations_charge_scope_and_global_caps_and_history_never_evicts() {
    let mut host = HostModel::default();
    let a = grant('a', "irc", 1, ReferenceProfile::Irc);
    let b = grant('b', "irc", 1, ReferenceProfile::Irc);
    let c = grant('c', "mail", 1, ReferenceProfile::Mail);
    let d = grant('d', "mail", 1, ReferenceProfile::Mail);
    for g in [&a, &b, &c, &d] {
        host.activate(g).unwrap();
    }
    assert_eq!(
        host.activate(&grant('e', "irc", 1, ReferenceProfile::Irc)),
        Err(StoreError::Capacity)
    );
    let page = vec![0; MAX_RECORD_BYTES];
    write(&mut host, &a, 1, 1, 0, &page, 1);
    write(&mut host, &a, 2, 2, 0, &page, 1);
    assert_eq!(
        apply(&mut host, &a, begin(3, 1, 1, 1, 100), 1),
        Err(StoreError::Capacity)
    );
    write(&mut host, &b, 1, 1, 0, &page, 1);
    assert_eq!(
        apply(
            &mut host,
            &b,
            begin(2, 2, 0, MAX_RECORD_BYTES as u32, 100),
            1
        ),
        outcome(OperationState::Staged)
    );
    assert_eq!(
        apply(&mut host, &c, begin(1, 1, 0, 1, 100), 1),
        Err(StoreError::Capacity)
    );
    assert_eq!(
        apply(&mut host, &b, Command::Abort { operation: 2 }, 2),
        outcome(OperationState::RolledBack)
    );
    for operation in 1..=MAX_OPERATIONS as u32 {
        assert_eq!(
            apply(&mut host, &c, begin(operation, 1, 0, 1, 100), 2),
            outcome(OperationState::Staged)
        );
        assert_eq!(
            apply(&mut host, &c, Command::Abort { operation }, 2),
            outcome(OperationState::RolledBack)
        );
    }
    assert_eq!(
        apply(
            &mut host,
            &c,
            begin(MAX_OPERATIONS as u32 + 1, 1, 0, 1, 100),
            2
        ),
        Err(StoreError::Capacity)
    );
    assert_eq!(
        apply(&mut host, &c, Command::Status { operation: 1 }, 2),
        outcome(OperationState::RolledBack)
    );
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[path = "../../tests/fixtures/durable_store_persistence.rs"]
mod persistence;
