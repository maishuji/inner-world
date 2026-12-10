//! Recipient-local contact decisions, evaluated at delivery rather than enqueue time.

use std::collections::HashMap;
use std::time::SystemTime;

pub mod actions;
pub mod disclosure;
pub mod introductions;
pub mod permissions;
pub mod queue;
pub mod scripted;
mod storage;
pub mod thread;

/// How long a recipient blocks contact with a persona.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContactBlock {
    Unblocked,
    /// Active strictly before the deadline.
    Until(SystemTime),
    Indefinitely,
}

/// The persona identities involved in an incoming contact.
#[derive(Clone, Copy, Debug)]
pub enum Contact<'a> {
    Direct {
        sender: &'a str,
    },
    Relay {
        sender: &'a str,
        via: &'a str,
    },
    Introduction {
        introducer: &'a str,
        subject: &'a str,
    },
}

/// One recipient's block settings, keyed by stable persona ID.
#[derive(Default)]
pub struct ContactBlocks {
    by_persona: HashMap<String, ContactBlock>,
}

impl ContactBlocks {
    /// Replace the setting for one persona without affecting others.
    pub fn set(&mut self, persona: &str, block: ContactBlock) {
        match block {
            ContactBlock::Unblocked => {
                self.by_persona.remove(persona);
            }
            _ => {
                self.by_persona.insert(persona.to_owned(), block);
            }
        }
    }

    /// Check the current settings for every participant at the supplied delivery time.
    pub fn allows(&self, contact: Contact<'_>, at: SystemTime) -> bool {
        let allowed = |persona: &str| match self.by_persona.get(persona) {
            None | Some(ContactBlock::Unblocked) => true,
            Some(ContactBlock::Until(deadline)) => at >= *deadline,
            Some(ContactBlock::Indefinitely) => false,
        };
        match contact {
            Contact::Direct { sender } => allowed(sender),
            Contact::Relay { sender, via } => allowed(sender) && allowed(via),
            Contact::Introduction {
                introducer,
                subject,
            } => allowed(introducer) && allowed(subject),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn direct_contact_uses_the_current_setting_for_its_sender() {
        let mut blocks = ContactBlocks::default();
        let queued = Contact::Direct { sender: "a" };
        let later = UNIX_EPOCH + Duration::from_secs(86_400);
        assert!(blocks.allows(queued, UNIX_EPOCH));
        blocks.set("a", ContactBlock::Indefinitely);
        assert!(!blocks.allows(queued, later));
        assert!(blocks.allows(Contact::Direct { sender: "b" }, later));
        blocks.set("a", ContactBlock::Unblocked);
        assert!(blocks.allows(queued, later));
    }

    #[test]
    fn timed_block_expires_at_the_delivery_deadline() {
        let mut blocks = ContactBlocks::default();
        let deadline = UNIX_EPOCH + Duration::from_secs(10);
        let tick = Duration::from_nanos(1);
        let contact = Contact::Direct { sender: "a" };
        blocks.set("a", ContactBlock::Until(deadline));
        assert!(!blocks.allows(contact, deadline - tick));
        assert!(blocks.allows(contact, deadline));
        assert!(blocks.allows(contact, deadline + tick));
    }

    fn check_both_participants(contact: Contact<'_>) {
        let deadline = UNIX_EPOCH + Duration::from_secs(10);
        for (blocked, other) in [("a", "b"), ("b", "a")] {
            let mut blocks = ContactBlocks::default();
            blocks.set("unrelated", ContactBlock::Indefinitely);
            assert!(blocks.allows(contact, UNIX_EPOCH));
            blocks.set(blocked, ContactBlock::Until(deadline));
            assert!(!blocks.allows(contact, UNIX_EPOCH), "{blocked} is blocked");
            assert!(blocks.allows(contact, deadline));
            blocks.set(other, ContactBlock::Indefinitely);
            assert!(
                !blocks.allows(contact, deadline),
                "{other} is still blocked"
            );
        }
    }

    #[test]
    fn relay_checks_both_sender_and_intermediary() {
        check_both_participants(Contact::Relay {
            sender: "a",
            via: "b",
        });
    }

    #[test]
    fn introduction_checks_both_introducer_and_subject() {
        check_both_participants(Contact::Introduction {
            introducer: "a",
            subject: "b",
        });
    }
}
