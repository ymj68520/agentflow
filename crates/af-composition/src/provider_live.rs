//! Round24 controlled live-provider execution, under grant
//! `AF-R24-LIVE-GRANT-001`
//! (`engineering/policies/round24-live-provider-grant.md`).
//!
//! Everything in this module lives strictly inside the existing provider
//! boundaries: the transport implements the existing
//! [`crate::provider::ProviderTransport`] trait, the wire protocol implements
//! the existing [`crate::provider_adapter::ModelProtocolAdapter`] trait, and
//! registration goes through the existing
//! [`crate::provider::ProviderExecutionRegistry`]. No core handler, compiler,
//! reducer or journal change exists here. The offline fixture paths are
//! untouched and there is no fallback from a refused live request to a
//! simulator: a missing credential, an exhausted budget or an invalid
//! configuration is a refusal, never a silent fixture.
//!
//! Grant semantics implemented here (Round22 admission + Round23 contract):
//!
//! * pre-flight conservative cost reservation before any wire byte;
//! * per-request settlement `reserved → executed → settled(usage)` exactly
//!   once, with provider-reported usage recorded verbatim; a missing usage
//!   block keeps the full conservative reserve share (`unreported`), and a
//!   provably-not-sent attempt settles at zero;
//! * timeouts classify locally, keep the full reserve share and never
//!   auto-retry;
//! * redirects are refused before the body is read; the endpoint is the
//!   grant-pinned host/port/path constants and can never come from harness
//!   text, documents or model output;
//! * TLS certificate and hostname verification is always on (rustls with the
//!   webpki-roots trust store);
//! * the credential resolves only inside the transport `execute` boundary
//!   from the single grant-named environment variable, and only its
//!   presence/digest may appear in evidence.

use crate::adapter::adapter_digest;
use crate::error::CompositionError;
use crate::provider::{
    ProviderCancelDisposition, ProviderCapabilities, ProviderFailure, ProviderFinish,
    ProviderIdentity, ProviderMessage, ProviderRequest, ProviderResponse, ProviderToolCall,
    ProviderTransport,
};
use crate::provider_adapter::ModelProtocolAdapter;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Grant constants (AF-R24-LIVE-GRANT-001 §二/§三)
// ---------------------------------------------------------------------------

/// The grant this module implements. Registration and execution refuse to run
/// when the grant file is absent, so the constants can never silently outlive
/// their authorization.
pub const GRANT_ID: &str = "AF-R24-LIVE-GRANT-001";
/// Repository path of the grant document. Checked at registration time.
pub const GRANT_FILE: &str = "engineering/policies/round24-live-provider-grant.md";

/// Grant-pinned endpoint. No other host, port, scheme or path is legal.
pub const GRANT_HOST: &str = "chat.cordapp.org";
pub const GRANT_PORT: u16 = 443;
pub const GRANT_PATH: &str = "/v1/chat/completions";

/// Grant-pinned provider and model identity. The Owner message named the
/// model `deepseek_flash`; the provider's own model list (discovery,
/// grant §九 appendix) serves the same model as `deepseek-flash`, and that
/// provider-official spelling is the wire identity of this round.
pub const GRANT_PROVIDER_ID: &str = "cordapp";
pub const GRANT_MODEL_ID: &str = "deepseek-flash";
/// The grant names the model, not a version; receipts pin the grant.
pub const GRANT_MODEL_VERSION: &str = "grant-001-pinned";

/// The single environment variable the credential resolves from, only inside
/// the transport execute boundary. No other environment variable or system
/// credential is ever read.
pub const GRANT_CREDENTIAL_ENV: &str = "AF_R24_LIVE_API_KEY";
/// The credential-handle token a [`crate::provider_adapter::ProviderModelConfig`]
/// must carry so the live transport will resolve the grant credential.
pub const GRANT_CREDENTIAL_HANDLE: &str = "env:AF_R24_LIVE_API_KEY";

/// Maximum executed live requests for the whole experiment. Every wire
/// attempt counts, whatever its outcome; provably-not-sent attempts do not.
pub const GRANT_MAX_REQUESTS: usize = 12;
/// Grant ceilings. The encoded request must fit the transport declaration.
pub const GRANT_MAX_REQUEST_BYTES: usize = 64 * 1024;
/// Response bytes the channel will read at most.
pub const GRANT_MAX_RESPONSE_BYTES: usize = 64 * 1024;
/// Response ceiling a live model configuration may declare at most. The
/// normal response-validation path enforces the configured value.
pub const GRANT_MAX_VALIDATED_RESPONSE_BYTES: usize = 16 * 1024;
/// Hard `max_tokens` of every encoded request. This bounds the billable
/// output of one request regardless of model behavior.
pub const GRANT_MAX_OUTPUT_TOKENS: u64 = 512;
/// Connect window.
pub const GRANT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Outer response window (contract: 30 s). A configured
/// [`crate::provider_adapter::ProviderModelConfig`] window may tighten it, never widen it.
pub const GRANT_RESPONSE_DEADLINE: Duration = Duration::from_secs(30);
/// Per-read-operation stall window.
const READ_OP_TIMEOUT: Duration = Duration::from_secs(5);
/// Per-write-operation stall window.
const WRITE_OP_TIMEOUT: Duration = Duration::from_secs(10);
/// Maximum HTTP header block bytes before the response is refused.
const MAX_HEADER_BYTES: usize = 32 * 1024;

/// Conservative upper-bound price used for reservations and settlements, in
/// micro-USD per token (0.1 USD per 1K tokens). Every cost figure in the
/// ledger is a conservative estimate against this cap, never a bill fact.
pub const GRANT_PRICE_CAP_MICRO_USD_PER_TOKEN: u64 = 100;
/// The Owner authorization names no cost ceiling ("无费用限制"); the ledger
/// models that as the largest representable ceiling. The operative experiment
/// limit is [`GRANT_MAX_REQUESTS`] plus the byte ceilings above.
pub const GRANT_COST_CEILING_MICRO_USD: u64 = u64::MAX;

/// Declared transport implementation pin participating in registration.
pub const LIVE_IMPLEMENTATION_PIN: &str = "live-https-rustls-0.23.43+ring-0.17.14";

/// The Owner-designated authorization source of this round (Round25 goal
/// §五). The file carries the endpoint, the credential and the authorization
/// decision verbatim. It is read locally at the binding boundary only: the
/// credential material never leaves the process, is never copied into
/// evidence, seals, logs or Debug output, and only its digest and the
/// sanitized decision ever surface.
pub const GRANT_SOURCE_FILE: &str = "/home/ymj68520/授权文件.txt";

/// The fixed live-experiment ceiling of this round (goal §十): at most four
/// actual wire requests, whatever the authorization text permits. It is an
/// execution discipline of the round, not an Owner statement.
pub const ROUND25_EXPERIMENT_MAX_REQUESTS: usize = 4;

/// Whether the Round24 grant document is present in the checkout (the
/// historical registration gate). The Round25 live transport additionally
/// requires a valid [`LiveProviderGrant`] binding.
#[must_use]
pub fn grant_document_present() -> bool {
    let from_manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(GRANT_FILE);
    from_manifest.is_file() || std::path::Path::new(GRANT_FILE).is_file()
}

/// The immutable, sanitized binding of one live provider authorization
/// (Round25 goal §五). Constructed only by strictly parsing the
/// Owner-designated authorization file; every field is validated before the
/// binding exists:
///
/// * the file must be non-empty and every line `key="value"`, no duplicate
///   keys, with `base_url`, `api_key`, `model_id` and an `授权` decision;
/// * `base_url` must resolve to exactly the grant-pinned HTTPS endpoint
///   ([`LiveEndpoint::grant`]) — other schemes, hosts, ports or paths
///   refuse;
/// * `model_id` must be the Owner spelling `deepseek_flash` or the
///   provider-official `deepseek-flash` (the documented, Round24-verified
///   mapping — discovery ever found only the hyphen spelling on the wire);
///   any other model refuses;
/// * the decision line must grant (`授权：…`); a refusal, revocation or
///   empty decision refuses the binding;
/// * the credential must be non-empty and control-character-free; only its
///   SHA-256 digest is retained alongside the material, which lives only
///   inside this struct and is resolved only inside the transport execute
///   boundary;
/// * an explicit validity term must not have passed when the binding is
///   opened; a file without one is session-scoped (the Round24 experiment
///   STOP closed its grant, so a stale checkout cannot authorize a new
///   process).
///
/// The binding can never be widened by a front end or a normal session
/// operation: it is built from the pinned source file only, and
/// [`LiveProviderGrant::evidence`] exposes only the sanitized identity.
#[derive(Clone)]
pub struct LiveProviderGrant {
    source_path: String,
    source_sha256: String,
    endpoint: (String, u16, String),
    owner_model_spelling: String,
    wire_model_id: String,
    decision: String,
    credential_sha256: String,
    /// The credential material itself. Never logged, never Debug-formatted,
    /// never copied into evidence; resolved only inside the transport
    /// execute boundary.
    credential_material: String,
    bound_at_unix_ms: u64,
    max_requests: usize,
}

impl std::fmt::Debug for LiveProviderGrant {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveProviderGrant")
            .field("source_path", &self.source_path)
            .field("source_sha256", &self.source_sha256)
            .field("endpoint", &self.endpoint)
            .field("owner_model_spelling", &self.owner_model_spelling)
            .field("wire_model_id", &self.wire_model_id)
            .field("decision", &self.decision)
            .field("credential_sha256", &self.credential_sha256)
            .field("credential_material", &"<redacted>")
            .field("bound_at_unix_ms", &self.bound_at_unix_ms)
            .field("max_requests", &self.max_requests)
            .finish()
    }
}

/// SHA-256 over the exact byte slice, hex-lowercase (the same internal
/// digest facility the rest of the composition crate uses).
fn sha256_hex(bytes: &[u8]) -> String {
    af_durability::journal::internal_sha2(bytes).iter().fold(
        String::with_capacity(64),
        |mut hex, byte| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
            hex
        },
    )
}

