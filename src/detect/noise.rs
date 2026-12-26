//! Port of `Noise`: bugs that depend on a hash of the code around an instruction.

use super::context::ClassContext;
use super::method_context::MethodContext;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, HIGH_PRIORITY, LOW_PRIORITY,
    NORMAL_PRIORITY,
};
use crate::classfile::instructions::op;
use crate::classfile::reader::Result;
use crate::classfile::Constant;
use crate::java::{sha1, string_hash, utf8_encoder_buffer};
use crate::stack::{At, OpcodeStack};

/// `Noise.HashQueue`: the last bytes that were pushed, in all methods so far.
#[derive(Default)]
pub struct Queue {
    data: [u8; 24],
    next: usize,
}

impl Queue {
    fn push_bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.data[self.next] = *byte;
            self.next = (self.next + 1) % self.data.len();
        }
    }

    fn push(&mut self, value: i32) {
        self.push_bytes(&value.to_le_bytes());
    }

    fn push_hash(&mut self, text: &str) {
        self.push(string_hash(text));
    }

    /// `None` for most hashes.
    fn priority(&self, primer: &str) -> Option<i32> {
        let (latest, oldest) = self.data.split_at(self.next);
        let hash = sha1(&[&utf8_encoder_buffer(primer), oldest, latest].concat());
        if hash[0] & 0xF0 != 0 || hash[1] & 0x1F != 0 {
            return None;
        }
        match hash[0] & 0xF {
            0 => Some(HIGH_PRIORITY),
            1..=2 => Some(NORMAL_PRIORITY),
            3..=6 => Some(LOW_PRIORITY),
            _ => None,
        }
    }
}

pub fn visit(queue: &mut Queue, class: &ClassContext, bugs: &mut BugReporter) -> Result<()> {
    for method in class.methods_with_code() {
        let mut found = BugAccumulator::default();
        let primer = method.fully_qualified_name();
        let mut scan = method.stack_scan();
        while let Some(at) = scan.next_instruction()? {
            if !scan.stack.is_top() {
                if let Some(bug) = visit_opcode(queue, &method, &primer, &at, &scan.stack)? {
                    found.add(bug, method.accumulated_line_at(at.instruction.pc), bugs);
                }
            }
            visit_operands(queue, &method, &at)?;
        }
        found.report(bugs);
    }
    Ok(())
}

fn visit_opcode(
    queue: &mut Queue,
    method: &MethodContext,
    primer: &str,
    at: &At,
    stack: &OpcodeStack,
) -> Result<Option<BugInstance>> {
    let opcode = at.opcode();
    let kind = match opcode {
        op::GETSTATIC..=op::INVOKEINTERFACE => {
            let member = method.member(&at.instruction)?;
            queue.push_hash(member.class);
            if !member.name.contains('$') {
                queue.push_hash(member.name);
            }
            queue.push_hash(member.descriptor);
            if at.instruction.is_call() { "NOISE_METHOD_CALL" } else { "NOISE_FIELD_REFERENCE" }
        }
        op::CHECKCAST | op::INSTANCEOF | op::NEW => {
            queue.push_hash(method.class.class.constants.class_name(at.instruction.index())?);
            return Ok(None);
        }
        _ if is_noisy(opcode) => {
            queue.push(opcode.into());
            "NOISE_OPERATION"
        }
        _ => return Ok(None),
    };
    let Some(priority) = queue.priority(primer) else { return Ok(None) };
    let mut bug = method.bug(kind, priority);
    bug.annotations.push(match opcode {
        op::GETSTATIC..=op::PUTFIELD => {
            let is_static = matches!(opcode, op::GETSTATIC | op::PUTSTATIC);
            let field = method.member(&at.instruction)?;
            BugAnnotation::Field(method.class.referenced_field(field, is_static))
        }
        op::INVOKEVIRTUAL..=op::INVOKEINTERFACE => method.called_method(at, stack)?,
        _ => BugAnnotation::string(&op::name(opcode)),
    });
    Ok(Some(bug))
}

fn is_noisy(opcode: u8) -> bool {
    matches!(
        opcode,
        op::IFEQ | op::IFNE | op::IFNULL | op::IFNONNULL
            | op::IF_ICMPEQ..=op::IF_ACMPNE
            | op::IRETURN | op::ARETURN | op::RETURN
            | op::MONITORENTER | op::MONITOREXIT
            | op::IINC | op::NEWARRAY | op::TABLESWITCH | op::LOOKUPSWITCH | op::LCMP
            | op::IADD | op::LADD | op::ISUB | op::LSUB | op::IMUL | op::LMUL | op::IDIV | op::LDIV
            | op::IREM | op::INEG | op::ISHL..=op::IXOR
            | op::IALOAD | op::AALOAD | op::BALOAD | op::IASTORE | op::AASTORE | op::BASTORE
    )
}

/// `sawInt` and the like, which the original also calls where the stack is unknown.
fn visit_operands(queue: &mut Queue, method: &MethodContext, at: &At) -> Result<()> {
    let constants = &method.class.class.constants;
    let instruction = &at.instruction;
    let index = match instruction.opcode {
        op::BIPUSH | op::SIPUSH | op::IINC => {
            queue.push(at.int_constant());
            return Ok(());
        }
        op::TABLESWITCH => {
            let cases = instruction.switch_table().map(|(_, cases)| cases).unwrap_or_default();
            if let (Some((low, _)), Some((high, _))) = (cases.first(), cases.last()) {
                queue.push(*low);
                queue.push(*high);
            }
            return Ok(());
        }
        op::LOOKUPSWITCH => {
            let cases = instruction.switch_table().map(|(_, cases)| cases).unwrap_or_default();
            queue.push(cases.len() as i32);
            cases.iter().for_each(|(key, _)| queue.push(*key));
            return Ok(());
        }
        op::NEW | op::ANEWARRAY | op::CHECKCAST | op::INSTANCEOF | op::MULTIANEWARRAY => {
            Some(instruction.index())
        }
        _ => instruction.loaded_index(),
    };
    match index.map(|index| constants.get(index)).transpose()? {
        Some(Constant::Class(name)) => {
            queue.push_bytes(&utf8_encoder_buffer(constants.utf8(*name)?));
        }
        Some(Constant::String(text)) => queue.push_hash(constants.utf8(*text)?),
        Some(Constant::Integer(value)) => queue.push(*value),
        Some(Constant::Long(value)) => queue.push_bytes(&value.to_le_bytes()),
        _ => {}
    }
    Ok(())
}
