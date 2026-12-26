//! What BCEL's `Const` knows about each opcode.

/// Stands for a stack effect that depends on the operands.
pub const VARIES: i8 = -2;

#[rustfmt::skip]
pub static NAMES: [&str; 202] = [
    "nop", "aconst_null", "iconst_m1", "iconst_0", "iconst_1", "iconst_2", "iconst_3", "iconst_4",
    "iconst_5", "lconst_0", "lconst_1", "fconst_0", "fconst_1", "fconst_2", "dconst_0", "dconst_1",
    "bipush", "sipush", "ldc", "ldc_w", "ldc2_w", "iload", "lload", "fload", "dload", "aload",
    "iload_0", "iload_1", "iload_2", "iload_3", "lload_0", "lload_1", "lload_2", "lload_3",
    "fload_0", "fload_1", "fload_2", "fload_3", "dload_0", "dload_1", "dload_2", "dload_3",
    "aload_0", "aload_1", "aload_2", "aload_3", "iaload", "laload", "faload", "daload", "aaload",
    "baload", "caload", "saload", "istore", "lstore", "fstore", "dstore", "astore",
    "istore_0", "istore_1", "istore_2", "istore_3", "lstore_0", "lstore_1", "lstore_2", "lstore_3",
    "fstore_0", "fstore_1", "fstore_2", "fstore_3", "dstore_0", "dstore_1", "dstore_2", "dstore_3",
    "astore_0", "astore_1", "astore_2", "astore_3", "iastore", "lastore", "fastore", "dastore",
    "aastore", "bastore", "castore", "sastore", "pop", "pop2", "dup", "dup_x1", "dup_x2", "dup2",
    "dup2_x1", "dup2_x2", "swap", "iadd", "ladd", "fadd", "dadd", "isub", "lsub", "fsub", "dsub",
    "imul", "lmul", "fmul", "dmul", "idiv", "ldiv", "fdiv", "ddiv", "irem", "lrem", "frem", "drem",
    "ineg", "lneg", "fneg", "dneg", "ishl", "lshl", "ishr", "lshr", "iushr", "lushr", "iand",
    "land", "ior", "lor", "ixor", "lxor", "iinc", "i2l", "i2f", "i2d", "l2i", "l2f", "l2d", "f2i",
    "f2l", "f2d", "d2i", "d2l", "d2f", "i2b", "i2c", "i2s", "lcmp", "fcmpl", "fcmpg", "dcmpl",
    "dcmpg", "ifeq", "ifne", "iflt", "ifge", "ifgt", "ifle", "if_icmpeq", "if_icmpne", "if_icmplt",
    "if_icmpge", "if_icmpgt", "if_icmple", "if_acmpeq", "if_acmpne", "goto", "jsr", "ret",
    "tableswitch", "lookupswitch", "ireturn", "lreturn", "freturn", "dreturn", "areturn", "return",
    "getstatic", "putstatic", "getfield", "putfield", "invokevirtual", "invokespecial",
    "invokestatic", "invokeinterface", "invokedynamic", "new", "newarray", "anewarray",
    "arraylength", "athrow", "checkcast", "instanceof", "monitorenter", "monitorexit", "wide",
    "multianewarray", "ifnull", "ifnonnull", "goto_w", "jsr_w",
];

/// Words popped, indexed by opcode.
#[rustfmt::skip]
static CONSUMED: [i8; 202] = [
    // constants
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // loads
    0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // array loads
    2, 2, 2, 2, 2, 2, 2, 2,
    // stores
    1, 2, 1, 2, 1,
    1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1,
    // array stores
    3, 4, 3, 4, 3, 3, 3, 3,
    // pop, pop2, dups, swap
    1, 2, 1, 2, 3, 2, 3, 4, 2,
    // add, sub, mul, div, rem, neg
    2, 4, 2, 4, 2, 4, 2, 4, 2, 4, 2, 4, 2, 4, 2, 4, 2, 4, 2, 4, 1, 2, 1, 2,
    // shifts
    2, 3, 2, 3, 2, 3,
    // and, or, xor, iinc
    2, 4, 2, 4, 2, 4, 0,
    // conversions
    1, 1, 1, 2, 2, 2, 1, 1, 1, 2, 2, 2, 1, 1, 1,
    // comparisons
    4, 2, 2, 4, 4,
    // ifs
    1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 2, 2,
    // goto, jsr, ret, switches, returns
    0, 0, 0, 1, 1, 1, 2, 1, 2, 1, 0,
    // fields
    0, VARIES, 1, VARIES,
    // calls
    VARIES, VARIES, VARIES, VARIES, VARIES,
    // new, newarray, anewarray, arraylength, athrow, checkcast, instanceof, monitors, wide
    0, 1, 1, 1, 1, 1, 1, 1, 1, 0,
    // multianewarray, ifnull, ifnonnull, goto_w, jsr_w
    VARIES, 1, 1, 0, 0,
];

/// Words pushed, indexed by opcode.
#[rustfmt::skip]
static PRODUCED: [i8; 202] = [
    // constants
    0, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 1, 1, 1, 2, 2, 1, 1, 1, 1, 2,
    // loads
    1, 2, 1, 2, 1,
    1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1, 2, 2, 2, 2, 1, 1, 1, 1,
    // array loads
    1, 2, 1, 2, 1, 1, 1, 1,
    // stores
    0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // array stores
    0, 0, 0, 0, 0, 0, 0, 0,
    // pop, pop2, dups, swap
    0, 0, 2, 3, 4, 4, 5, 6, 2,
    // add, sub, mul, div, rem, neg
    1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2,
    // shifts
    1, 2, 1, 2, 1, 2,
    // and, or, xor, iinc
    1, 2, 1, 2, 1, 2, 0,
    // conversions
    2, 1, 2, 1, 1, 2, 1, 2, 2, 1, 2, 1, 1, 1, 1,
    // comparisons
    1, 1, 1, 1, 1,
    // ifs
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // goto, jsr, ret, switches, returns
    0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // fields
    VARIES, 0, VARIES, 0,
    // calls
    VARIES, VARIES, VARIES, VARIES, VARIES,
    // new, newarray, anewarray, arraylength, athrow, checkcast, instanceof, monitors, wide
    1, 1, 1, 1, 1, 1, 1, 0, 0, 0,
    // multianewarray, ifnull, ifnonnull, goto_w, jsr_w
    1, 0, 0, 0, 1,
];

pub fn consumed(opcode: u8) -> i8 {
    CONSUMED.get(usize::from(opcode)).copied().unwrap_or(VARIES)
}

pub fn produced(opcode: u8) -> i8 {
    PRODUCED.get(usize::from(opcode)).copied().unwrap_or(VARIES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::instructions::op;

    #[test]
    fn tables_are_aligned() {
        assert_eq!(NAMES[usize::from(op::IINC)], "iinc");
        assert_eq!(NAMES[usize::from(op::JSR_W)], "jsr_w");
        assert_eq!((consumed(op::LSHL), produced(op::LSHL)), (3, 2));
        assert_eq!((consumed(op::DCMPG), produced(op::DCMPG)), (4, 1));
        assert_eq!((consumed(op::IF_ACMPNE), produced(op::IF_ACMPNE)), (2, 0));
        assert_eq!((consumed(op::ARRAYLENGTH), produced(op::ARRAYLENGTH)), (1, 1));
        assert_eq!((consumed(op::MONITOREXIT), produced(op::MONITOREXIT)), (1, 0));
        assert_eq!((consumed(op::I2S), produced(op::I2S)), (1, 1));
    }
}