impl LiveProviderGrant {
    /// Opens and validates the authorization at `path`.
    ///
    /// # Errors
    /// [`CompositionError`] with a stable `live_grant_*` code for every
    /// refusal class (absent, empty, malformed, wrong endpoint, unknown
    /// model, refusal decision, empty credential, expired term).
    pub fn open(path: &str) -> Result<Self, CompositionError> {
        let bytes = std::fs::read(path).map_err(|_| {
            CompositionError::new(
                "live_grant_absent",
                format!("the owner authorization file {path} is missing or unreadable"),
            )
        })?;
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Err(CompositionError::new(
                "live_grant_empty",
                format!("the owner authorization file {path} is empty"),
            ));
        }
        let text = String::from_utf8(bytes.clone()).map_err(|_| {
            CompositionError::new(
                "live_grant_malformed",
                format!("the owner authorization file {path} is not valid UTF-8"),
            )
        })?;
        let mut fields: BTreeMap<String, String> = BTreeMap::new();
        let mut decision: Option<String> = None;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("授权")
                && let Some(value) = rest.strip_prefix('：').or_else(|| rest.strip_prefix(':'))
            {
                if decision.replace(value.trim().to_owned()).is_some() {
                    return Err(CompositionError::new(
                        "live_grant_malformed",
                        "duplicate authorization decision line",
                    ));
                }
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(CompositionError::new(
                    "live_grant_malformed",
                    format!("authorization line {line:?} is not key=\"value\""),
                ));
            };
            let key = key.trim().to_owned();
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
                .ok_or_else(|| {
                    CompositionError::new(
                        "live_grant_malformed",
                        format!("authorization value of {key:?} is not quoted"),
                    )
                })?
                .to_owned();
            if fields.insert(key.clone(), value).is_some() {
                return Err(CompositionError::new(
                    "live_grant_malformed",
                    format!("duplicate authorization key {key:?}"),
                ));
            }
        }
        let Some(decision_text) = decision else {
            return Err(CompositionError::new(
                "live_grant_not_granted",
                format!("the owner authorization file {path} carries no 授权 decision line"),
            ));
        };
        // The `授权：` line prefix IS the grant marker (only such a line is
        // recognized as a decision); the text after it is the scope. An
        // empty scope is malformed, and any other decision form never
        // reaches this point — the binding is only constructible from an
        // explicit grant line.
        if decision_text.is_empty() {
            return Err(CompositionError::new(
                "live_grant_malformed",
                "the authorization decision line carries no scope text",
            ));
        }
        let base_url = fields.get("base_url").ok_or_else(|| {
            CompositionError::new(
                "live_grant_malformed",
                format!("the owner authorization file {path} has no base_url"),
            )
        })?;
        let endpoint = Self::validate_base_url(base_url)?;
        let api_key = fields.get("api_key").ok_or_else(|| {
            CompositionError::new(
                "live_grant_malformed",
                format!("the owner authorization file {path} has no api_key"),
            )
        })?;
        if api_key.is_empty() || api_key.chars().any(char::is_control) {
            return Err(CompositionError::new(
                "live_grant_credential_invalid",
                "the owner authorization credential is empty or carries control bytes",
            ));
        }
        let owner_spelling = fields.get("model_id").ok_or_else(|| {
            CompositionError::new(
                "live_grant_malformed",
                format!("the owner authorization file {path} has no model_id"),
            )
        })?;
        // The documented Owner-spelling mapping (Round24-verified): the
        // provider's own model list serves `deepseek-flash`; the underscore
        // spelling names the same model. No other model can enter the
        // transport.
        let wire_model = match owner_spelling.as_str() {
            "deepseek_flash" | "deepseek-flash" => GRANT_MODEL_ID,
            other => {
                return Err(CompositionError::new(
                    "live_grant_model_unknown",
                    format!("authorization names model {other:?}; the grant pins {GRANT_MODEL_ID}"),
                ));
            }
        };
        // An explicit validity term must not have passed. The current file
        // carries none: the binding is session-scoped, exactly the Round24
        // experiment semantics (its STOP closed the session grant).
        if let Some(expires) = fields.get("expires") {
            let expired = chrono_parse_expired(expires);
            if expired {
                return Err(CompositionError::new(
                    "live_grant_expired",
                    format!("the owner authorization term {expires:?} has passed"),
                ));
            }
        }
        Ok(Self {
            source_path: path.to_owned(),
            source_sha256: sha256_hex(&bytes),
            endpoint,
            owner_model_spelling: owner_spelling.clone(),
            wire_model_id: wire_model.to_owned(),
            decision: decision_text,
            credential_sha256: sha256_hex(api_key.as_bytes()),
            credential_material: api_key.clone(),
            bound_at_unix_ms: unix_now_ms(),
            max_requests: ROUND25_EXPERIMENT_MAX_REQUESTS,
        })
    }

    /// Validates a `base_url` against the grant-pinned endpoint. Only an
    /// https URL whose host, port and path prefix equal the pinned
    /// constants is accepted.
    fn validate_base_url(base_url: &str) -> Result<(String, u16, String), CompositionError> {
        let refused = |why: String| {
            CompositionError::new(
                "live_grant_endpoint_mismatch",
                format!("base_url {base_url:?} does not resolve to the grant endpoint: {why}"),
            )
        };
        let Some((scheme, rest)) = base_url.split_once("://") else {
            return Err(refused("no scheme".to_owned()));
        };
        if !scheme.eq_ignore_ascii_case("https") {
            return Err(refused(format!("scheme {scheme} is not https")));
        }
        let (authority, path) = match rest.split_once('/') {
            Some((authority, path)) => (authority, format!("/{path}")),
            None => (rest, "/".to_owned()),
        };
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (
                host,
                port.parse::<u16>()
                    .map_err(|_| refused(format!("port {port:?} is not a number")))?,
            ),
            None => (authority, 443u16),
        };
        if host != GRANT_HOST {
            return Err(refused(format!("host {host:?} is not {GRANT_HOST}")));
        }
        if port != GRANT_PORT {
            return Err(refused(format!("port {port} is not {GRANT_PORT}")));
        }
        // The pinned request path must live under the declared base path.
        if !(path == "/" || GRANT_PATH.starts_with(path.as_str())) {
            return Err(refused(format!(
                "path {path:?} does not prefix {GRANT_PATH}"
            )));
        }
        Ok((host.to_owned(), port, GRANT_PATH.to_owned()))
    }

    /// The validated endpoint of this authorization: the parsed host, port
    /// and the pinned request path.
    #[must_use]
    pub fn bound_endpoint(&self) -> (&str, u16, &str) {
        (&self.endpoint.0, self.endpoint.1, &self.endpoint.2)
    }

    /// The grant-pinned endpoint of this authorization.
    #[must_use]
    pub fn endpoint(&self) -> LiveEndpoint {
        LiveEndpoint::grant()
    }

    /// The wire model identity after the verified Owner-spelling mapping.
    #[must_use]
    pub fn wire_model_id(&self) -> &str {
        &self.wire_model_id
    }

    /// The live-experiment request ceiling of this binding.
    #[must_use]
    pub const fn max_requests(&self) -> usize {
        self.max_requests
    }

    /// The sanitized evidence row: digests and identity only — never the
    /// credential material, never the file content.
    #[must_use]
    pub fn evidence(&self) -> Value {
        json!({
            "source_path": self.source_path,
            "source_sha256": self.source_sha256,
            "endpoint": {
                "host": self.endpoint.0,
                "port": self.endpoint.1,
                "path": self.endpoint.2,
            },
            "owner_model_spelling": self.owner_model_spelling,
            "wire_model_id": self.wire_model_id,
            "decision": self.decision,
            "credential_sha256": self.credential_sha256,
            "bound_at_unix_ms": self.bound_at_unix_ms,
            "experiment_max_requests": self.max_requests,
            "credential_material": "<redacted>",
        })
    }

    /// Resolves the credential material inside the execute boundary. Not
    /// part of any evidence path.
    #[must_use]
    pub(crate) fn credential_material(&self) -> &str {
        &self.credential_material
    }
}

/// Whether an explicit `expires` term (unix seconds, unix milliseconds, or
/// `YYYY-MM-DD` UTC) has already passed at binding time.
/// The current unix time in whole milliseconds (0 before the epoch, which
/// no binding or term comparison treats as a live grant).
fn unix_now_ms() -> u64 {
    u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or_default(),
    )
    .unwrap_or_default()
}

fn chrono_parse_expired(term: &str) -> bool {
    let now_ms = unix_now_ms();
    if let Ok(value) = term.trim().parse::<u64>() {
        // 10^11 separates unix seconds (≈ 2.5e9) from unix milliseconds
        // (≈ 1.7e12) for any plausible term.
        let deadline_ms = if value >= 100_000_000_000 {
            value
        } else {
            value.saturating_mul(1000)
        };
        return now_ms > deadline_ms;
    }
    // YYYY-MM-DD UTC midnight, via days-from-civil.
    let parts: Vec<&str> = term.trim().split('-').collect();
    if parts.len() == 3
        && let (Ok(year), Ok(month), Ok(day)) = (
            parts[0].parse::<i64>(),
            parts[1].parse::<i64>(),
            parts[2].parse::<i64>(),
        )
    {
        let deadline_days = days_from_civil(year, month, day);
        let today_days = i64::try_from(now_ms / 86_400_000).unwrap_or(i64::MAX);
        return today_days > deadline_days;
    }
    // Unparseable term: refuse conservatively.
    true
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_of_year = (month + 9) % 12;
    let day_of_year = (153 * month_of_year + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Whether a valid Owner authorization binding exists right now. The live
/// transport constructs only from this binding.
#[must_use]
pub fn owner_grant_present() -> bool {
    LiveProviderGrant::open(GRANT_SOURCE_FILE).is_ok()
}

/// Whether the credential is resolvable right now. Observation only — the
/// transport re-resolves and refuses inside `execute`.
#[must_use]
pub fn grant_credential_present() -> bool {
    std::env::var(GRANT_CREDENTIAL_ENV).is_ok_and(|value| !value.is_empty())
}

// ---------------------------------------------------------------------------
// Request/cost ledger
// ---------------------------------------------------------------------------

/// Provider-reported usage of one settled request, recorded verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveUsage {
    /// The attempt provably never reached the provider (pre-request
    /// connect/TLS failure): settles at zero.
    NotSent,
    /// No usable usage block (timeout, truncation, malformed or absent
    /// block): keeps the full conservative reserve share, never released
    /// automatically (manual reconciliation is an operator step).
    Unreported,
    /// The provider's own usage block, recorded verbatim.
    Reported {
        prompt_tokens: u64,
        completion_tokens: u64,
        total_tokens: u64,
    },
}

/// One redacted ledger receipt row. No credential, no Authorization header,
/// no request/response bodies, no user text — sizes, classes, digests-free
/// facts only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveReceiptRow {
    /// Monotonic receipt sequence.
    pub seq: u64,
    /// Grant-pinned endpoint identity (host/port/path constants).
    pub endpoint: String,
    /// Provider/model identity of the attempt.
    pub model: String,
    /// Outcome class (`http_200`, `http_rejected_401`, `redirect_refused`,
    /// `response_timeout`, `connect_error`, `protocol_malformed_json`, ...).
    pub outcome: String,
    /// Encoded request bytes actually offered to the channel.
    pub request_bytes: usize,
    /// Response bytes actually read, when any.
    pub response_bytes: Option<usize>,
    /// Normalized finish token of a decoded response, when reached.
    pub finish: Option<&'static str>,
    /// Settlement usage.
    pub usage: LiveUsage,
    /// `reported` / `unreported_retained` / `not_sent`.
    pub settlement: String,
    /// Conservative reservation share (micro-USD estimate).
    pub reserved_cost_micro_usd: u64,
    /// Settled conservative cost (micro-USD estimate).
    pub settled_cost_micro_usd: u64,
}

