//! The reference expression evaluator over the closed 15-variant Phase 3A
//! expression AST and `af_core::Value`.
//!
//! The expression language is already pure, bounded, deterministic and
//! side-effect free by construction (closed AST, `af-semantic`); this module
//! adds the reference *evaluation* semantics for the control decisions that
//! need values (SELECT selector, WHILE guard, FOREACH source, AWAIT
//! correlation, RETRY/TIMEOUT durations, carry evolution). There is no host
//! closure, no clock, no environment access — the evaluator is a total
//! function over explicit inputs and fails closed on type errors.

use crate::state::{ComputationOccurrence, ReducerError, ReferenceSemanticState};
use af_core::Value;
use af_ir::ComputationBody;
use af_semantic::{ExpressionBody, ExpressionId, PrimitiveConstant};

/// Evaluates one expression in one occurrence's visibility context.
///
/// # Errors
/// [`ReducerError::Evaluation`] on type errors, unbound slots or schema
/// resolution failures; [`ReducerError::UnresolvedPlanReference`] when the
/// expression id is not in the plan's expression table.
pub fn evaluate(
    plan: &crate::plan::ReferencePlanInput,
    state: &ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    expression: ExpressionId,
) -> Result<Value, ReducerError> {
    let body = plan
        .document
        .expressions
        .iter()
        .find(|def| def.id == expression)
        .map(|def| &def.body)
        .ok_or_else(|| {
            ReducerError::UnresolvedPlanReference(format!(
                "expression {} is not in the plan table",
                expression.raw()
            ))
        })?;
    evaluate_body(plan, state, occurrence, expression, body)
}

fn evaluate_body(
    plan: &crate::plan::ReferencePlanInput,
    state: &ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    expression: ExpressionId,
    body: &ExpressionBody,
) -> Result<Value, ReducerError> {
    match body {
        ExpressionBody::Constant(constant) => Ok(constant_value(constant)),
        ExpressionBody::ValueSlot(slot) => {
            state.lookup_value(occurrence, slot.raw()).ok_or_else(|| {
                ReducerError::Evaluation(format!(
                    "value slot {} is not bound in the visibility context of {}",
                    slot.raw(),
                    occurrence.key()
                ))
            })
        }
        ExpressionBody::RecordConstruct { schema, fields } => {
            let entry = plan.resolve_schema(schema)?;
            let af_idl::CanonicalBody::Record(record_fields) = &entry.body else {
                return Err(ReducerError::Evaluation(format!(
                    "record construction over non-record schema {}",
                    entry.identity()
                )));
            };
            let mut built = Vec::new();
            for field in record_fields {
                let Some(field_expr) = fields.iter().find(|declared| declared.field_no == field.no)
                else {
                    return Err(ReducerError::Evaluation(format!(
                        "record field {}.{} is not constructed",
                        entry.identity(),
                        field.name
                    )));
                };
                let value = evaluate(plan, state, occurrence, field_expr.expr_id)?;
                built.push((field.name.clone(), value));
            }
            Ok(Value::Map(built))
        }
        ExpressionBody::VariantConstruct {
            schema,
            case_no,
            payload_expr,
        } => {
            let entry = plan.resolve_schema(schema)?;
            let af_idl::CanonicalBody::Variant(cases) = &entry.body else {
                return Err(ReducerError::Evaluation(format!(
                    "variant construction over non-variant schema {}",
                    entry.identity()
                )));
            };
            let Some(case) = cases.iter().find(|case| case.no == *case_no) else {
                return Err(ReducerError::Evaluation(format!(
                    "variant case {case_no} is not declared by {}",
                    entry.identity()
                )));
            };
            let payload = evaluate(plan, state, occurrence, *payload_expr)?;
            Ok(Value::Variant {
                case: case.name.clone(),
                value: Box::new(payload),
            })
        }
        ExpressionBody::EnumValue { schema, value_no } => {
            let entry = plan.resolve_schema(schema)?;
            let af_idl::CanonicalBody::Enum(values) = &entry.body else {
                return Err(ReducerError::Evaluation(format!(
                    "enum value over non-enum schema {}",
                    entry.identity()
                )));
            };
            let Some(value) = values.iter().find(|value| value.no == *value_no) else {
                return Err(ReducerError::Evaluation(format!(
                    "enum value {value_no} is not declared by {}",
                    entry.identity()
                )));
            };
            Ok(Value::Enum(value.name.clone()))
        }
        ExpressionBody::ListConstruct { elements, .. } => {
            let mut built = Vec::new();
            for element in elements {
                built.push(evaluate(plan, state, occurrence, *element)?);
            }
            Ok(Value::List(built))
        }
        ExpressionBody::MapConstruct { entries, .. } => {
            let mut built = Vec::new();
            for entry in entries {
                built.push((
                    entry.key.clone(),
                    evaluate(plan, state, occurrence, entry.value_expr)?,
                ));
            }
            Ok(Value::Map(built))
        }
        ExpressionBody::OptionNone { .. } => Ok(Value::Option(None)),
        ExpressionBody::OptionSome { payload_expr } => {
            let payload = evaluate(plan, state, occurrence, *payload_expr)?;
            Ok(Value::Option(Some(Box::new(payload))))
        }
        ExpressionBody::FieldGet { record, field_no } => {
            let base = evaluate(plan, state, occurrence, *record)?;
            // Field projection by number resolves field_no → name through
            // the expression's declared record schema (the plan input). The
            // durable record value ABI itself is not materialized; this is
            // reference-level projection over reference-built records.
            let name = plan.record_field_name(occurrence, expression, *field_no)?;
            match base {
                Value::Map(entries) => entries
                    .into_iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value)
                    .ok_or_else(|| {
                        ReducerError::Evaluation(format!(
                            "field {field_no} ({name}) is absent from the record value"
                        ))
                    }),
                other => Err(ReducerError::Evaluation(format!(
                    "field_get over non-record value of type {}",
                    other.type_tag()
                ))),
            }
        }
        ExpressionBody::Equals { left, right } => {
            let left = evaluate(plan, state, occurrence, *left)?;
            let right = evaluate(plan, state, occurrence, *right)?;
            Ok(Value::Bool(left == right))
        }
        ExpressionBody::Not { operand } => match evaluate(plan, state, occurrence, *operand)? {
            Value::Bool(value) => Ok(Value::Bool(!value)),
            other => Err(ReducerError::Evaluation(format!(
                "not over non-bool {}",
                other.type_tag()
            ))),
        },
        ExpressionBody::And { left, right } => Ok(Value::Bool(
            bool_of(plan, state, occurrence, *left)? && bool_of(plan, state, occurrence, *right)?,
        )),
        ExpressionBody::Or { left, right } => Ok(Value::Bool(
            bool_of(plan, state, occurrence, *left)? || bool_of(plan, state, occurrence, *right)?,
        )),
        ExpressionBody::IfThenElse {
            condition,
            then_expr,
            else_expr,
        } => {
            if bool_of(plan, state, occurrence, *condition)? {
                evaluate(plan, state, occurrence, *then_expr)
            } else {
                evaluate(plan, state, occurrence, *else_expr)
            }
        }
    }
}

