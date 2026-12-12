//! Bounded synthetic contacts: taking a record does not display or deliver it.

use super::{
    permissions::{deserialize_enum_string, deserialize_object, Policy},
    storage::{self, DirectoryLock},
    Contact, ContactBlocks,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::{io, path::Path, time::SystemTime};

pub(crate) const MAX_PENDING: usize = 128;

/// An owned set of participants, with no caller-supplied message content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum SyntheticContact {
    /// A synthetic direct contact.
    Direct { sender: String },
    /// A synthetic contact through an intermediary.
    Relay { sender: String, via: String },
    /// A synthetic introduction, without admitting its subject.
    Introduction { introducer: String, subject: String },
}

/// The independent action permission needed by a synthetic contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContactRight {
    Post,
    Interrupt,
}

/// A synthetic ledger record. Returned records cannot be requeued with their old ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TakenSyntheticContact {
    /// Monotonically allocated recipient-local ID.
    pub id: u64,
    /// Owned participants, not a real message.
    pub contact: SyntheticContact,
    /// Required action permission.
    pub right: ContactRight,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Purpose {
    Generic,
    DailyRitualsPost,
}

// v5-only DTO; the public ledger record retains its original shape.
#[derive(Serialize)]
pub(crate) struct PendingContact {
    #[serde(flatten)]
    pub(crate) record: TakenSyntheticContact,
    pub(crate) purpose: Purpose,
}

impl From<TakenSyntheticContact> for PendingContact {
    fn from(record: TakenSyntheticContact) -> Self {
        Self {
            record,
            purpose: Purpose::Generic,
        }
    }
}

impl<'de> Deserialize<'de> for PendingContact {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Record {
            id: u64,
            contact: SyntheticContact,
            #[serde(deserialize_with = "deserialize_enum_string")]
            right: ContactRight,
            #[serde(deserialize_with = "deserialize_enum_string")]
            purpose: Purpose,
        }
        let Record {
            id,
            contact,
            right,
            purpose,
        } = deserialize_object(deserializer)?;
        if purpose == Purpose::DailyRitualsPost
            && (right != ContactRight::Post
                || !matches!(&contact, SyntheticContact::Direct { sender } if sender == super::thread::PERSONA_ID))
        {
            return Err(serde::de::Error::custom("invalid daily-rituals route"));
        }
        Ok(Self {
            record: TakenSyntheticContact { id, contact, right },
            purpose,
        })
    }
}

pub(crate) fn daily_rituals_id(policy: &Policy) -> Option<u64> {
    policy
        .pending
        .iter()
        .find(|item| item.purpose == Purpose::DailyRitualsPost)
        .map(|item| item.record.id)
}

pub(crate) fn cancel_daily_rituals(policy: &mut Policy) {
    policy
        .pending
        .retain(|item| item.purpose != Purpose::DailyRitualsPost);
}