impl LiveReceiptRow {
    /// Evidence-safe JSON row. Redacted by construction.
    #[must_use]
    pub fn evidence(&self) -> Value {
        let usage = match &self.usage {
            LiveUsage::NotSent => json!({"class": "not_sent"}),
            LiveUsage::Unreported => json!({"class": "unreported"}),
            LiveUsage::Reported {
                prompt_tokens,
                completion_tokens,
                total_tokens,
            } => json!({
                "class": "reported",
                "prompt_tokens": prompt_tokens,
                "completion_tokens": completion_tokens,
                "total_tokens": total_tokens,
            }),
        };
        json!({
            "seq": self.seq,
            "endpoint": self.endpoint,
            "model": self.model,
            "outcome": self.outcome,
            "request_bytes": self.request_bytes,
            "response_bytes": self.response_bytes,
            "finish": self.finish,
            "usage": usage,
            "settlement": self.settlement,
            "reserved_cost_micro_usd": self.reserved_cost_micro_usd,
            "settled_cost_micro_usd": self.settled_cost_micro_usd,
        })
    }
}

/// Lifecycle stage of one live wire attempt (Round25 goal §六). The stage
/// machine is: `Reserved → Sending → Sent → Settled`, with `NotSent` for a
/// provably-never-sent attempt and `Unknown` for a sent attempt whose
/// outcome was never observed. An occupied stage holds its quota slot: the
/// cap counts sent attempts AND every in-flight reservation, so concurrent
/// reservations can never race past the ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveRequestStage {
    /// Reserved; no wire byte yet.
    Reserved,
    /// The transport is about to write; the slot is spent either way.
    Sending,
    /// The request was written to the wire.
    Sent,
    /// The send provably did not happen (pre-write connect/TLS refusal).
    NotSent,
    /// The request was sent but its outcome was never observed. Retained
    /// conservatively; never auto-released, not even at process end.
    Unknown,
    /// Settled exactly once.
    Settled,
}

impl LiveRequestStage {
    /// Stable evidence token.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reserved => "reserved",
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::NotSent => "not_sent",
            Self::Unknown => "unknown",
            Self::Settled => "settled",
        }
    }
}

/// One live wire attempt. Produced by
/// [`LiveRequestLedger::reserve`] before any wire byte; its stage advances
/// only forward; settled exactly once through [`LiveRequestLedger::settle`].
/// The reservation is bound to its owning ledger — settling it against any
/// other ledger instance refuses.
#[derive(Debug)]
pub struct LiveReservation {
    seq: u64,
    ledger_id: u64,
    stage: Mutex<LiveRequestStage>,
    reserved_cost_micro_usd: u64,
    /// Round39 P0: the durable reservation id, present only when the host
    /// admitted a persistent approved root for this ledger.
    durable_reservation: Option<String>,
}

impl LiveReservation {
    /// The conservative share this attempt reserved (micro-USD estimate).
    #[must_use]
    pub fn reserved_cost_micro_usd(&self) -> u64 {
        self.reserved_cost_micro_usd
    }

    /// The current lifecycle stage.
    #[must_use]
    pub fn stage(&self) -> LiveRequestStage {
        self.stage
            .lock()
            .map_or(LiveRequestStage::Unknown, |stage| *stage)
    }
}

#[derive(Debug)]
struct LedgerInner {
    next_seq: u64,
    ledger_id: u64,
    /// The live-experiment request ceiling of this ledger.
    cap: usize,
    /// Reservations taken (including provably-not-sent attempts).
    reserved: usize,
    /// Attempts that actually sent a wire request (billable class). The
    /// counter advances exactly once per reservation, at the Sent
    /// transition.
    executed: usize,
    /// Reservations currently occupying a quota slot (Reserved/Sending/
    /// Sent/Unknown stages). Released when a reservation proves NotSent or
    /// settles.
    in_flight: usize,
    /// Attempts settled exactly once.
    settled: usize,
    /// Settled conservative cost total (micro-USD estimate).
    settled_cost_micro_usd: u64,
    rows: Vec<LiveReceiptRow>,
}

/// The process-global experiment ledger (Round25 goal §六): one
/// authorization, one ledger. Different sessions, runtimes and transports
/// share it, so no code path can reset the grant budget by constructing a
/// fresh ledger. Created with this round's fixed experiment ceiling.
static GLOBAL_LEDGER: std::sync::OnceLock<Arc<LiveRequestLedger>> = std::sync::OnceLock::new();

/// The experiment's independent request/cost ledger. Every live transport
/// instance shares ONE ledger per authorization so the caps hold
/// process-wide; the production paths use [`LiveRequestLedger::global`].
#[derive(Debug)]
pub struct LiveRequestLedger {
    inner: Mutex<LedgerInner>,
    /// Round39 P0: the persistent projection of wire consumption onto the
    /// existing global resource ledger under the host's admitted approved
    /// root. Attached only when a real durable authority exists; operations
    /// that require durable authority refuse when it is absent.
    durable: crate::provider_durable::DurableLiveAttachment,
}

impl Default for LiveRequestLedger {
    fn default() -> Self {
        Self::with_cap(GRANT_MAX_REQUESTS)
    }
}

impl LiveRequestLedger {
    /// An empty ledger at the historical experiment ceiling.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty ledger at an explicit ceiling (a fresh experiment batch).
    /// Zero or absurd ceilings refuse.
    ///
    /// # Errors
    /// Never in release; the ceiling is clamped to the structural maximum.
    #[must_use]
    pub fn with_cap(cap: usize) -> Self {
        Self {
            inner: Mutex::new(LedgerInner {
                next_seq: 0,
                ledger_id: next_ledger_id(),
                cap: cap.clamp(1, GRANT_MAX_REQUESTS),
                reserved: 0,
                executed: 0,
                in_flight: 0,
                settled: 0,
                settled_cost_micro_usd: 0,
                rows: Vec::new(),
            }),
            durable: crate::provider_durable::DurableLiveAttachment::default(),
        }
    }

    /// The process-global ledger of this round, created at the fixed
    /// experiment ceiling on first use. Every session, runtime and
    /// transport of the process shares this one instance.
    #[must_use]
    pub fn global() -> Arc<Self> {
        Arc::clone(
            GLOBAL_LEDGER.get_or_init(|| Arc::new(Self::with_cap(ROUND25_EXPERIMENT_MAX_REQUESTS))),
        )
    }

    /// Round39 P0: attaches the persistent durable projection of this
    /// ledger's wire consumption. Called by the product live-enable path
    /// once the host's admitted approved root is known. Opening an
    /// unadmitted root fails hard — the live transport then refuses at the
    /// first reserve, before any wire byte.
    ///
    /// # Errors
    /// When the durable global ledger cannot be opened or reconciled.
    pub fn attach_durable_projection(
        &self,
        approved_root: &std::path::Path,
        experiment_tag: &str,
    ) -> Result<(), String> {
        let cap = self
            .inner
            .lock()
            .map_err(|_| "ledger poisoned".to_owned())?
            .cap;
        let durable_grant_id = if experiment_tag == "round39-live-persistent" {
            crate::durable_takeover::verify_round39_live_persistent_grant()
                .map_err(|error| error.to_string())?;
            crate::durable_takeover::R39_LIVE_PERSISTENT_GRANT_ID
        } else {
            GRANT_ID
        };
        self.durable
            .attach(approved_root, durable_grant_id, cap, experiment_tag)
    }

    /// Whether a persistent durable authority is attached to this ledger.
    #[must_use]
    pub fn durable_attached(&self) -> bool {
        self.durable.is_attached()
    }

    /// Sanitized durable evidence (reservation ids, units, statuses, and the
    /// durable ceiling rule) for read-only status surfaces.
    #[must_use]
    pub fn durable_evidence(&self) -> Value {
        self.durable.evidence()
    }

    /// Pre-flight reservation of one wire attempt. Refused locally — before
    /// any wire byte — when the ceiling is exhausted, counting BOTH sent
    /// attempts and every in-flight reservation: the quota slot is
    /// atomically occupied here, not when a response later comes back.
    ///
    /// # Errors
    /// [`ProviderFailure::OverLimit`] when the experiment budget (sent +
    /// in-flight) is exhausted.
    pub fn reserve(&self, request_bytes: usize) -> Result<LiveReservation, ProviderFailure> {
        let mut inner = self.inner.lock().map_err(|_| ProviderFailure::Unknown)?;
        if inner.executed + inner.in_flight >= inner.cap {
            return Err(ProviderFailure::OverLimit {
                field: "experiment_request_budget",
            });
        }
        // Round39 P0: when a durable authority is attached the durable
        // reservation is taken FIRST, with its own ceiling check against
        // durable executed + in-flight consumption — a restart can never
        // refresh a spent quota. The durable request id travels on the
        // reservation so the later Send/Settle facts bind exactly to it.
        let mut durable_seq: Option<u64> = None;
        let durable_reservation = if self.durable.is_attached() {
            let reserved = self
                .durable
                .with(|projection| {
                    let seq = projection.next_free_seq();
                    projection.reserve(seq, inner.in_flight).map(|id| (seq, id))
                })
                .map_err(|_| ProviderFailure::OverLimit {
                    field: "durable_experiment_request_budget",
                })?;
            durable_seq = Some(reserved.0);
            Some(reserved.1)
        } else {
            None
        };
        // Conservative per-request share: input estimated at one token per
        // byte (never an under-estimate), output at the hard max_tokens cap
        // plus the full response-cap share.
        let tokens = u64::try_from(request_bytes).unwrap_or(u64::MAX)
            + GRANT_MAX_OUTPUT_TOKENS
            + GRANT_MAX_RESPONSE_BYTES as u64;
        let reserved_cost = GRANT_PRICE_CAP_MICRO_USD_PER_TOKEN.saturating_mul(tokens);
        // With a durable authority attached the durable sequence is the
        // identity of this attempt; the in-process counter follows it so the
        // receipt rows and the durable facts carry the same sequence.
        if let Some(seq) = durable_seq {
            inner.next_seq = inner.next_seq.max(seq - 1);
        }
        inner.next_seq += 1;
        inner.reserved += 1;
        inner.in_flight += 1;
        Ok(LiveReservation {
            seq: inner.next_seq,
            ledger_id: inner.ledger_id,
            stage: Mutex::new(LiveRequestStage::Reserved),
            reserved_cost_micro_usd: reserved_cost,
            durable_reservation,
        })
    }

    /// Marks the attempt as about to write the request: `Reserved →
    /// Sending`. Exactly once; a second transition or any transition from a
    /// later stage refuses.
    ///
    /// # Errors
    /// When the reservation is not in the `Reserved` stage.
    pub fn mark_sending(&self, reservation: &LiveReservation) -> Result<(), String> {
        let inner = self
            .inner
            .lock()
            .map_err(|_| "ledger poisoned".to_owned())?;
        if reservation.ledger_id != inner.ledger_id {
            return Err(format!(
                "reservation {} belongs to a different authorization ledger",
                reservation.seq
            ));
        }
        let mut stage = reservation
            .stage
            .lock()
            .map_err(|_| "reservation poisoned".to_owned())?;
        if *stage != LiveRequestStage::Reserved {
            return Err(format!(
                "reservation {} is {:?}, not Reserved",
                reservation.seq, *stage
            ));
        }
        *stage = LiveRequestStage::Sending;
        Ok(())
    }

