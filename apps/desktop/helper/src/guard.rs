//! Monotonic prompt and lease state, independent of Windows and transport.
//!
//! Callers supply fresh native observations, never observations from the relay. A permit names
//! the exact target. The platform must be able to act on that target even if focus changes.

use crate::channel::{Context, Error, random};

const PROMPT_MS: u64 = 120_000;
const LEASE_MS: u64 = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Logon {
    pub session: u32,
    pub authentication_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromptTarget {
    pub logon: Logon,
    pub pid: u32,
    pub creation_time: u64,
    pub window: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    Consent,
    Credential,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desktop {
    Blocked,
    Default {
        logon: Logon,
    },
    Prompt {
        target: PromptTarget,
        kind: PromptKind,
    },
}

impl Desktop {
    fn logon(self) -> Option<Logon> {
        match self {
            Self::Blocked => None,
            Self::Default { logon } => Some(logon),
            Self::Prompt { target, .. } => Some(target.logon),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub id: Context,
    pub target: PromptTarget,
    pub kind: PromptKind,
    pub expires: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeaseOffer {
    pub id: Context,
    pub logon: Logon,
    pub expires: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lease {
    pub offer: LeaseOffer,
    pub controller: Context,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Approve,
    Deny,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Stale,
    NeedsPassword,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputTarget {
    Default(Logon),
    Prompt(PromptTarget),
}

#[derive(Default)]
pub struct Guard {
    prompt: Option<Prompt>,
    last_prompt: Option<PromptTarget>,
    offered_lease: Option<LeaseOffer>,
    lease: Option<Lease>,
}

impl Guard {
    /// Revalidate with a single verified foreground window, active console session, authenticated
    /// logon, and known prompt kind. Pass Blocked for unknown, locked, or sign-in desktops.
    pub fn observe(&mut self, desktop: Desktop, now: u64) -> Result<Option<Prompt>, Error> {
        let logon = desktop.logon();
        self.lease = self
            .lease
            .filter(|lease| Some(lease.offer.logon) == logon && now < lease.offer.expires);
        self.offered_lease = self
            .offered_lease
            .filter(|lease| Some(lease.logon) == logon && now < lease.expires);

        let Desktop::Prompt { target, kind } = desktop else {
            self.prompt = None;
            return Ok(None);
        };
        self.prompt = self
            .prompt
            .filter(|p| p.target == target && p.kind == kind && now < p.expires);
        if self.last_prompt != Some(target) {
            let expires = now.checked_add(PROMPT_MS).ok_or(Error::Expired)?;
            let id = random()?;
            self.last_prompt = Some(target);
            self.prompt = Some(Prompt {
                id,
                target,
                kind,
                expires,
            });
        }
        Ok(self.prompt)
    }

    /// Issue a fresh challenge from the helper's clock. Return the pending offer until it expires
    /// or gets redeemed, so a poll or forged response cannot replace an in-flight offer.
    pub fn offer_lease(&mut self, desktop: Desktop, now: u64) -> Result<Option<LeaseOffer>, Error> {
        self.observe(desktop, now)?;
        let Some(logon) = desktop.logon() else {
            return Ok(None);
        };
        if self.offered_lease.is_none() {
            let expires = now.checked_add(LEASE_MS).ok_or(Error::Expired)?;
            self.offered_lease = Some(LeaseOffer {
                id: random()?,
                logon,
                expires,
            });
        }
        Ok(self.offered_lease)
    }

    /// `id` comes from an authenticated grant on the corresponding offer's channel. The server
    /// checks current Administrative access before sending it. Accept at most once for this offer.
    pub fn grant_lease(
        &mut self,
        id: Context,
        controller: Context,
        desktop: Desktop,
        now: u64,
    ) -> Result<Lease, Refusal> {
        self.observe(desktop, now).map_err(|_| Refusal::Stale)?;
        let offer = self
            .offered_lease
            .filter(|offer| offer.id == id)
            .ok_or(Refusal::Stale)?;
        self.offered_lease = None;
        let granted = Lease { offer, controller };
        self.lease = Some(granted);
        Ok(granted)
    }

    /// On a verified revocation, a link failure, disconnect or local disable, invalidate both
    /// the active lease and any in-flight grant immediately.
    pub fn revoke_lease(&mut self) {
        self.lease = None;
        self.offered_lease = None;
    }

    /// Ask the observation source again after opening and authenticating the command, immediately
    /// before the target-scoped action. Consumes a valid decision, so it cannot be retried blindly.
    pub fn decide(
        &mut self,
        id: Context,
        decision: Decision,
        fresh: Desktop,
        now: u64,
    ) -> Result<Prompt, Refusal> {
        let prompt = self
            .observe(fresh, now)
            .map_err(|_| Refusal::Stale)?
            .filter(|p| p.id == id)
            .ok_or(Refusal::Stale)?;
        if prompt.kind == PromptKind::Credential && decision == Decision::Approve {
            return Err(Refusal::NeedsPassword);
        }
        self.prompt = None;
        Ok(prompt)
    }

    /// `prompt_id` is mandatory on secure-desktop events and absent on default-desktop events.
    /// A permit does not authorize global input when the platform cannot bind it to the target.
    pub fn input_target(
        &mut self,
        lease_id: Context,
        controller: Context,
        prompt_id: Option<Context>,
        fresh: Desktop,
        now: u64,
    ) -> Result<InputTarget, Refusal> {
        let prompt = self.observe(fresh, now).map_err(|_| Refusal::Stale)?;
        let lease = self
            .lease
            .filter(|lease| lease.offer.id == lease_id && lease.controller == controller)
            .ok_or(Refusal::Stale)?;
        match (fresh, prompt_id) {
            (Desktop::Default { .. }, None) => Ok(InputTarget::Default(lease.offer.logon)),
            (Desktop::Prompt { .. }, Some(id)) => prompt
                .filter(|p| p.id == id)
                .map(|p| InputTarget::Prompt(p.target))
                .ok_or(Refusal::Stale),
            _ => Err(Refusal::Stale),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTROLLER: Context = [9; 16];
    const LOGON: Logon = Logon {
        session: 1,
        authentication_id: 7,
    };
    const DEFAULT: Desktop = Desktop::Default { logon: LOGON };
    const TARGET: PromptTarget = PromptTarget {
        logon: LOGON,
        pid: 30,
        creation_time: 10,
        window: 11,
    };
    const CONSENT: Desktop = Desktop::Prompt {
        target: TARGET,
        kind: PromptKind::Consent,
    };
    const CREDENTIAL: Desktop = Desktop::Prompt {
        target: TARGET,
        kind: PromptKind::Credential,
    };

    #[test]
    fn a_prompt_cannot_be_approved_after_the_native_target_changes() {
        use std::cell::Cell;

        let mut gate = Guard::default();
        let source = Cell::new(CONSENT);
        let approval = gate.observe(source.get(), 1).unwrap().unwrap().id;
        for target in [
            PromptTarget { pid: 31, ..TARGET },
            PromptTarget {
                creation_time: 11,
                ..TARGET
            },
            PromptTarget {
                window: 12,
                ..TARGET
            },
        ] {
            source.set(Desktop::Prompt {
                target,
                kind: PromptKind::Consent,
            });
            let mut clicks = 0;
            if gate
                .decide(approval, Decision::Approve, source.get(), 2)
                .is_ok()
            {
                clicks += 1;
            }
            assert_eq!(clicks, 0);
        }
    }

    #[test]
    fn unknown_and_expired_screens_invalidate_the_prompt_and_cannot_renew_it() {
        let mut gate = Guard::default();
        assert_eq!(gate.observe(Desktop::Blocked, 1), Ok(None));
        let prompt = gate.observe(CONSENT, 2).unwrap().unwrap();
        assert_eq!(
            gate.decide(prompt.id, Decision::Approve, Desktop::Blocked, 3),
            Err(Refusal::Stale)
        );
        assert_eq!(gate.observe(CONSENT, 4), Ok(None));

        let mut gate = Guard::default();
        let prompt = gate.observe(CONSENT, 2).unwrap().unwrap();
        assert_eq!(
            gate.decide(prompt.id, Decision::Approve, CONSENT, prompt.expires),
            Err(Refusal::Stale)
        );
        assert_eq!(gate.observe(CONSENT, prompt.expires + 1), Ok(None));
    }

    #[test]
    fn credential_prompt_refuses_approval_and_valid_decisions_are_single_use() {
        let mut gate = Guard::default();
        let prompt = gate.observe(CREDENTIAL, 1).unwrap().unwrap();
        assert_eq!(
            gate.decide(prompt.id, Decision::Approve, CREDENTIAL, 2),
            Err(Refusal::NeedsPassword)
        );
        assert_eq!(
            gate.decide(prompt.id, Decision::Deny, CREDENTIAL, 2),
            Ok(prompt)
        );
        assert_eq!(
            gate.decide(prompt.id, Decision::Deny, CREDENTIAL, 3),
            Err(Refusal::Stale)
        );
    }

    #[test]
    fn input_requires_a_current_lease_controller_and_desktop_binding() {
        let mut gate = Guard::default();
        let lease = gate.offer_lease(DEFAULT, 1).unwrap().unwrap();
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, None, DEFAULT, 2),
            Err(Refusal::Stale)
        );
        assert_eq!(
            gate.grant_lease([0; 16], CONTROLLER, DEFAULT, 2),
            Err(Refusal::Stale)
        );
        assert_eq!(
            gate.grant_lease(lease.id, CONTROLLER, DEFAULT, 2),
            Ok(Lease {
                offer: lease,
                controller: CONTROLLER
            })
        );
        assert_eq!(
            gate.grant_lease(lease.id, CONTROLLER, DEFAULT, 2),
            Err(Refusal::Stale)
        );
        assert_eq!(
            gate.input_target(lease.id, [8; 16], None, DEFAULT, 2),
            Err(Refusal::Stale)
        );
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, None, DEFAULT, 2),
            Ok(InputTarget::Default(LOGON))
        );
        let prompt = gate.observe(CREDENTIAL, 3).unwrap().unwrap();
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, None, CREDENTIAL, 3),
            Err(Refusal::Stale)
        );
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, Some([0; 16]), CREDENTIAL, 3),
            Err(Refusal::Stale)
        );
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, Some(prompt.id), CREDENTIAL, 3),
            Ok(InputTarget::Prompt(TARGET))
        );
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, Some(prompt.id), DEFAULT, 4),
            Err(Refusal::Stale)
        );
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, None, Desktop::Blocked, 5),
            Err(Refusal::Stale)
        );
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, None, DEFAULT, 6),
            Err(Refusal::Stale)
        );
    }

    #[test]
    fn leases_end_on_expiry_revocation_or_logon_change_and_reject_delayed_grants() {
        let mut gate = Guard::default();
        let lease = gate.offer_lease(DEFAULT, 1).unwrap().unwrap();
        assert_eq!(
            gate.grant_lease(lease.id, CONTROLLER, DEFAULT, lease.expires),
            Err(Refusal::Stale)
        );
        let lease = gate.offer_lease(DEFAULT, 10_000).unwrap().unwrap();
        gate.grant_lease(lease.id, CONTROLLER, DEFAULT, 10_001)
            .unwrap();
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, None, DEFAULT, lease.expires),
            Err(Refusal::Stale)
        );

        let lease = gate.offer_lease(DEFAULT, 20_000).unwrap().unwrap();
        gate.grant_lease(lease.id, CONTROLLER, DEFAULT, 20_001)
            .unwrap();
        let new_logon = Desktop::Default {
            logon: Logon {
                authentication_id: 8,
                ..LOGON
            },
        };
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, None, new_logon, 20_002),
            Err(Refusal::Stale)
        );

        let lease = gate.offer_lease(DEFAULT, 30_000).unwrap().unwrap();
        gate.grant_lease(lease.id, CONTROLLER, DEFAULT, 30_001)
            .unwrap();
        let pending = gate.offer_lease(DEFAULT, 30_002).unwrap().unwrap();
        gate.revoke_lease();
        assert_eq!(
            gate.grant_lease(pending.id, CONTROLLER, DEFAULT, 30_003),
            Err(Refusal::Stale)
        );
        assert_eq!(
            gate.input_target(lease.id, CONTROLLER, None, DEFAULT, 30_003),
            Err(Refusal::Stale)
        );
    }
}
