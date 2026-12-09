//! The reference plan input: an explicit, reference/test-only adapter over
//! an already-statically-validated Canonical Semantic IR document plus a
//! frozen type schema universe and an explicit reference profile.
//!
//! This is **not** a published ExecutablePlan and it does not bypass the P3
//! publish gate: [`af_compiler`]'s `PlanCore::publishable()` stays closed,
//! and this input exists only so the reference interpreter can step over IR
//! that has already passed the authoritative static checks (SPEC task §3,
//! §4). The constructor re-runs `SemanticIrDocument::check` fail-closed, so
//! an unchecked document cannot even enter the interpreter.

use crate::state::{ComputationOccurrence, ReducerError};
use af_ir::{ComputationBody, ComputationDef, SemanticIrDocument, SemanticVersionRef};
use af_semantic::{SchemaEntry, SemanticTypeId, TypeSchemaRef, TypeSchemaUniverse};

/// The explicit reference profile. `semantics_version` must be an exact
/// pinned SpecificationId (fail closed otherwise); `max_task_attempts` is a
/// **reference-internal** stand-in for the not-yet-frozen AttemptEnvelope
/// retry policy — it is not a plan field and not a wire ABI.
#[derive(Debug, Clone)]
pub struct ReferenceProfile {
    pub semantics_version: String,
    pub max_task_attempts: u32,
}

/// The plan the reference interpreter steps over.
#[derive(Debug)]
pub struct ReferencePlanInput<'d, 'u> {
    pub document: &'d SemanticIrDocument,
    pub universe: &'u TypeSchemaUniverse,
    pub profile: ReferenceProfile,
}

impl<'d, 'u> ReferencePlanInput<'d, 'u> {
    /// Builds the plan input after fail-closed validation.
    ///
    /// # Errors
    /// [`ReducerError::FailClosed`] when the document fails its static
    /// checks, the semantics version is not an exact pin, the attempt
    /// budget is zero, or the document has no valid root.
    pub fn new(
        document: &'d SemanticIrDocument,
        universe: &'u TypeSchemaUniverse,
        profile: ReferenceProfile,
    ) -> Result<Self, ReducerError> {
        document
            .check(universe)
            .map_err(|error| ReducerError::FailClosed(format!("plan IR rejected: {error}")))?;
        if profile.semantics_version.is_empty()
            || af_idl::SpecificationId::parse(&profile.semantics_version).is_err()
        {
            return Err(ReducerError::FailClosed(format!(
                "semantics version {:?} is not an exact pinned SpecificationId",
                profile.semantics_version
            )));
        }
        if profile.max_task_attempts == 0 {
            return Err(ReducerError::FailClosed(
                "reference attempt budget must be positive".into(),
            ));
        }
        Ok(Self {
            document,
            universe,
            profile,
        })
    }

    /// One plan computation by id.
    #[must_use]
    pub fn computation(&self, id: af_ir::ComputationId) -> Option<&ComputationDef> {
        self.document
            .computations
            .iter()
            .find(|computation| computation.id == id)
    }

    /// The body of one plan computation.
    ///
    /// # Errors
    /// [`ReducerError::UnresolvedPlanReference`] when the id is unknown.
    pub fn body(&self, id: af_ir::ComputationId) -> Result<&ComputationBody, ReducerError> {
        self.computation(id)
            .map(|computation| &computation.body)
            .ok_or_else(|| {
                ReducerError::UnresolvedPlanReference(format!("computation {}", id.raw()))
            })
    }

    /// Resolves a pinned schema reference against the exact universe
    /// (digest-verified; no `latest`, no ambient registry).
    ///
    /// # Errors
    /// [`ReducerError::UnresolvedPlanReference`] on unknown or mismatched
    /// schema pins.
    pub fn resolve_schema(&self, reference: &TypeSchemaRef) -> Result<&SchemaEntry, ReducerError> {
        self.universe.resolve(reference).map_err(|error| {
            ReducerError::UnresolvedPlanReference(format!("schema pin rejected: {error}"))
        })
    }

    /// Maps a record field number to its declared name through the type
    /// table and the pinned schema universe.
    ///
    /// # Errors
    /// [`ReducerError::UnresolvedPlanReference`] when the type is not a
    /// pinned record schema or the field number is undeclared.
    pub fn record_field_name(
        &self,
        occurrence: &ComputationOccurrence,
        expression: af_semantic::ExpressionId,
        field_no: u32,
    ) -> Result<String, ReducerError> {
        let _ = occurrence;
        let result_type = self
            .document
            .expressions
            .iter()
            .find(|def| def.id == expression)
            .map(|def| def.result_type_id)
            .ok_or_else(|| {
                ReducerError::UnresolvedPlanReference(format!("expression {}", expression.raw()))
            })?;
        let schema_ref = self.schema_ref_of(result_type)?;
        let entry = self.resolve_schema(&schema_ref)?;
        let af_idl::CanonicalBody::Record(fields) = &entry.body else {
            return Err(ReducerError::UnresolvedPlanReference(format!(
                "field_get over non-record type {}",
                entry.identity()
            )));
        };
        fields
            .iter()
            .find(|field| field.no == field_no)
            .map(|field| field.name.clone())
            .ok_or_else(|| {
                ReducerError::UnresolvedPlanReference(format!(
                    "field {field_no} is not declared by {}",
                    entry.identity()
                ))
            })
    }

    fn schema_ref_of(&self, type_id: SemanticTypeId) -> Result<TypeSchemaRef, ReducerError> {
        let node = self
            .document
            .types
            .iter()
            .find(|node| node.id == type_id)
            .ok_or_else(|| {
                ReducerError::UnresolvedPlanReference(format!("type {}", type_id.raw()))
            })?;
        match &node.body {
            af_semantic::SemanticTypeNodeBody::Schema(reference) => Ok(reference.clone()),
            _ => Err(ReducerError::UnresolvedPlanReference(format!(
                "type {} is not a pinned schema node",
                type_id.raw(),
            ))),
        }
    }

    /// The document's declared semantic refs (exact pins only).
    #[must_use]
    pub fn semantic_refs(&self) -> &[SemanticVersionRef] {
        &self.document.semantic_refs
    }
}