    /// Marks the attempt as having actually written the request to the wire:
    /// `Sending → Sent` (or `Reserved → Sent` for atomic write paths). The
    /// executed counter advances EXACTLY ONCE here — a second call refuses,
    /// it never increments again. A provably-never-sent attempt goes
    /// through [`Self::mark_not_sent`] instead.
    ///
    /// # Errors
    /// When the reservation already left the pre-send stages, or belongs to
    /// a different authorization ledger.
    pub fn mark_sent(&self, reservation: &LiveReservation) -> Result<(), String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "ledger poisoned".to_owned())?;
        if reservation.ledger_id != inner.ledger_id {
            return Err(format!(
                "reservation {} belongs to a different authorization ledger",
                reservation.seq
            ));
        }
        let mut stage = reservation
            .stage
            .lock()
            .map_err(|_| "reservation poisoned".to_owned())?;
        if !matches!(
            *stage,
            LiveRequestStage::Reserved | LiveRequestStage::Sending
        ) {
            return Err(format!(
                "reservation {} already left the pre-send stages ({:?})",
                reservation.seq, *stage
            ));
        }
        *stage = LiveRequestStage::Sent;
        inner.executed += 1;
        drop(stage);
        drop(inner);
        // Round39 P0: the durable Send fact is appended exactly once at the
        // same transition as the in-process executed counter — a process
        // death after this point leaves durable evidence that the wire was
        // consumed, and a reopen reconciles any Open remainder to Unknown.
        if let Some(id) = reservation.durable_reservation.as_deref() {
            self.durable
                .with(|projection| projection.mark_sent(id))
                .map_err(|error| error.to_owned())?;
        }
        Ok(())
    }

    /// Marks the attempt as provably never sent (connect/TLS refused before
    /// any wire byte): releases the in-flight quota slot, does NOT count
    /// against the executed ceiling. Exactly once.
    ///
    /// # Errors
    /// When the reservation already left the pre-send stages, or belongs to
    /// a different authorization ledger.
    pub fn mark_not_sent(&self, reservation: &LiveReservation) -> Result<(), String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "ledger poisoned".to_owned())?;
        if reservation.ledger_id != inner.ledger_id {
            return Err(format!(
                "reservation {} belongs to a different authorization ledger",
                reservation.seq
            ));
        }
        let mut stage = reservation
            .stage
            .lock()
            .map_err(|_| "reservation poisoned".to_owned())?;
        if !matches!(
            *stage,
            LiveRequestStage::Reserved | LiveRequestStage::Sending
        ) {
            return Err(format!(
                "reservation {} already left the pre-send stages ({:?})",
                reservation.seq, *stage
            ));
        }
        *stage = LiveRequestStage::NotSent;
        inner.in_flight = inner.in_flight.saturating_sub(1);
        Ok(())
    }

    /// Settles one reservation exactly once. A [`LiveUsage::Reported`] usage
    /// records the provider's own numbers verbatim; [`LiveUsage::Unreported`]
    /// keeps the full reserve share; [`LiveUsage::NotSent`] settles at zero.
    /// A sent-but-never-observed attempt settles as
    /// [`LiveUsage::Unreported`] and stays conservatively retained —
    /// nothing ever auto-releases it. Settling a reservation against a
    /// different authorization ledger refuses.
    ///
    /// # Errors
    /// When the reservation was already settled (double settlement is a
    /// ledger error, never a silent overwrite), or belongs to another
    /// ledger.
    pub fn settle(
        &self,
        reservation: &LiveReservation,
        usage: LiveUsage,
        outcome: &str,
        response_bytes: Option<usize>,
        finish: Option<&'static str>,
        request_bytes: usize,
    ) -> Result<(), String> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| "ledger poisoned".to_owned())?;
        if reservation.ledger_id != inner.ledger_id {
            return Err(format!(
                "reservation {} belongs to a different authorization ledger",
                reservation.seq
            ));
        }
        let mut stage = reservation
            .stage
            .lock()
            .map_err(|_| "reservation poisoned".to_owned())?;
        if *stage == LiveRequestStage::Settled {
            return Err(format!("reservation {} settled twice", reservation.seq));
        }
        let was_in_flight = matches!(
            *stage,
            LiveRequestStage::Reserved
                | LiveRequestStage::Sending
                | LiveRequestStage::Sent
                | LiveRequestStage::Unknown
        );
        *stage = LiveRequestStage::Settled;
        if was_in_flight {
            inner.in_flight = inner.in_flight.saturating_sub(1);
        }
        let settled_cost = match usage {
            LiveUsage::NotSent => 0,
            LiveUsage::Unreported => reservation.reserved_cost_micro_usd,
            LiveUsage::Reported { total_tokens, .. } => {
                GRANT_PRICE_CAP_MICRO_USD_PER_TOKEN.saturating_mul(total_tokens)
            }
        };
        let settlement = match usage {
            LiveUsage::NotSent => "not_sent",
            LiveUsage::Unreported => "unreported_retained",
            LiveUsage::Reported { .. } => "reported",
        };
        inner.settled += 1;
        inner.settled_cost_micro_usd += settled_cost;
        inner.rows.push(LiveReceiptRow {
            seq: reservation.seq,
            endpoint: format!("{GRANT_HOST}:{GRANT_PORT}{GRANT_PATH}"),
            model: format!("{GRANT_PROVIDER_ID}/{GRANT_MODEL_ID}"),
            outcome: outcome.to_owned(),
            request_bytes,
            response_bytes,
            finish,
            usage,
            settlement: settlement.to_owned(),
            reserved_cost_micro_usd: reservation.reserved_cost_micro_usd,
            settled_cost_micro_usd: settled_cost,
        });
        drop(stage);
        drop(inner);
        // Round39 P0: the durable settlement closes exactly this durable
        // reservation (idempotent replay-safe via the P36 identity index).
        if let Some(id) = reservation.durable_reservation.as_deref() {
            self.durable
                .with(|projection| projection.settle(id, settlement))
                .map_err(|error| error.to_owned())?;
        }
        Ok(())
    }

    /// Redacted receipt rows in reservation order.
    #[must_use]
    pub fn receipts(&self) -> Vec<LiveReceiptRow> {
        self.inner
            .lock()
            .map(|inner| inner.rows.clone())
            .unwrap_or_default()
    }

    /// Redacted evidence rows for observation surfaces.
    #[must_use]
    pub fn evidence(&self) -> Vec<Value> {
        self.receipts()
            .iter()
            .map(LiveReceiptRow::evidence)
            .collect()
    }

    /// Attempts that actually sent a wire request.
    #[must_use]
    pub fn executed_requests(&self) -> usize {
        self.inner.lock().map_or(0, |inner| inner.executed)
    }

    /// Reservations taken (including provably-not-sent attempts).
    #[must_use]
    pub fn reserved_requests(&self) -> usize {
        self.inner.lock().map_or(0, |inner| inner.reserved)
    }

    /// Reservations currently occupying a quota slot (in-flight, not yet
    /// settled and not provably-not-sent).
    #[must_use]
    pub fn in_flight_requests(&self) -> usize {
        self.inner.lock().map_or(0, |inner| inner.in_flight)
    }

    /// Settlements completed (exactly once per executed attempt).
    #[must_use]
    pub fn settled_requests(&self) -> usize {
        self.inner.lock().map_or(0, |inner| inner.settled)
    }

    /// Settled conservative cost total (micro-USD estimate).
    #[must_use]
    pub fn settled_cost_micro_usd(&self) -> u64 {
        self.inner
            .lock()
            .map_or(0, |inner| inner.settled_cost_micro_usd)
    }

    /// The ledger's ceiling.
    #[must_use]
    pub fn cap(&self) -> usize {
        self.inner.lock().map_or(0, |inner| inner.cap)
    }
}

/// Distinguishes ledger instances so a reservation can never be settled
/// against a different authorization ledger.
fn next_ledger_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

// ---------------------------------------------------------------------------
// HTTPS channel seam: the only code that touches the network
// ---------------------------------------------------------------------------

/// The grant-pinned endpoint. Constructed from constants only; no input can
/// name or widen it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveEndpoint {
    /// Grant-pinned TLS host.
    pub host: &'static str,
    /// Grant-pinned TLS port.
    pub port: u16,
    /// Grant-pinned request path.
    pub path: &'static str,
}

impl LiveEndpoint {
    /// The grant endpoint.
    #[must_use]
    pub const fn grant() -> Self {
        Self {
            host: GRANT_HOST,
            port: GRANT_PORT,
            path: GRANT_PATH,
        }
    }
}

/// One completed HTTPS reply. Status and body only; no headers are retained.
#[derive(Debug, Clone)]
pub struct HttpsReply {
    /// HTTP status code.
    pub status: u16,
    /// Response body bytes, size-capped by the channel.
    pub body: Vec<u8>,
}

/// Classified channel failure. Error strings carry TLS/I/O diagnostics only —
/// never request bodies, headers or credential material.
#[derive(Debug, Clone)]
pub enum HttpsError {
    /// TCP connect failed or timed out before anything was sent.
    Connect(String),
    /// TLS handshake or certificate/hostname verification failed.
    Tls(String),
    /// Writing the request did not complete (state unknown).
    Write(String),
    /// The outer response window elapsed (request may be executing remotely).
    ResponseTimeout,
    /// The response exceeded the channel's byte cap.
    ResponseTooLarge,
    /// Connection dropped mid-exchange after the request was sent.
    Io(String),
    /// A 3xx status was refused before the body was read.
    RedirectRefused(u16),
}

impl HttpsError {
    /// Stable receipt outcome class.
    #[must_use]
    pub fn class(&self) -> String {
        match self {
            Self::Connect(_) => "connect_error".to_owned(),
            Self::Tls(_) => "tls_error".to_owned(),
            Self::Write(_) => "write_timeout".to_owned(),
            Self::ResponseTimeout => "response_timeout".to_owned(),
            Self::ResponseTooLarge => "response_too_large".to_owned(),
            Self::Io(_) => "io_error".to_owned(),
            Self::RedirectRefused(status) => format!("redirect_refused_{status}"),
        }
    }
}

/// The network seam of the live transport. The production implementation is
/// [`RustlsHttpsChannel`]; tests substitute deterministic scripted channels
/// (no network) for the negative matrix. This seam is not a per-provider
/// dispatch: it is one channel implementation behind one transport.
pub trait LiveHttpsChannel: Send + Sync {
    /// Sends one `POST {path}` with the JSON body and Bearer credential and
    /// returns the classified reply.
    ///
    /// # Errors
    /// [`HttpsError`] for every classified transport failure.
    fn post_json(
        &self,
        endpoint: &LiveEndpoint,
        body: &[u8],
        bearer: &str,
        deadline: Duration,
    ) -> Result<HttpsReply, HttpsError>;
}

/// Production channel: direct TLS (rustls, ring backend) over one TCP
/// connection, HTTP/1.1, `Connection: close`. Certificate and hostname
/// verification always on against the webpki-roots trust store. No proxy, no
/// redirect following (3xx is refused before the body is read), no
/// connection reuse, no retries.
#[derive(Debug, Default)]
pub struct RustlsHttpsChannel;