fn bool_of(
    plan: &crate::plan::ReferencePlanInput,
    state: &ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    expression: ExpressionId,
) -> Result<bool, ReducerError> {
    match evaluate(plan, state, occurrence, expression)? {
        Value::Bool(value) => Ok(value),
        other => Err(ReducerError::Evaluation(format!(
            "expected bool, found {}",
            other.type_tag()
        ))),
    }
}

#[must_use]
pub fn constant_value(constant: &PrimitiveConstant) -> Value {
    match constant {
        PrimitiveConstant::Unit => Value::Unit,
        PrimitiveConstant::Null => Value::Null,
        PrimitiveConstant::Bool(value) => Value::Bool(*value),
        PrimitiveConstant::Int64(value) => Value::Int64(*value),
        PrimitiveConstant::Decimal(value) => Value::Decimal(value.clone()),
        // Bytes constants carry canonical base64url text; the reference
        // value model keeps them as the same string octets.
        PrimitiveConstant::String(value) | PrimitiveConstant::Bytes(value) => {
            Value::String(value.clone())
        }
        PrimitiveConstant::Timestamp(value) => Value::Timestamp(*value),
        PrimitiveConstant::Duration(value) => Value::Duration(*value),
    }
}

/// Evaluates a plan expression that must be an int64 (SELECT selector).
///
/// # Errors
/// [`ReducerError::Evaluation`] when the value is not an int64.
pub fn evaluate_int64(
    plan: &crate::plan::ReferencePlanInput,
    state: &ReferenceSemanticState,
    occurrence: &ComputationOccurrence,
    expression: ExpressionId,
) -> Result<i64, ReducerError> {
    match evaluate(plan, state, occurrence, expression)? {
        Value::Int64(value) => Ok(value),
        other => Err(ReducerError::Evaluation(format!(
            "expected int64 selector, found {}",
            other.type_tag()
        ))),
    }
}

/// The opcode a plan computation executes (used by diagnostics).
#[must_use]
pub fn opcode_of(body: &ComputationBody) -> &'static str {
    body.case_name()
}
