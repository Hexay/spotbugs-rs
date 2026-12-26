//! Ports of the `TrainingDetector` classes. They report no bugs but write databases to the
//! directory given with `-train`.

use super::context::{ClassContext, Shared, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC};
use super::method_context::MethodContext;
use super::null_facts::find_dereferences;
use crate::analysis::{write_properties, MemberId, StoredTypes};
use crate::bugs::BugReporter;
use crate::cfg::Operand;
use crate::classfile::descriptor::{argument_types, size_of};
use crate::classfile::instructions::op;
use crate::classfile::reader;
use crate::dataflow::{find_field, Result};

pub const STORED_TYPES_FILE: &str = "fieldStoreTypes.db";
pub const DEREFERENCED_FILE: &str = "unconditionalDeref.db";
pub const NONNULL_RETURNS_FILE: &str = "nonnullReturn.db";

/// `TrainUnconditionalDerefParams`
pub fn note_dereferences(_: &mut (), class: &ClassContext, _: &mut BugReporter) -> reader::Result<()> {
    find_dereferences(class).map(drop)
}

pub fn store_dereferences(_: (), shared: &mut Shared) {
    let known = shared.nullness.dereferenced.borrow();
    let bits = known.iter().map(|(method, bits)| (method.clone(), (*bits as i32).to_string()));
    store(shared, DEREFERENCED_FILE, &write_properties(bits, &shared.classes));
    let known = shared.nullness.nonnull_returns.borrow();
    let nonnull = known.iter().map(|(method, nonnull)| (method.clone(), nonnull.to_string()));
    store(shared, NONNULL_RETURNS_FILE, &write_properties(nonnull, &shared.classes));
}

/// `TrainFieldStoreTypes`
pub fn note_stored_types(
    types: &mut StoredTypes,
    class: &ClassContext,
    _: &mut BugReporter,
) -> reader::Result<()> {
    for method in class.methods_with_code() {
        // TODO: log errors other than skipped methods.
        let _ = note_stores(types, &method);
    }
    Ok(())
}

/// Leaves out fields to which other programs may store as well.
fn note_stores(types: &mut StoredTypes, method: &MethodContext) -> Result<()> {
    let analyses = method.analyses()?;
    let frames = analyses.types()?;
    for at in analyses.cfg.locations() {
        let instruction = analyses.cfg.code.instruction(at.handle);
        let (op::PUTFIELD | op::PUTSTATIC, Operand::Member { member, .. }) =
            (instruction.opcode, &instruction.operand)
        else {
            continue;
        };
        if !member.descriptor.starts_with(['L', '[']) {
            continue;
        }
        let field = find_field(member, analyses.knowledge());
        let field = field.filter(|field| field.access & (ACC_PUBLIC | ACC_PROTECTED) == 0);
        let Some(field) = field else { continue };
        let frame = frames.at(at)?;
        if frame.is_valid() && frame.peek()?.kind.is_reference() {
            types.add(&field.id, frame.peek()?.kind.descriptor());
        }
    }
    Ok(())
}

pub fn store_stored_types(types: StoredTypes, shared: &mut Shared) {
    store(shared, STORED_TYPES_FILE, &types.write(&shared.classes));
}

/// The methods with parameters that seem to be a time in milliseconds, one bit for each.
type LongInstants = Vec<(MemberId, String)>;

/// `TrainLongInstantfParams`
pub fn note_long_instants(
    instants: &mut LongInstants,
    class: &ClassContext,
    _: &mut BugReporter,
) -> reader::Result<()> {
    for method in class.methods_with_code() {
        let member = method.method;
        if member.access & (ACC_PUBLIC | ACC_PROTECTED) == 0 {
            continue;
        }
        let Some(variables) = method.code.local_variables() else { continue };
        let mut parameters = 0u32;
        let mut slot = usize::from(member.access & ACC_STATIC == 0);
        for (number, descriptor) in argument_types(&member.descriptor).enumerate() {
            let variable = variables.iter().find(|variable| {
                usize::from(variable.index) == slot && variable.start_pc == 0 && variable.length > 0
            });
            let is_instant = variable.is_some_and(|variable| {
                variable.name.to_lowercase().contains("instant") || variable.name.starts_with("date")
            });
            if descriptor == "J" && is_instant && number < 32 {
                parameters |= 1 << number;
            }
            slot += size_of(descriptor);
        }
        if parameters != 0 {
            let id = MemberId::of_member(&class.class.name, member);
            instants.push((id, (parameters as i32).to_string()));
        }
    }
    Ok(())
}

pub fn store_long_instants(instants: LongInstants, shared: &mut Shared) {
    store(shared, "longInstant.db", &write_properties(instants, &shared.classes));
}

/// `AnalysisContext.storePropertyDatabase`
// TODO: log errors.
fn store(shared: &Shared, file: &str, text: &str) {
    if let Some(directory) = &shared.training_output {
        let _ = std::fs::write(directory.join(file), text);
    }
}