impl RustlsHttpsChannel {
    fn build_tls_connection(
        endpoint: &LiveEndpoint,
        stream: TcpStream,
    ) -> Result<rustls::StreamOwned<rustls::ClientConnection, TcpStream>, HttpsError> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let versions = [&rustls::version::TLS13, &rustls::version::TLS12];
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&versions)
            .map_err(|error| HttpsError::Tls(error.to_string()))?
            .with_root_certificates(rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            })
            .with_no_client_auth();
        let server_name = rustls::pki_types::ServerName::try_from(endpoint.host.to_owned())
            .map_err(|error| HttpsError::Tls(format!("server name: {error}")))?;
        let connection = rustls::ClientConnection::new(Arc::new(config), server_name)
            .map_err(|error| HttpsError::Tls(error.to_string()))?;
        Ok(rustls::StreamOwned::new(connection, stream))
    }

    fn encode_request(endpoint: &LiveEndpoint, body: &[u8], bearer: &str) -> Vec<u8> {
        // The bearer credential lives only inside this request buffer.
        let mut request = Vec::with_capacity(body.len() + 256);
        request.extend_from_slice(b"POST ");
        request.extend_from_slice(endpoint.path.as_bytes());
        request.extend_from_slice(b" HTTP/1.1\r\nHost: ");
        request.extend_from_slice(endpoint.host.as_bytes());
        request.extend_from_slice(b"\r\nContent-Type: application/json\r\nAccept: application/json\r\nAuthorization: Bearer ");
        request.extend_from_slice(bearer.as_bytes());
        request.extend_from_slice(format!("\r\nContent-Length: {}\r\nConnection: close\r\nUser-Agent: agentflow-round24-live\r\n\r\n", body.len()).as_bytes());
        request.extend_from_slice(body);
        request
    }

    /// Reads until the header terminator, skipping interim 1xx responses,
    /// refusing 3xx before any body byte, and parsing the framing headers
    /// (Content-Length / Transfer-Encoding) that the body reader needs. The
    /// header size bound is enforced on the actual header block.
    fn read_head(
        tls: &mut rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
        deadline: Instant,
    ) -> Result<(u16, HeadFraming, Vec<u8>), HttpsError> {
        let mut head: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            if Instant::now() >= deadline {
                return Err(HttpsError::ResponseTimeout);
            }
            let read = read_with_deadline(tls, deadline, &mut chunk)?;
            if read == 0 {
                return Err(HttpsError::Io(
                    "connection closed before headers".to_owned(),
                ));
            }
            head.extend_from_slice(&chunk[..read]);
            // A hard buffer bound even when no terminator ever arrives.
            if head.len() > MAX_HEADER_BYTES + 8192 {
                return Err(HttpsError::Io("header block too large".to_owned()));
            }
            let Some(split) = find_head_end(&head) else {
                continue;
            };
            let head_bytes = head[..split].to_owned();
            if head_bytes.len() > MAX_HEADER_BYTES {
                return Err(HttpsError::Io("header block too large".to_owned()));
            }
            let status = parse_status(&head_bytes)?;
            if (100..200).contains(&status) {
                // Interim response: drop it and keep reading for the final
                // status line and headers.
                head.drain(..split + 4);
                continue;
            }
            if (300..400).contains(&status) {
                // Contract clause 4: refused before the body is read.
                return Err(HttpsError::RedirectRefused(status));
            }
            let framing = HeadFraming::parse(&head_bytes);
            return Ok((status, framing, head[split + 4..].to_owned()));
        }
    }

    /// Reads the body to completion under its declared framing, capped:
    /// chunked bodies must decode strictly (checked sizes, terminal chunk,
    /// malformed frames refuse), Content-Length bodies must arrive complete
    /// (a premature EOF is a truncation, not a success), and only an
    /// undelimited `Connection: close` body reads to EOF.
    fn read_body(
        tls: &mut rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
        framing: &HeadFraming,
        mut rest: Vec<u8>,
        deadline: Instant,
    ) -> Result<Vec<u8>, HttpsError> {
        let mut body: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];
        // The channel caps raw body bytes; a declared length never sizes
        // an allocation.
        let fill = |body: &mut Vec<u8>, rest: &mut Vec<u8>| -> Result<(), HttpsError> {
            if body.len() + rest.len() > GRANT_MAX_RESPONSE_BYTES {
                return Err(HttpsError::ResponseTooLarge);
            }
            body.append(rest);
            Ok(())
        };
        fill(&mut body, &mut rest)?;
        match framing {
            HeadFraming::Chunked => {
                // Chunked framing terminates itself; EOF before the terminal
                // chunk is a truncation, and a malformed frame refuses the
                // response outright.
                loop {
                    match decode_chunked_complete(&body) {
                        ChunkedState::Complete(decoded) => return Ok(decoded),
                        ChunkedState::Malformed => {
                            return Err(HttpsError::Io("malformed chunked body".to_owned()));
                        }
                        ChunkedState::Incomplete => {}
                    }
                    if Instant::now() >= deadline {
                        return Err(HttpsError::ResponseTimeout);
                    }
                    let read = read_with_deadline(tls, deadline, &mut chunk)?;
                    if read == 0 {
                        return Err(HttpsError::Io("truncated chunked body".to_owned()));
                    }
                    rest.extend_from_slice(&chunk[..read]);
                    fill(&mut body, &mut rest)?;
                }
            }
            HeadFraming::Length(content_length) => {
                let wanted = *content_length;
                if wanted > GRANT_MAX_RESPONSE_BYTES as u64 {
                    return Err(HttpsError::ResponseTooLarge);
                }
                loop {
                    if body.len() as u64 >= wanted {
                        body.truncate(usize::try_from(wanted).unwrap_or(body.len()));
                        return Ok(body);
                    }
                    if Instant::now() >= deadline {
                        return Err(HttpsError::ResponseTimeout);
                    }
                    let read = read_with_deadline(tls, deadline, &mut chunk)?;
                    if read == 0 {
                        return Err(HttpsError::Io(
                            "truncated body: fewer than Content-Length bytes".to_owned(),
                        ));
                    }
                    rest.extend_from_slice(&chunk[..read]);
                    fill(&mut body, &mut rest)?;
                }
            }
            HeadFraming::UntilEof => {
                loop {
                    if Instant::now() >= deadline {
                        return Err(HttpsError::ResponseTimeout);
                    }
                    let read = read_with_deadline(tls, deadline, &mut chunk)?;
                    if read == 0 {
                        break;
                    }
                    rest.extend_from_slice(&chunk[..read]);
                    fill(&mut body, &mut rest)?;
                }
                Ok(body)
            }
        }
    }
}

/// The declared framing of one response head (Round25 goal §七): chunked
/// when `Transfer-Encoding: chunked`, exact length when a single valid
/// `Content-Length` is present, otherwise EOF-delimited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeadFraming {
    Chunked,
    Length(u64),
    UntilEof,
}

impl HeadFraming {
    fn parse(head: &[u8]) -> Self {
        let text = String::from_utf8_lossy(head);
        let mut chunked = false;
        let mut content_length: Option<u64> = None;
        for line in text.lines().skip(1) {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim();
            match name.as_str() {
                "transfer-encoding" => {
                    if value.to_ascii_lowercase().contains("chunked") {
                        chunked = true;
                    }
                }
                "content-length" => {
                    if let Ok(length) = value.parse::<u64>() {
                        if content_length.is_none_or(|existing| existing == length) {
                            content_length = Some(length);
                        } else {
                            // Conflicting Content-Length headers: refuse the
                            // framing by disabling length trust.
                            return Self::UntilEof;
                        }
                    }
                }
                _ => {}
            }
        }
        if chunked {
            Self::Chunked
        } else if let Some(length) = content_length {
            Self::Length(length)
        } else {
            Self::UntilEof
        }
    }
}

/// One TLS/TCP read that honors the outer deadline: a per-operation stall
/// window is retried until the deadline, so a slow first token never
/// aborts a still-live 30-second response window (Round25 goal §七).
fn read_with_deadline(
    tls: &mut rustls::StreamOwned<rustls::ClientConnection, TcpStream>,
    deadline: Instant,
    chunk: &mut [u8],
) -> Result<usize, HttpsError> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(HttpsError::ResponseTimeout);
        }
        let op_window = remaining.min(READ_OP_TIMEOUT);
        let _ = tls.get_ref().set_read_timeout(Some(op_window));
        match tls.read(chunk) {
            Ok(read) => return Ok(read),
            Err(error)
                if !matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Err(HttpsError::Io(error.to_string()));
            }
            Err(_) => {}
        }
    }
}

impl LiveHttpsChannel for RustlsHttpsChannel {
    fn post_json(
        &self,
        endpoint: &LiveEndpoint,
        body: &[u8],
        bearer: &str,
        deadline: Duration,
    ) -> Result<HttpsReply, HttpsError> {
        let deadline = Instant::now() + deadline;
        // Direct resolution of the pinned host only; no proxy is consulted.
        let addresses = (endpoint.host, endpoint.port)
            .to_socket_addrs()
            .map_err(|error| HttpsError::Connect(error.to_string()))?
            .collect::<Vec<_>>();
        let mut last_connect: Option<HttpsError> = None;
        let mut stream: Option<TcpStream> = None;
        for address in addresses {
            match TcpStream::connect_timeout(&address, GRANT_CONNECT_TIMEOUT) {
                Ok(candidate) => {
                    stream = Some(candidate);
                    break;
                }
                Err(error) => last_connect = Some(HttpsError::Connect(error.to_string())),
            }
        }
        let stream = stream.ok_or_else(|| {
            last_connect.unwrap_or_else(|| HttpsError::Connect("no resolved address".to_owned()))
        })?;
        stream
            .set_read_timeout(Some(READ_OP_TIMEOUT))
            .map_err(|error| HttpsError::Io(error.to_string()))?;
        stream
            .set_write_timeout(Some(WRITE_OP_TIMEOUT))
            .map_err(|error| HttpsError::Io(error.to_string()))?;
        let mut tls = Self::build_tls_connection(endpoint, stream)?;
        let wire = Self::encode_request(endpoint, body, bearer);
        tls.write_all(&wire)
            .map_err(|error| classify_write_error(&error))?;
        tls.flush().map_err(|error| classify_write_error(&error))?;
        let (status, framing, rest) = Self::read_head(&mut tls, deadline)?;
        let body_bytes = Self::read_body(&mut tls, &framing, rest, deadline)?;
        Ok(HttpsReply {
            status,
            body: body_bytes,
        })
    }
}

fn find_head_end(head: &[u8]) -> Option<usize> {
    head.windows(4).position(|window| window == b"\r\n\r\n")
}

