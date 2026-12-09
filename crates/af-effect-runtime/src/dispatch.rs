//! Single adapter dispatch gate (v6 §22.10/§24.13; SPEC P8 §10):
//!
//! ```text
//! EffectCallRequest → ExactGrant re-check (consume, TOCTOU)
//! → Handle re-check → CredentialLease verify
//! → ProviderDispatchRecord staged/committed
//! → FakeProvider call → raw observed reality → receipt
//! ```
//!
//! Valid StartPermit is necessary but not sufficient: every dispatch
//! re-validates grant, handle, lease and fence at the call boundary. A
//! dispatch record is committed BEFORE the provider call (internal
//! transaction model — NOT a durable-before-call guarantee until P5 has a
//! real backend).

use crate::credential::{CredentialLease, FakeCredentialBroker};
use crate::grant::{EffectGrant, ExecutionFence};
use crate::identity::ProviderDispatchId;
use crate::intent::ExactEffectIntent;
use crate::provider::{FakeProvider, ProviderCallResult};
use crate::receipt::ObservedReality;
use crate::resource::ResourceHandle;
use crate::time::LogicalInstant;

/// Crash injection points (SPEC P8 §13 matrix anchors).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchCrash {
    BeforeDispatchRecord,
    AfterDispatchBeforeProvider,
    AfterProviderBeforeReceipt,
    AfterReceiptBeforeOutcome,
}

/// A committed-before-call dispatch record (External Reality Evidence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderDispatchRecord {
    pub id: ProviderDispatchId,
    pub intent_digest: String,
    pub idempotency_key: String,
    pub adapter_contract: String,
    pub committed_at: LogicalInstant,
}

/// Staged vs committed visibility: a staged record must not allow a
/// provider call.
#[derive(Debug, Clone, Default)]
pub struct DispatchLog {
    staged: Option<ProviderDispatchRecord>,
    committed: Vec<ProviderDispatchRecord>,
    seq: u64,
}

impl DispatchLog {
    pub fn stage(
        &mut self,
        intent: &ExactEffectIntent,
        now: LogicalInstant,
    ) -> ProviderDispatchRecord {
        self.seq += 1;
        let record = ProviderDispatchRecord {
            id: ProviderDispatchId(format!("dispatch/{}/{}", intent.run.run_id, self.seq)),
            intent_digest: intent.digest_hex(),
            idempotency_key: intent.idempotency_key.clone(),
            adapter_contract: intent.adapter_contract(),
            committed_at: now,
        };
        self.staged = Some(record.clone());
        record
    }

    pub fn commit_staged(&mut self) -> Option<ProviderDispatchRecord> {
        let record = self.staged.take()?;
        self.committed.push(record.clone());
        Some(record)
    }

    pub fn committed(&self) -> &[ProviderDispatchRecord] {
        &self.committed
    }

    pub fn staged_is_none(&self) -> bool {
        self.staged.is_none()
    }

    pub fn staged_is_some(&self) -> bool {
        self.staged.is_some()
    }
}

/// Why a dispatch was refused at the enforcement boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchRefusal {
    Fence(String),
    Handle(String),
    GrantReusedOrRebound(String),
    Credential(String),
    CrashBeforeRecord,
    CrashAfterRecordBeforeProvider,
    CrashAfterProviderBeforeReceipt,
}

/// The result of one gate traversal.
#[derive(Debug)]
pub enum DispatchOutcome {
    /// Record committed, provider executed, receipt ready to record.
    Executed {
        record: ProviderDispatchRecord,
        call: ProviderCallResult,
    },
    /// Provider executed but the response was lost: UNKNOWN, no receipt.
    ResponseLost {
        record: ProviderDispatchRecord,
    },
    /// Refused before any record/provider call.
    Refused(DispatchRefusal),
    /// Crash points: committed state at each boundary.
    CrashBeforeRecord,
    CrashAfterRecord,
    CrashAfterProvider {
        record: ProviderDispatchRecord,
    },
    CrashAfterReceipt {
        record: ProviderDispatchRecord,
        reality: ObservedReality,
    },
}