impl<'de> Deserialize<'de> for SyntheticContact {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Direct {
            sender: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Relay {
            sender: String,
            via: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Introduction {
            introducer: String,
            subject: String,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        enum Record {
            Direct(#[serde(deserialize_with = "deserialize_object")] Direct),
            Relay(#[serde(deserialize_with = "deserialize_object")] Relay),
            Introduction(#[serde(deserialize_with = "deserialize_object")] Introduction),
        }
        Ok(match Record::deserialize(deserializer)? {
            Record::Direct(record) => Self::Direct {
                sender: record.sender,
            },
            Record::Relay(record) => Self::Relay {
                sender: record.sender,
                via: record.via,
            },
            Record::Introduction(record) => Self::Introduction {
                introducer: record.introducer,
                subject: record.subject,
            },
        })
    }
}

impl<'de> Deserialize<'de> for TakenSyntheticContact {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Record {
            id: u64,
            contact: SyntheticContact,
            #[serde(deserialize_with = "deserialize_enum_string")]
            right: ContactRight,
        }
        let record: Record = deserialize_object(deserializer)?;
        Ok(Self {
            id: record.id,
            contact: record.contact,
            right: record.right,
        })
    }
}

impl SyntheticContact {
    fn borrowed(&self) -> Contact<'_> {
        match self {
            Self::Direct { sender } => Contact::Direct { sender },
            Self::Relay { sender, via } => Contact::Relay { sender, via },
            Self::Introduction {
                introducer,
                subject,
            } => Contact::Introduction {
                introducer,
                subject,
            },
        }
    }

    pub(crate) fn involves(&self, id: &str) -> bool {
        match self {
            Self::Direct { sender } => sender == id,
            Self::Relay { sender, via } => sender == id || via == id,
            Self::Introduction {
                introducer,
                subject,
            } => introducer == id || subject == id,
        }
    }

    fn allowed(&self, policy: &Policy, right: ContactRight, at: SystemTime) -> bool {
        let blocks = ContactBlocks::default();
        let action = |id: &str| match right {
            ContactRight::Post => policy.allows_post(id, at, &blocks),
            ContactRight::Interrupt => policy.allows_interruption(id, at, &blocks),
        };
        policy.allows_contact(self.borrowed(), at, &blocks)
            && match self {
                Self::Direct { sender } => action(sender),
                Self::Relay { sender, via } => action(sender) && action(via),
                Self::Introduction { introducer, .. } => action(introducer),
            }
    }
}

/// Enqueue fixed synthetic content if current policy allows it; denial allocates no ID.
/// Contention returns `WouldBlock`. No caller-selected ID or arbitrary payload is accepted.
pub fn enqueue(
    path: impl AsRef<Path>,
    contact: SyntheticContact,
    right: ContactRight,
    at: SystemTime,
) -> io::Result<u64> {
    let path = path.as_ref();
    storage::create_policy_parent(path)?;
    let guard = DirectoryLock::acquire(path)?;
    let mut policy = Policy::load_locked(path, &guard)?;
    if !contact.allowed(&policy, right, at) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "synthetic contact denied",
        ));
    }
    let id = push(&mut policy, contact, right, Purpose::Generic)?;
    policy.save_locked(&guard)?;
    Ok(id)
}

pub(crate) fn push(
    policy: &mut Policy,
    contact: SyntheticContact,
    right: ContactRight,
    purpose: Purpose,
) -> io::Result<u64> {
    if policy.pending.len() >= MAX_PENDING {
        return Err(io::Error::other("synthetic contact queue is full"));
    }
    let id = policy.next_contact_id;
    let next = id
        .checked_add(1)
        .ok_or_else(|| io::Error::other("contact ID exhausted"))?;
    policy.pending.push(PendingContact {
        record: TakenSyntheticContact { id, contact, right },
        purpose,
    });
    policy.next_contact_id = next;
    Ok(id)
}