/// Strict status-line parse: exactly the FIRST line of the head block, a
/// literal `HTTP/1.0` or `HTTP/1.1` version, and a three-digit code.
fn parse_status(head: &[u8]) -> Result<u16, HttpsError> {
    let text =
        std::str::from_utf8(head).map_err(|_| HttpsError::Io("non-utf8 status line".to_owned()))?;
    let first_line = text.split("\r\n").next().unwrap_or("");
    let mut parts = first_line.split(' ').filter(|token| !token.is_empty());
    let version = parts
        .next()
        .ok_or_else(|| HttpsError::Io("empty status line".to_owned()))?;
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(HttpsError::Io(format!(
            "unsupported status version {version:?}"
        )));
    }
    let status_text = parts
        .next()
        .ok_or_else(|| HttpsError::Io("status line has no code".to_owned()))?;
    let status = status_text
        .parse::<u16>()
        .map_err(|_| HttpsError::Io("unparseable status code".to_owned()))?;
    if !(100..=599).contains(&status) {
        return Err(HttpsError::Io("status code out of range".to_owned()));
    }
    Ok(status)
}

/// The strict chunked-decode state (Round25 goal §七): a body is decoded
/// only when the full framing — every chunk, each closed by CRLF, and the
/// terminal `0` chunk — has arrived complete and well-formed. Anything
/// incomplete keeps waiting; anything malformed refuses the response.
enum ChunkedState {
    Complete(Vec<u8>),
    Incomplete,
    Malformed,
}

fn decode_chunked_complete(body: &[u8]) -> ChunkedState {
    let mut cursor = 0usize;
    let mut decoded = Vec::with_capacity(body.len());
    loop {
        let Some(line_end) = body[cursor..]
            .windows(2)
            .position(|window| window == b"\r\n")
            .map(|offset| cursor + offset)
        else {
            return ChunkedState::Incomplete;
        };
        let size_text = match std::str::from_utf8(&body[cursor..line_end]) {
            Ok(text) => text.trim().split(';').next().unwrap_or("").to_owned(),
            Err(_) => return ChunkedState::Malformed,
        };
        let Ok(size) = usize::from_str_radix(&size_text, 16) else {
            return ChunkedState::Malformed;
        };
        cursor = line_end + 2;
        if size == 0 {
            // Terminal chunk: the framing is complete; trailers are
            // ignored. Everything after belongs to them, so the decode
            // succeeds regardless of their presence.
            return ChunkedState::Complete(decoded);
        }
        let Some(chunk_end) = cursor.checked_add(size) else {
            return ChunkedState::Malformed;
        };
        if chunk_end > body.len() {
            return ChunkedState::Incomplete;
        }
        decoded.extend_from_slice(&body[cursor..chunk_end]);
        cursor = chunk_end;
        if body.get(cursor..cursor + 2) != Some(b"\r\n") {
            return if body.len() < cursor + 2 {
                ChunkedState::Incomplete
            } else {
                ChunkedState::Malformed
            };
        }
        cursor += 2;
    }
}

/// Classified write failure. Reads go through [`read_with_deadline`], which
/// classifies inline.
fn classify_write_error(error: &std::io::Error) -> HttpsError {
    match error.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {
            HttpsError::Write(error.to_string())
        }
        _ => HttpsError::Write(error.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Live wire protocol adapter (real OpenAI chat-completions shape)
// ---------------------------------------------------------------------------

/// Real OpenAI-style chat-completions protocol adapter for the grant
/// endpoint. Unlike the offline fixture adapter, the encoded request is the
/// production wire shape (`description`-carrying function tools,
/// `max_tokens`, `stream: false`); the decoded response is the production
/// `choices[0]` shape, verified for model-echo identity. It never fabricates
/// a completion: `encode_response` is always a refusal.
#[derive(Debug, Default, Clone, Copy)]
pub struct OpenAiChatCompletionsLiveAdapter;

/// Extracts the provider-reported usage block verbatim, when present and
/// parseable. Anything absent or partial is [`LiveUsage::Unreported`].
#[must_use]
pub fn extract_usage(raw: &Value) -> LiveUsage {
    let Some(usage) = raw.get("usage") else {
        return LiveUsage::Unreported;
    };
    let prompt = usage.get("prompt_tokens").and_then(Value::as_u64);
    let completion = usage.get("completion_tokens").and_then(Value::as_u64);
    let total = usage.get("total_tokens").and_then(Value::as_u64);
    match (prompt, completion) {
        (Some(prompt_tokens), Some(completion_tokens)) => LiveUsage::Reported {
            prompt_tokens,
            completion_tokens,
            total_tokens: total.unwrap_or(prompt_tokens + completion_tokens),
        },
        _ => LiveUsage::Unreported,
    }
}

fn required_text(value: Option<&Value>) -> Result<String, ProviderFailure> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or(ProviderFailure::IllegalResponse)
}

impl OpenAiChatCompletionsLiveAdapter {
    const FINISH: [(&'static str, ProviderFinish); 4] = [
        ("stop", ProviderFinish::Stop),
        ("tool_calls", ProviderFinish::ToolUse),
        ("length", ProviderFinish::Truncated),
        ("content_filter", ProviderFinish::Rejected),
    ];

    fn encode_live_message(message: &ProviderMessage) -> Value {
        match message {
            ProviderMessage::System { text } => json!({"role": "system", "content": text}),
            ProviderMessage::User { text } => json!({"role": "user", "content": text}),
            ProviderMessage::Assistant { text } => json!({"role": "assistant", "content": text}),
            ProviderMessage::ToolCall {
                call_id,
                tool,
                arguments,
            } => {
                // The replayed arguments go back on the wire as the JSON
                // object text the protocol expects (Round25 goal §七): the
                // canonical internal segment form is decoded into its
                // original values first, so round two replays exactly what
                // the model emitted in round one — never the internal
                // `name=value;...` encoding, and never a truncated variant.
                json!({
                    "role": "assistant",
                    "tool_calls": [{
                        "id": call_id,
                        "type": "function",
                        "function": {
                            "name": tool,
                            "arguments": crate::provider_adapter::wire_arguments_from_segments(
                                arguments,
                            ),
                        },
                    }],
                })
            }
            ProviderMessage::ToolResult { call_id, text } => {
                json!({"role": "tool", "tool_call_id": call_id, "content": text})
            }
        }
    }
}

impl ModelProtocolAdapter for OpenAiChatCompletionsLiveAdapter {
    fn name(&self) -> &'static str {
        "openai-chat-completions-live"
    }

    fn implementation_digest(&self) -> String {
        adapter_digest(&json!({
            "protocol": self.name(),
            "wire": "POST /v1/chat/completions HTTP/1.1",
            "format": "openai-chat-completions-v1",
            "max_tokens": GRANT_MAX_OUTPUT_TOKENS,
            "stream": false,
        }))
    }

    fn encode_request(&self, request: &ProviderRequest) -> Result<Value, ProviderFailure> {
        let messages: Vec<Value> = request
            .messages
            .iter()
            .map(Self::encode_live_message)
            .collect();
        let mut body = json!({
            "model": request.identity.model_id,
            "messages": messages,
            "max_tokens": GRANT_MAX_OUTPUT_TOKENS,
            "stream": false,
        });
        if !request.tools.is_empty() {
            let tools: Vec<Value> = request
                .tools
                .iter()
                .map(|tool| {
                    // The strict ToolDefinition → JSON Schema conversion
                    // (Round25 goal §七): a real object schema with per-
                    // parameter JSON types, required names and
                    // additionalProperties:false — never the internal
                    // segment schema.
                    json!({
                        "type": "function",
                        "function": {
                            "name": tool.name,
                            "description": format!("declared tool {}", tool.declaration_digest),
                            "parameters": tool.json_schema,
                        },
                    })
                })
                .collect();
            body["tools"] = Value::Array(tools);
        }
        Ok(body)
    }

    fn encode_response(
        &self,
        _completion: &crate::provider_adapter::ProviderCompletionDraft,
        _request: &ProviderRequest,
    ) -> Result<Value, ProviderFailure> {
        // The live adapter never scripts a completion.
        Err(ProviderFailure::BadRequest)
    }

    fn decode_response(
        &self,
        raw: &Value,
        request: &ProviderRequest,
    ) -> Result<ProviderResponse, ProviderFailure> {
        let object = raw.as_object().ok_or(ProviderFailure::IllegalResponse)?;
        // Identity: the provider echo must name the requested model, and its
        // absence is a refusal, never a skip (Round25 goal §七 — fail
        // closed). The echo may be provider-qualified (`cordapp/deepseek-
        // flash`): the match is the exact id or the exact last `/` segment.
        let echoed_model = object
            .get("model")
            .and_then(Value::as_str)
            .ok_or(ProviderFailure::IdentityMismatch)?;
        let echoed_tail = echoed_model.rsplit('/').next().unwrap_or(echoed_model);
        if echoed_model != request.identity.model_id && echoed_tail != request.identity.model_id {
            return Err(ProviderFailure::IdentityMismatch);
        }
        let choices = object
            .get("choices")
            .and_then(Value::as_array)
            .ok_or(ProviderFailure::IllegalResponse)?;
        // Zero choices is an illegal response; several are a multi-choice
        // refusal. Neither is ever silently narrowed.
        match choices.len() {
            1 => {}
            0 => return Err(ProviderFailure::IllegalResponse),
            _ => return Err(ProviderFailure::UnsupportedMultiTool),
        }
        let choice = &choices[0];
        let finish_token = choice
            .get("finish_reason")
            .and_then(Value::as_str)
            .ok_or(ProviderFailure::IllegalResponse)?;
        let finish = Self::FINISH
            .iter()
            .find(|(token, _)| *token == finish_token)
            .map(|(_, finish)| *finish)
            .ok_or(ProviderFailure::IllegalResponse)?;
        let message = choice
            .get("message")
            .and_then(Value::as_object)
            .ok_or(ProviderFailure::IllegalResponse)?;
        // Content: an absent or null content carries no content; an empty
        // wire string normalizes to none; a NON-STRING content is an
        // illegal response, never a silent drop (Round25 goal §七).
        let content = match message.get("content") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => (!text.is_empty()).then(|| text.clone()),
            Some(_) => return Err(ProviderFailure::IllegalResponse),
        };
        let mut tool_calls = Vec::new();
        match message.get("tool_calls") {
            None | Some(Value::Null) => {}
            Some(Value::Array(calls)) => {
                for call in calls {
                    // The wire `type` discriminator is checked, never
                    // ignored.
                    match call.get("type") {
                        None | Some(Value::Null) => {}
                        Some(Value::String(kind)) if kind == "function" => {}
                        Some(_) => return Err(ProviderFailure::IllegalToolCall),
                    }
                    let function = call
                        .get("function")
                        .and_then(Value::as_object)
                        .ok_or(ProviderFailure::IllegalToolCall)?;
                    let call_id = required_text(call.get("id"))?;
                    let tool = required_text(function.get("name"))?;
                    // The arguments text passes through FAITHFULLY: the
                    // strict typed conversion against the declared schema
                    // happens in the adapter layer's response validation,
                    // which owns the ToolDefinition. Null arguments mean an
                    // empty call; any non-string type is an illegal tool
                    // call, never silently stringified.
                    let arguments = match function.get("arguments") {
                        None | Some(Value::Null) => String::new(),
                        Some(Value::String(text)) => text.clone(),
                        Some(_) => return Err(ProviderFailure::IllegalToolCall),
                    };
                    tool_calls.push(ProviderToolCall {
                        call_id,
                        tool,
                        arguments,
                    });
                }
            }
            Some(_) => {
                // A non-array tool_calls field is an illegal response, never
                // an empty set.
                return Err(ProviderFailure::IllegalResponse);
            }
        }
        Ok(ProviderResponse {
            finish,
            content,
            output_bytes: 0,
            tool_calls,
            identity: request.identity.clone(),
        })
    }
}