/// All inputs to one enforcement traversal.
pub struct DispatchInputs<'a> {
    pub intent: &'a ExactEffectIntent,
    pub grant: &'a mut EffectGrant,
    pub fence: &'a dyn ExecutionFence,
    pub handle: &'a ResourceHandle,
    pub adapter_contract: &'a str,
    pub broker: Option<&'a FakeCredentialBroker>,
    pub lease: Option<&'a CredentialLease>,
    pub audience: Option<&'a str>,
    pub log: &'a mut DispatchLog,
    pub provider: &'a mut FakeProvider,
    pub now: LogicalInstant,
    pub crash: Option<DispatchCrash>,
}

/// The single dispatch entry point. A provider call is only possible
/// through this function.
pub fn dispatch(inputs: DispatchInputs<'_>) -> DispatchOutcome {
    let DispatchInputs {
        intent,
        grant,
        fence,
        handle,
        adapter_contract,
        broker,
        lease,
        audience,
        log,
        provider,
        now,
        crash,
    } = inputs;

    // 1. Execution fence (StartPermit + canonical fact + generation).
    if let Err(reason) = fence.valid_for(intent) {
        return DispatchOutcome::Refused(DispatchRefusal::Fence(reason));
    }

    // 2. Grant re-validation: exact digest (TOCTOU) and single-use consume.
    if grant.intent_digest != intent.digest_hex() {
        return DispatchOutcome::Refused(DispatchRefusal::GrantReusedOrRebound(
            "grant bound to a different intent digest".to_owned(),
        ));
    }
    if grant.consume().is_err() {
        return DispatchOutcome::Refused(DispatchRefusal::GrantReusedOrRebound(
            "single-intent grant already consumed".to_owned(),
        ));
    }

    // 3. Resource handle re-check at the call boundary.
    if let Err(denial) = handle.check(intent, adapter_contract) {
        return DispatchOutcome::Refused(DispatchRefusal::Handle(format!("{denial:?}")));
    }

    // 4. Credential lease verification (when the adapter requires one).
    if let (Some(broker), Some(lease), Some(audience)) = (broker, lease, audience) {
        if let Err(denial) = broker.verify(lease, intent, audience, now) {
            return DispatchOutcome::Refused(DispatchRefusal::Credential(format!("{denial:?}")));
        }
    }

    // 5. Dispatch record: stage → (crash) → commit BEFORE the provider.
    if matches!(crash, Some(DispatchCrash::BeforeDispatchRecord)) {
        return DispatchOutcome::CrashBeforeRecord;
    }
    let _staged = log.stage(intent, now);
    if matches!(crash, Some(DispatchCrash::AfterDispatchBeforeProvider)) {
        return DispatchOutcome::CrashAfterRecord;
    }
    let Some(record) = log.commit_staged() else {
        return DispatchOutcome::CrashBeforeRecord;
    };

    // 6. Provider call under the stable idempotency key.
    let call = match provider.call(
        &record.idempotency_key,
        intent.attempt_generation,
        intent.attempt_generation,
    ) {
        Ok(result) => result,
        Err(error) => {
            use crate::provider::ProviderErrorKind;
            match error.kind {
                ProviderErrorKind::ResponseLost => {
                    return DispatchOutcome::ResponseLost { record };
                }
                ProviderErrorKind::StaleGeneration | ProviderErrorKind::Unconfigured => {
                    return DispatchOutcome::Refused(DispatchRefusal::Handle(
                        "provider refused".to_owned(),
                    ));
                }
            }
        }
    };

    if matches!(crash, Some(DispatchCrash::AfterProviderBeforeReceipt)) {
        return DispatchOutcome::CrashAfterProvider { record };
    }
    if matches!(crash, Some(DispatchCrash::AfterReceiptBeforeOutcome)) {
        return DispatchOutcome::CrashAfterReceipt {
            record,
            reality: call.reality,
        };
    }

    DispatchOutcome::Executed { record, call }
}