/// Persistently remove all generic pending records before returning currently authorized ones.
/// Errors return no records. This is an at-most-once take, not a delivery guarantee.
pub fn drain(path: impl AsRef<Path>, at: SystemTime) -> io::Result<Vec<TakenSyntheticContact>> {
    let path = path.as_ref();
    storage::create_policy_parent(path)?;
    let guard = DirectoryLock::acquire(path)?;
    let mut policy = Policy::load_locked(path, &guard)?;
    let pending = std::mem::take(&mut policy.pending);
    let (marked, generic): (Vec<_>, Vec<_>) = pending
        .into_iter()
        .partition(|item| item.purpose != Purpose::Generic);
    policy.pending = marked;
    let taken = generic
        .into_iter()
        .map(|item| item.record)
        .filter(|item| item.contact.allowed(&policy, item.right, at))
        .collect();
    policy.save_locked(&guard)?;
    Ok(taken)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::community::permissions::{PersonaBlock, PersonaPolicy};
    use std::{
        fs,
        path::PathBuf,
        time::{Duration, UNIX_EPOCH},
    };

    fn settings() -> PersonaPolicy {
        PersonaPolicy {
            nickname: "Synthetic".into(),
            admitted: true,
            may_post: true,
            may_interrupt: true,
            block: PersonaBlock::None,
        }
    }

    fn store() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("policy.json");
        let mut policy = Policy::load(&path).unwrap();
        for id in ["a", "b", "c"] {
            policy.set(id, settings());
        }
        policy.save().unwrap();
        (dir, path)
    }

    fn direct(id: &str) -> SyntheticContact {
        SyntheticContact::Direct { sender: id.into() }
    }

    #[test]
    fn block_then_unblock_before_save_cannot_resurrect_pending_on_restart() {
        for block in [PersonaBlock::Indefinitely, PersonaBlock::Until(UNIX_EPOCH)] {
            let (_dir, path) = store();
            enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).unwrap();
            let other = enqueue(&path, direct("c"), ContactRight::Post, UNIX_EPOCH).unwrap();
            let mut policy = Policy::load(&path).unwrap();
            policy.set(
                "a",
                PersonaPolicy {
                    block,
                    ..settings()
                },
            );
            policy.set("a", settings());
            policy.save().unwrap();
            let taken = drain(&path, UNIX_EPOCH).unwrap();
            assert_eq!(
                taken.iter().map(|item| item.id).collect::<Vec<_>>(),
                vec![other]
            );
        }
    }
    #[test]
    fn every_participant_is_suppressed_but_unrelated_records_survive() {
        let contacts = [
            direct("a"),
            SyntheticContact::Relay {
                sender: "a".into(),
                via: "b".into(),
            },
            SyntheticContact::Introduction {
                introducer: "a".into(),
                subject: "b".into(),
            },
        ];
        for contact in contacts {
            for id in ["a", "b"] {
                let (_dir, path) = store();
                let affected =
                    enqueue(&path, contact.clone(), ContactRight::Post, UNIX_EPOCH).unwrap();
                let other = enqueue(&path, direct("c"), ContactRight::Post, UNIX_EPOCH).unwrap();
                let mut policy = Policy::load(&path).unwrap();
                policy.set(
                    id,
                    PersonaPolicy {
                        block: PersonaBlock::Indefinitely,
                        ..settings()
                    },
                );
                policy.save().unwrap();
                let mut policy = Policy::load(&path).unwrap();
                policy.set(id, settings());
                policy.save().unwrap();
                let ids: Vec<_> = drain(&path, UNIX_EPOCH)
                    .unwrap()
                    .into_iter()
                    .map(|item| item.id)
                    .collect();
                assert_eq!(
                    ids,
                    if contact.involves(id) {
                        vec![other]
                    } else {
                        vec![affected, other]
                    }
                );
            }
        }
    }

    #[test]
    fn timed_expiry_allows_only_new_contact_at_exact_nanosecond() {
        let (_dir, path) = store();
        enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).unwrap();
        let deadline = UNIX_EPOCH + Duration::new(10, 123_456_789);
        let mut policy = Policy::load(&path).unwrap();
        policy.set(
            "a",
            PersonaPolicy {
                block: PersonaBlock::Until(deadline),
                ..settings()
            },
        );
        policy.save().unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(
            enqueue(
                &path,
                direct("a"),
                ContactRight::Post,
                deadline - Duration::from_nanos(1)
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let id = enqueue(&path, direct("a"), ContactRight::Post, deadline).unwrap();
        assert_eq!(id, 1);
        assert_eq!(
            drain(&path, deadline)
                .unwrap()
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![id]
        );
        assert!(drain(&path, deadline).unwrap().is_empty());
    }

    #[test]
    fn rights_and_admission_are_checked_for_each_role() {
        for contact in [
            direct("a"),
            SyntheticContact::Relay {
                sender: "a".into(),
                via: "b".into(),
            },
            SyntheticContact::Introduction {
                introducer: "a".into(),
                subject: "b".into(),
            },
        ] {
            for id in ["a", "b"] {
                for right in [ContactRight::Post, ContactRight::Interrupt] {
                    let (_dir, path) = store();
                    let mut policy = Policy::load(&path).unwrap();
                    let mut entry = settings();
                    match right {
                        ContactRight::Post => entry.may_post = false,
                        ContactRight::Interrupt => entry.may_interrupt = false,
                    }
                    policy.set(id, entry);
                    policy.save().unwrap();
                    let needs_right =
                        id == "a" || matches!(contact, SyntheticContact::Relay { .. });
                    assert_eq!(
                        enqueue(&path, contact.clone(), right, UNIX_EPOCH).is_ok(),
                        !needs_right
                    );
                    let other = match right {
                        ContactRight::Post => ContactRight::Interrupt,
                        ContactRight::Interrupt => ContactRight::Post,
                    };
                    assert!(enqueue(&path, contact.clone(), other, UNIX_EPOCH).is_ok());
                    let mut policy = Policy::load(&path).unwrap();
                    policy.set(
                        id,
                        PersonaPolicy {
                            admitted: false,
                            ..settings()
                        },
                    );
                    policy.save().unwrap();
                    assert_eq!(
                        enqueue(&path, contact.clone(), other, UNIX_EPOCH).is_ok(),
                        !contact.involves(id)
                    );
                }
            }
        }
    }

    #[test]
    fn denied_drain_is_persistently_consumed_without_replay() {
        for revoke_admission in [false, true] {
            let (_dir, path) = store();
            enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).unwrap();
            let mut policy = Policy::load(&path).unwrap();
            policy.set(
                "a",
                PersonaPolicy {
                    admitted: !revoke_admission,
                    may_post: revoke_admission,
                    ..settings()
                },
            );
            policy.save().unwrap();
            assert!(drain(&path, UNIX_EPOCH).unwrap().is_empty());
            let mut policy = Policy::load(&path).unwrap();
            policy.set("a", settings());
            policy.save().unwrap();
            assert!(drain(&path, UNIX_EPOCH).unwrap().is_empty());
            assert_eq!(
                enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).unwrap(),
                1
            );
        }
    }

    #[test]
    fn stale_policy_cannot_overwrite_enqueue_or_take() {
        let (_dir, path) = store();
        let mut stale = Policy::load(&path).unwrap();
        enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert!(stale.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let mut stale = Policy::load(&path).unwrap();
        assert_eq!(drain(&path, UNIX_EPOCH).unwrap().len(), 1);
        let bytes = fs::read(&path).unwrap();
        assert!(stale.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn held_lock_denies_both_operations_without_mutation() {
        let (_dir, path) = store();
        enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).unwrap();
        let bytes = fs::read(&path).unwrap();
        let _guard = DirectoryLock::acquire(&path).unwrap();
        assert_eq!(
            enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH)
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(
            drain(&path, UNIX_EPOCH).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn concurrent_takes_never_return_a_record_twice() {
        let (_dir, path) = store();
        enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).unwrap();
        let barrier = std::sync::Barrier::new(2);
        let results = std::thread::scope(|scope| {
            let one = scope.spawn(|| {
                barrier.wait();
                drain(&path, UNIX_EPOCH)
            });
            let two = scope.spawn(|| {
                barrier.wait();
                drain(&path, UNIX_EPOCH)
            });
            [one.join().unwrap(), two.join().unwrap()]
        });
        let mut count = 0;
        for result in results {
            match result {
                Ok(items) => count += items.len(),
                Err(error) => assert_eq!(error.kind(), io::ErrorKind::WouldBlock),
            }
        }
        assert_eq!(count, 1);
        assert!(drain(&path, UNIX_EPOCH).unwrap().is_empty());
    }

    #[test]
    fn capacity_and_counter_exhaustion_preserve_bytes() {
        let (_dir, path) = store();
        for id in 0..MAX_PENDING {
            assert_eq!(
                enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).unwrap(),
                id as u64
            );
        }
        let bytes = fs::read(&path).unwrap();
        assert!(enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(drain(&path, UNIX_EPOCH).unwrap().len(), MAX_PENDING);
        let mut policy = Policy::load(&path).unwrap();
        policy.next_contact_id = u64::MAX - 1;
        policy.save().unwrap();
        assert_eq!(
            enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).unwrap(),
            u64::MAX - 1
        );
        let bytes = fs::read(&path).unwrap();
        assert!(enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(drain(&path, UNIX_EPOCH).unwrap()[0].id, u64::MAX - 1);
        let bytes = fs::read(&path).unwrap();
        assert!(enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn legacy_read_is_non_mutating_and_only_successful_save_migrates() {
        let (_dir, path) = store();
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        value["version"] = 1.into();
        value.as_object_mut().unwrap().remove("pending");
        value.as_object_mut().unwrap().remove("next_contact_id");
        value.as_object_mut().unwrap().remove("introduction");
        value.as_object_mut().unwrap().remove("shared_interests");
        let legacy = serde_json::to_vec_pretty(&value).unwrap();
        fs::write(&path, &legacy).unwrap();
        let mut policy = Policy::load(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), legacy);
        assert!(enqueue(&path, direct("unknown"), ContactRight::Post, UNIX_EPOCH).is_err());
        assert_eq!(fs::read(&path).unwrap(), legacy);
        policy.set(
            "bad",
            PersonaPolicy {
                block: PersonaBlock::Until(UNIX_EPOCH - Duration::from_nanos(1)),
                ..settings()
            },
        );
        assert!(policy.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), legacy);
        let mut policy = Policy::load(&path).unwrap();
        policy.save().unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["version"], 5);
        assert_eq!(saved["pending"], serde_json::json!([]));
        assert_eq!(saved["next_contact_id"], 0);
        assert_eq!(saved["personas"], value["personas"]);
    }

    #[test]
    fn strict_v2_rejects_malformed_ledger_without_salvage() {
        let (_dir, path) = store();
        enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).unwrap();
        let valid = String::from_utf8(fs::read(&path).unwrap()).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&valid).unwrap();
        value["version"] = 2.into();
        value["pending"][0]
            .as_object_mut()
            .unwrap()
            .remove("purpose");
        value.as_object_mut().unwrap().remove("introduction");
        value.as_object_mut().unwrap().remove("shared_interests");
        let valid = value.to_string();
        let mut cases = vec!["{".to_owned()];
        for field in ["version", "personas", "next_contact_id", "pending"] {
            let mut changed = value.clone();
            changed.as_object_mut().unwrap().remove(field);
            cases.push(changed.to_string());
        }
        for (from, to) in [
            ("\"version\":2", "\"version\":2,\"version\":2"),
            (
                "\"next_contact_id\":1",
                "\"next_contact_id\":1,\"next_contact_id\":1",
            ),
            ("\"pending\":[", "\"pending\":[],\"pending\":["),
            ("\"id\":0", "\"id\":0,\"id\":0"),
            (
                "\"right\":\"Post\"",
                "\"right\":\"Post\",\"right\":\"Post\"",
            ),
            ("\"sender\":\"a\"", "\"sender\":\"a\",\"sender\":\"a\""),
            (
                "\"sender\":\"a\"",
                "\"sender\":\"a\",\"payload\":\"arbitrary\"",
            ),
            ("\"right\":\"Post\"", "\"right\":\"Unknown\""),
            ("\"id\":0", "\"id\":1"),
            ("\"id\":0", "\"id\":-1"),
            ("\"id\":0", "\"id\":0.5"),
            (
                "\"next_contact_id\":1",
                "\"next_contact_id\":18446744073709551616",
            ),
            ("\"version\":2", "\"version\":1"),
            ("\"version\":2", "\"version\":2,\"unknown\":true"),
        ] {
            assert!(valid.contains(from), "{from}");
            cases.push(valid.replace(from, to));
        }
        for count in [2, MAX_PENDING + 1] {
            let mut changed = value.clone();
            changed["pending"] = serde_json::Value::Array(vec![value["pending"][0].clone(); count]);
            cases.push(changed.to_string());
        }
        let mut descending = value.clone();
        descending["next_contact_id"] = 3.into();
        let mut second = value["pending"][0].clone();
        second["id"] = 1.into();
        descending["pending"] = serde_json::json!([second, value["pending"][0]]);
        cases.push(descending.to_string());
        for bytes in cases {
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                Policy::load(&path).err().unwrap().kind(),
                io::ErrorKind::InvalidData,
                "{bytes}"
            );
            assert!(enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).is_err());
            assert!(drain(&path, UNIX_EPOCH).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
        }
    }
    #[test]
    fn drain_rechecks_each_roles_right_without_replaying_denials() {
        for contact in [
            direct("a"),
            SyntheticContact::Relay {
                sender: "a".into(),
                via: "b".into(),
            },
            SyntheticContact::Introduction {
                introducer: "a".into(),
                subject: "b".into(),
            },
        ] {
            for id in ["a", "b"] {
                for right in [ContactRight::Post, ContactRight::Interrupt] {
                    let (_dir, path) = store();
                    enqueue(&path, contact.clone(), right, UNIX_EPOCH).unwrap();
                    let mut policy = Policy::load(&path).unwrap();
                    let mut entry = settings();
                    match right {
                        ContactRight::Post => entry.may_post = false,
                        ContactRight::Interrupt => entry.may_interrupt = false,
                    }
                    policy.set(id, entry);
                    policy.save().unwrap();
                    let needs_right =
                        id == "a" || matches!(contact, SyntheticContact::Relay { .. });
                    assert_eq!(
                        drain(&path, UNIX_EPOCH).unwrap().len(),
                        usize::from(!needs_right)
                    );
                    let mut policy = Policy::load(&path).unwrap();
                    policy.set(id, settings());
                    policy.save().unwrap();
                    assert!(drain(&path, UNIX_EPOCH).unwrap().is_empty());
                }
            }
        }
    }

    #[test]
    fn concurrent_enqueues_allocate_unique_ids_or_return_contention() {
        let (_dir, path) = store();
        let barrier = std::sync::Barrier::new(2);
        let results = std::thread::scope(|scope| {
            let one = scope.spawn(|| {
                barrier.wait();
                enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH)
            });
            let two = scope.spawn(|| {
                barrier.wait();
                enqueue(&path, direct("b"), ContactRight::Post, UNIX_EPOCH)
            });
            [one.join().unwrap(), two.join().unwrap()]
        });
        let mut ids = Vec::new();
        for result in results {
            match result {
                Ok(id) => ids.push(id),
                Err(error) => assert_eq!(error.kind(), io::ErrorKind::WouldBlock),
            }
        }
        ids.sort_unstable();
        assert!(!ids.is_empty());
        assert_eq!(ids, (0..ids.len() as u64).collect::<Vec<_>>());
        assert_eq!(
            drain(&path, UNIX_EPOCH)
                .unwrap()
                .into_iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            ids
        );
    }
    #[test]
    fn positional_arrays_are_rejected_by_load_enqueue_and_drain_without_rewriting() {
        let (_dir, path) = store();
        let personas = serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap())
            .unwrap()["personas"]
            .to_string();
        let contacts = [
            r#"{"Direct":["a"]}"#,
            r#"{"Relay":["a","b"]}"#,
            r#"{"Introduction":["a","b"]}"#,
        ];
        let mut cases = vec![
            format!(
                r#"[2,{personas},1,[{{"id":0,"contact":{{"Direct":{{"sender":"a"}}}},"right":"Post"}}]]"#
            ),
            format!(
                r#"{{"version":2,"personas":{personas},"next_contact_id":1,"pending":[[0,{{"Direct":{{"sender":"a"}}}},"Post"]]}}"#
            ),
        ];
        for contact in contacts {
            cases.push(format!(r#"{{"version":2,"personas":{personas},"next_contact_id":1,"pending":[{{"id":0,"contact":{contact},"right":"Post"}}]}}"#));
        }
        // Exercise every operation even when another one wrongly accepts or rewrites a fixture.
        let mut failures = Vec::new();
        for (case, bytes) in cases.iter().enumerate() {
            for operation in ["load", "enqueue", "drain"] {
                fs::write(&path, bytes).unwrap();
                let result = match operation {
                    "load" => Policy::load(&path).map(|_| ()),
                    "enqueue" => {
                        enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH).map(|_| ())
                    }
                    "drain" => drain(&path, UNIX_EPOCH).map(|_| ()),
                    _ => unreachable!(),
                };
                if !matches!(result, Err(ref error) if error.kind() == io::ErrorKind::InvalidData) {
                    failures.push(format!("case {case}: {operation} returned {result:?}"));
                }
                if fs::read(&path).unwrap() != bytes.as_bytes() {
                    failures.push(format!("case {case}: {operation} changed bytes"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
    #[test]
    fn object_only_decoding_preserves_duplicate_and_unknown_field_rejection() {
        let (_dir, path) = store();
        let personas = serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap())
            .unwrap()["personas"]
            .to_string();
        let contacts = [
            r#"{"Direct":{"sender":"a","sender":"b"}}"#,
            r#"{"Relay":{"sender":"a","sender":"b","via":"b"}}"#,
            r#"{"Relay":{"sender":"a","via":"b","via":"a"}}"#,
            r#"{"Introduction":{"introducer":"a","introducer":"b","subject":"b"}}"#,
            r#"{"Introduction":{"introducer":"a","subject":"b","subject":"a"}}"#,
            r#"{"Direct":{"sender":"a","unknown":true}}"#,
            r#"{"Relay":{"sender":"a","via":"b","unknown":true}}"#,
            r#"{"Introduction":{"introducer":"a","subject":"b","unknown":true}}"#,
        ];
        for contact in contacts {
            let bytes = format!(
                r#"{{"version":2,"personas":{personas},"next_contact_id":1,"pending":[{{"id":0,"contact":{contact},"right":"Post"}}]}}"#
            );
            fs::write(&path, &bytes).unwrap();
            assert_eq!(
                Policy::load(&path).err().unwrap().kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                enqueue(&path, direct("a"), ContactRight::Post, UNIX_EPOCH)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(
                drain(&path, UNIX_EPOCH).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
            assert_eq!(fs::read(&path).unwrap(), bytes.as_bytes());
        }
    }
}