// ---------------------------------------------------------------------------
// Controlled blocking local fixture (Studio visual scenario machinery)
// ---------------------------------------------------------------------------

/// Bounded latch for the Round24 controlled blocking *local* fixture. A
/// worker waiting inside the fixture wakes on release or after the bounded
/// window, so a leaked latch can never hold a worker beyond the deadline.
/// This is an offline Studio-scenario mechanism: no network, no provider.
pub struct LiveLatchGate {
    released: Mutex<bool>,
    signal: std::sync::Condvar,
}

impl std::fmt::Debug for LiveLatchGate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveLatchGate")
            .finish_non_exhaustive()
    }
}

/// Upper bound a latched exchange may wait. The scenario releases well
/// inside this window; the bound keeps a forgotten release honest.
pub const LIVE_LATCH_MAX_WAIT: Duration = Duration::from_secs(30);

impl Default for LiveLatchGate {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveLatchGate {
    /// A closed latch.
    #[must_use]
    pub fn new() -> Self {
        Self {
            released: Mutex::new(false),
            signal: std::sync::Condvar::new(),
        }
    }

    /// Releases every waiter.
    pub fn release(&self) {
        if let Ok(mut released) = self.released.lock() {
            *released = true;
            self.signal.notify_all();
        }
    }

    /// Blocks up to `timeout` or the latch bound, whichever is shorter.
    /// Returns whether the latch was released in time.
    #[must_use]
    pub fn wait(&self, timeout: Duration) -> bool {
        let started = Instant::now();
        let Ok(mut released) = self.released.lock() else {
            return false;
        };
        while !*released {
            let elapsed = started.elapsed();
            if elapsed >= timeout.min(LIVE_LATCH_MAX_WAIT) {
                return false;
            }
            let slice = timeout
                .min(LIVE_LATCH_MAX_WAIT)
                .saturating_sub(elapsed)
                .min(Duration::from_millis(20));
            let Ok((guard, _)) = self.signal.wait_timeout(released, slice) else {
                return false;
            };
            released = guard;
        }
        true
    }
}

/// An offline scripted transport whose first wire exchange waits on a
/// [`LiveLatchGate`] before producing its scripted turn. This is the
/// Studio visual scenario's "controlled blocking local transport": real
/// worker execution, genuinely mid-flight, fully offline. Its declared
/// implementation pin names the latch, so registration can never silently
/// stand for an unlatched scripted transport.
pub struct LatchedScriptedTransport {
    inner: crate::provider_adapter::ScriptedProtocolTransport,
    gate: Arc<LiveLatchGate>,
    exchanges: AtomicU64,
    pin: String,
}

impl std::fmt::Debug for LatchedScriptedTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LatchedScriptedTransport")
            .field("identity", &self.inner.identity())
            .finish_non_exhaustive()
    }
}

impl LatchedScriptedTransport {
    /// Wraps one offline scripted transport behind the latch.
    #[must_use]
    pub fn new(
        inner: crate::provider_adapter::ScriptedProtocolTransport,
        gate: Arc<LiveLatchGate>,
    ) -> Self {
        let pin = format!("latched-scripted-fixture:{}", inner.script_digest());
        Self {
            inner,
            gate,
            exchanges: AtomicU64::new(0),
            pin,
        }
    }

    /// The gate. The scenario releases it when it chooses.
    #[must_use]
    pub fn gate(&self) -> &Arc<LiveLatchGate> {
        &self.gate
    }

    /// Wire exchanges attempted so far.
    #[must_use]
    pub fn exchanges(&self) -> u64 {
        self.exchanges.load(Ordering::SeqCst)
    }
}

impl ProviderTransport for LatchedScriptedTransport {
    fn identity(&self) -> &ProviderIdentity {
        self.inner.identity()
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        self.inner.capabilities()
    }

    fn implementation(&self) -> &str {
        &self.pin
    }

    fn protocol_name(&self) -> Option<&str> {
        self.inner.protocol_name()
    }

    fn execute(&self, request: &ProviderRequest) -> Result<ProviderResponse, ProviderFailure> {
        let exchange = self.exchanges.fetch_add(1, Ordering::SeqCst);
        if exchange == 0 && !self.gate.wait(LIVE_LATCH_MAX_WAIT) {
            // The bounded window elapsed: an honest local timeout, claimed
            // as nothing about anything remote.
            return Err(ProviderFailure::Timeout);
        }
        self.inner.execute(request)
    }
}

// ---------------------------------------------------------------------------
// Live transport
// ---------------------------------------------------------------------------

/// The controlled live provider transport. One grant, one endpoint, one
/// model, one protocol; every execute is one budgeted wire attempt through
/// the [`LiveHttpsChannel`]. Construction requires BOTH the Round24 grant
/// document and a valid Round25 [`LiveProviderGrant`] binding of the
/// Owner-designated authorization file, and every execute refuses without a
/// resolvable credential — there is no fixture fallback anywhere. The
/// credential material is bound in-process from the authorization file and
/// never leaves the execute boundary.
pub struct LiveHttpsProviderTransport {
    identity: ProviderIdentity,
    capabilities: ProviderCapabilities,
    protocol: Arc<dyn ModelProtocolAdapter>,
    grant: Arc<LiveProviderGrant>,
    ledger: Arc<LiveRequestLedger>,
    channel: Arc<dyn LiveHttpsChannel>,
    credential: Arc<dyn Fn() -> Option<String> + Send + Sync>,
}

impl std::fmt::Debug for LiveHttpsProviderTransport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveHttpsProviderTransport")
            .field("identity", &self.identity)
            .field("grant", &self.grant)
            .field("ledger_cap", &self.ledger.cap())
            .finish_non_exhaustive()
    }
}

impl LiveHttpsProviderTransport {
    /// Builds the transport for the grant identity. Refused when the grant
    /// document is absent, when the Owner authorization binding is absent
    /// or invalid, or when the binding's endpoint/model does not equal the
    /// pinned identity.
    ///
    /// # Errors
    /// [`CompositionError`] with a stable `live_grant_*` code.
    pub fn new(ledger: Arc<LiveRequestLedger>) -> Result<Self, CompositionError> {
        if !grant_document_present() {
            return Err(CompositionError::new(
                "live_grant_absent",
                format!("{GRANT_FILE} is required to construct the live transport"),
            ));
        }
        let grant = Arc::new(LiveProviderGrant::open(GRANT_SOURCE_FILE)?);
        // The binding's validated endpoint and model must be the pinned
        // identity — the transport cannot be steered to another target by
        // any configuration, and the verified Round24 model mapping is
        // never re-discovered.
        let (host, port, path) = grant.bound_endpoint();
        if host != GRANT_HOST || port != GRANT_PORT || path != GRANT_PATH {
            return Err(CompositionError::new(
                "live_grant_endpoint_mismatch",
                format!(
                    "the authorization binding endpoint {host}:{port}{path} is not the pinned \
                     {GRANT_HOST}:{GRANT_PORT}{GRANT_PATH}"
                ),
            ));
        }
        if grant.wire_model_id() != GRANT_MODEL_ID {
            return Err(CompositionError::new(
                "live_grant_model_unknown",
                format!(
                    "the authorization binding resolves to model {:?}, not {GRANT_MODEL_ID}",
                    grant.wire_model_id()
                ),
            ));
        }
        let credential_grant = Arc::clone(&grant);
        let credential: Arc<dyn Fn() -> Option<String> + Send + Sync> = Arc::new(move || {
            let material = credential_grant.credential_material();
            (!material.is_empty()).then(|| material.to_owned())
        });
        // Round39 P0: the PROCESS-GLOBAL production ledger requires a REAL
        // persistent approved root before construction — the durable
        // projection is the authority that wire consumption can never be
        // refreshed by a restart, a reinstall into the same root, or a
        // session switch. Independent ledgers constructed by offline tests
        // attach their own admitted sandbox root explicitly (or run without
        // durable authority, in which case the in-process ceiling is the
        // only budget and no durable claim is made).
        if !ledger.durable_attached() && std::sync::Arc::ptr_eq(&ledger, &Self::global_ledger_ref())
        {
            let root = crate::durable_takeover::active_host_root_path()
                .map_err(|error| {
                    CompositionError::new(
                        "live_durable_authority_absent",
                        format!(
                            "live execution requires an admitted persistent approved root: {error}"
                        ),
                    )
                })?
                .0;
            ledger
                .attach_durable_projection(&root, "round39-live-persistent")
                .map_err(|detail| CompositionError::new("live_durable_authority_absent", detail))?;
        }
        Ok(Self {
            identity: ProviderIdentity {
                provider_id: GRANT_PROVIDER_ID.to_owned(),
                model_id: GRANT_MODEL_ID.to_owned(),
                model_version: GRANT_MODEL_VERSION.to_owned(),
                transport: "live-https".to_owned(),
            },
            // The transport's own validated response ceiling is the grant's
            // 16 KiB admission bound, not the raw 64 KiB channel read cap:
            // an unset config ceiling can never quietly widen to the raw
            // cap (Round25 goal §七).
            capabilities: ProviderCapabilities {
                max_request_bytes: GRANT_MAX_REQUEST_BYTES,
                max_response_bytes: GRANT_MAX_VALIDATED_RESPONSE_BYTES,
                timeout_supported: true,
                cancel_supported: false,
                structured_tool_calls: true,
                streaming: false,
                external_network: true,
            },
            protocol: Arc::new(OpenAiChatCompletionsLiveAdapter),
            grant,
            ledger,
            channel: Arc::new(RustlsHttpsChannel),
            credential,
        })
    }

    /// The process-global ledger reference (for identity comparison).
    fn global_ledger_ref() -> Arc<LiveRequestLedger> {
        LiveRequestLedger::global()
    }

    /// The validated authorization binding this transport executes under.
    #[must_use]
    pub fn grant(&self) -> &Arc<LiveProviderGrant> {
        &self.grant
    }

    /// Substitutes the network seam. Crate-internal: the negative matrix
    /// runs deterministic scripted channels with no network; the production
    /// construction path never swaps the channel, so the seam is dead code
    /// outside `cfg(test)`.
    #[must_use]
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn with_channel(mut self, channel: Arc<dyn LiveHttpsChannel>) -> Self {
        self.channel = channel;
        self
    }

    /// Substitutes the credential resolver. Diagnostic/test seam only: the
    /// production resolver reads the Owner authorization binding captured
    /// at construction inside the execute boundary and nothing else. The
    /// offline fail-closed proofs and the negative matrix substitute
    /// deterministic resolvers here so machine state can never turn an
    /// offline test into a wire request.
    #[must_use]
    pub fn with_credential_resolver(
        mut self,
        credential: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    ) -> Self {
        self.credential = credential;
        self
    }

    /// The shared ledger.
    #[must_use]
    pub fn ledger(&self) -> &Arc<LiveRequestLedger> {
        &self.ledger
    }

    /// The grant-pinned endpoint of this transport.
    #[must_use]
    pub fn endpoint(&self) -> LiveEndpoint {
        LiveEndpoint::grant()
    }
}

impl ProviderTransport for LiveHttpsProviderTransport {
    fn identity(&self) -> &ProviderIdentity {
        &self.identity
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        &self.capabilities
    }

    fn implementation(&self) -> &str {
        LIVE_IMPLEMENTATION_PIN
    }

    fn protocol_name(&self) -> Option<&str> {
        Some(self.protocol.name())
    }

    fn cancel(&self, call_id: &str) -> ProviderCancelDisposition {
        let _ = call_id;
        // The transport holds no per-call state after execute returns; a
        // still-executing call can only be reported Unknown — the remote
        // side is never assumed stopped.
        ProviderCancelDisposition::Unknown
    }

    fn execute(&self, request: &ProviderRequest) -> Result<ProviderResponse, ProviderFailure> {
        if request.identity != self.identity {
            return Err(ProviderFailure::BadRequest);
        }
        if !request.message_order_errors().is_empty() {
            return Err(ProviderFailure::BadRequest);
        }
        if request.request_bytes() > self.capabilities.max_request_bytes {
            return Err(ProviderFailure::OverLimit { field: "request" });
        }
        // Credential boundary: the handle must name the grant source, and the
        // material resolves only here, from the Owner authorization binding
        // captured at construction.
        if !request.credential.is_present()
            || request.credential.material() != GRANT_CREDENTIAL_HANDLE
        {
            return Err(ProviderFailure::Unauthorized);
        }
        let Some(bearer) = (self.credential)() else {
            return Err(ProviderFailure::Unauthorized);
        };
        if bearer.is_empty() {
            return Err(ProviderFailure::Unauthorized);
        }
        if bearer
            .chars()
            .any(|ch| ch.is_control() || ch == '\r' || ch == '\n')
        {
            // A control character in the bearer could inject header lines;
            // refuse before any byte is encoded.
            return Err(ProviderFailure::Unauthorized);
        }
        // Wire encoding through the live protocol adapter.
        let wire_value = self.protocol.encode_request(request)?;
        let wire = serde_json::to_vec(&wire_value).map_err(|_| ProviderFailure::BadRequest)?;
        if wire.len() > self.capabilities.max_request_bytes {
            return Err(ProviderFailure::OverLimit { field: "request" });
        }
        // Pre-flight budget reservation: before any wire byte. The quota
        // slot is occupied HERE (Round25 goal §六) — never only after a
        // response comes back.
        let reservation = self.ledger.reserve(wire.len())?;
        // About to write: the slot is spent whether or not the request
        // completes.
        if self.ledger.mark_sending(&reservation).is_err() {
            let _ = self.ledger.settle(
                &reservation,
                LiveUsage::Unreported,
                "ledger_state_error",
                None,
                None,
                wire.len(),
            );
            return Err(ProviderFailure::Unknown);
        }
        // One configured window, tightened only: min(grant, config). A
        // configured window of zero is a refused configuration, not an
        // instant timeout.
        let window = match request.params.timeout_ms {
            Some(0) => return Err(ProviderFailure::BadRequest),
            Some(config_ms) => GRANT_RESPONSE_DEADLINE.min(Duration::from_millis(config_ms)),
            None => GRANT_RESPONSE_DEADLINE,
        };
        let endpoint = LiveEndpoint::grant();
        let outcome_class;
        match self.channel.post_json(&endpoint, &wire, &bearer, window) {
            Ok(reply) => {
                if self.ledger.mark_sent(&reservation).is_err() {
                    let _ = self.ledger.settle(
                        &reservation,
                        LiveUsage::Unreported,
                        "ledger_state_error",
                        Some(reply.body.len()),
                        None,
                        wire.len(),
                    );
                    return Err(ProviderFailure::Unknown);
                }
                let parsed = serde_json::from_slice::<Value>(&reply.body);
                let usage = parsed.as_ref().map_or(LiveUsage::Unreported, extract_usage);
                // HTTP status first: a non-200 reply is an HTTP fact and is
                // never decoded as model output. Every class still settles
                // exactly once.
                if reply.status != 200 {
                    let (failure, outcome) = match reply.status {
                        300..=399 => (
                            ProviderFailure::IllegalResponse,
                            format!("redirect_refused_{}", reply.status),
                        ),
                        401 | 403 => (
                            ProviderFailure::Unauthorized,
                            format!("http_rejected_{}", reply.status),
                        ),
                        404 | 429 | 500..=599 => (
                            ProviderFailure::Unavailable,
                            format!("http_unavailable_{}", reply.status),
                        ),
                        _ => (
                            ProviderFailure::BadRequest,
                            format!("http_rejected_{}", reply.status),
                        ),
                    };
                    let _ = self.ledger.settle(
                        &reservation,
                        usage,
                        &outcome,
                        Some(reply.body.len()),
                        None,
                        wire.len(),
                    );
                    return Err(failure);
                }
                match parsed
                    .map_err(|_| ProviderFailure::IllegalResponse)
                    .and_then(|raw| self.protocol.decode_response(&raw, request))
                {
                    Ok(mut response) => {
                        response.output_bytes = response.actual_output_bytes();
                        if response.output_bytes > self.capabilities.max_response_bytes {
                            outcome_class = "response_too_large".to_owned();
                            let _ = self.ledger.settle(
                                &reservation,
                                usage,
                                &outcome_class,
                                Some(reply.body.len()),
                                None,
                                wire.len(),
                            );
                            return Err(ProviderFailure::OverLimit { field: "response" });
                        }
                        outcome_class = format!("http_200:{}", response.finish.as_str());
                        let _ = self.ledger.settle(
                            &reservation,
                            usage,
                            &outcome_class,
                            Some(reply.body.len()),
                            Some(response.finish.as_str()),
                            wire.len(),
                        );
                        Ok(response)
                    }
                    Err(failure) => {
                        outcome_class = format!("decode_failure:{}", failure.code());
                        let _ = self.ledger.settle(
                            &reservation,
                            usage,
                            &outcome_class,
                            Some(reply.body.len()),
                            None,
                            wire.len(),
                        );
                        Err(failure)
                    }
                }
            }
            Err(error) => {
                outcome_class = error.class();
                // Provable non-execution (refused before any wire byte) is
                // marked NotSent, settles at zero and does not count against
                // the executed ceiling; every other failure may have reached
                // the provider, so it is marked Sent exactly once, counts
                // conservatively and keeps the full reserve share. No
                // attempt ever auto-retries.
                let (failure, usage) = match &error {
                    HttpsError::Connect(_) | HttpsError::Tls(_) => {
                        (ProviderFailure::Unavailable, LiveUsage::NotSent)
                    }
                    HttpsError::Write(_) | HttpsError::ResponseTimeout => {
                        (ProviderFailure::Timeout, LiveUsage::Unreported)
                    }
                    HttpsError::Io(_) => (ProviderFailure::Unknown, LiveUsage::Unreported),
                    HttpsError::ResponseTooLarge => (
                        ProviderFailure::OverLimit { field: "response" },
                        LiveUsage::Unreported,
                    ),
                    HttpsError::RedirectRefused(_) => {
                        (ProviderFailure::IllegalResponse, LiveUsage::Unreported)
                    }
                };
                let marked = if matches!(error, HttpsError::Connect(_) | HttpsError::Tls(_)) {
                    self.ledger.mark_not_sent(&reservation)
                } else {
                    self.ledger.mark_sent(&reservation)
                };
                if marked.is_err() {
                    // Lifecycle inconsistency is a ledger fault, not a wire
                    // fact; settle it closed and report Unknown.
                    let _ = self.ledger.settle(
                        &reservation,
                        LiveUsage::Unreported,
                        "ledger_state_error",
                        None,
                        None,
                        wire.len(),
                    );
                    return Err(ProviderFailure::Unknown);
                }
                let _ =
                    self.ledger
                        .settle(&reservation, usage, &outcome_class, None, None, wire.len());
                Err(failure)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Grant admission pre-flight
// ---------------------------------------------------------------------------

/// Admits a provider model configuration onto the live grant before
/// [`crate::agent::AgentRuntime::bind_provider_model`]. The Round25 binding
/// (goal §五) is validated for real: the Owner authorization file must open
/// into a valid [`LiveProviderGrant`] — a bare file-existence check never
/// admits anything. The contract's side-effect prohibition is structural
/// here: any declared tool that is not `pure` is refused, so a model-driven
/// external side effect is impossible in this experiment, not merely
/// discouraged.
///
/// # Errors
/// [`CompositionError`] with codes `live_grant_absent`, `live_grant_*`
/// binding refusals, `live_credential_handle_invalid`,
/// `live_response_ceiling_invalid`, `live_timeout_invalid` or
/// `live_side_effect_tool_refused`.
pub fn admit_live_provider_config(
    config: &crate::provider_adapter::ProviderModelConfig,
) -> Result<(), CompositionError> {
    if !grant_document_present() {
        return Err(CompositionError::new(
            "live_grant_absent",
            format!("{GRANT_FILE} is required before live admission"),
        ));
    }
    // The real authorization validation: strict parse of the Owner file,
    // endpoint/model/decision/credential checks — not a file-existence
    // probe.
    LiveProviderGrant::open(GRANT_SOURCE_FILE)?;
    if !config.credential.is_present() || config.credential.material() != GRANT_CREDENTIAL_HANDLE {
        return Err(CompositionError::new(
            "live_credential_handle_invalid",
            format!(
                "the live grant requires the exact credential handle {GRANT_CREDENTIAL_HANDLE}"
            ),
        ));
    }
    if let Some(ceiling) = config.max_response_bytes {
        if ceiling == 0 || ceiling > GRANT_MAX_VALIDATED_RESPONSE_BYTES {
            return Err(CompositionError::new(
                "live_response_ceiling_invalid",
                format!(
                    "live response ceiling must be within 1..={GRANT_MAX_VALIDATED_RESPONSE_BYTES}"
                ),
            ));
        }
    }
    if let Some(timeout_ms) = config.timeout_ms {
        if timeout_ms == 0
            || timeout_ms > u64::try_from(GRANT_RESPONSE_DEADLINE.as_millis()).unwrap_or(u64::MAX)
        {
            return Err(CompositionError::new(
                "live_timeout_invalid",
                "the configured window may tighten, never widen, the grant deadline",
            ));
        }
    }
    for tool in &config.tools {
        if tool.definition.side_effect.as_str() != "pure" {
            return Err(CompositionError::new(
                "live_side_effect_tool_refused",
                format!(
                    "tool {} is not pure; the live grant binds pure tools only",
                    tool.name()
                ),
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests;
