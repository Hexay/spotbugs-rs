//! Port of `FindInconsistentSync2.FieldStats`: where and how often a field is used.

use super::AccessKind;
use crate::analysis::MemberId;
use crate::bugs::{BugAnnotation, SourceLine};
use crate::detect::context::ClassContext;

/// Without any access with a lock, so many are enough to lose interest.
const MANY_UNLOCKED: usize = 6;

pub struct FieldStats {
    /// The class and the field.
    pub annotations: [BugAnnotation; 2],
    pub locked: Counts,
    pub unlocked: Counts,
    pub has_local_lock: bool,
    pub getter_accesses: i32,
    pub is_servlet: bool,
    /// `None` once the field is not interesting any more.
    pub lines: Option<Lines>,
}

#[derive(Default, Clone, Copy)]
pub struct Counts {
    pub reads: i32,
    pub writes: i32,
    pub null_checks: i32,
}

#[derive(Default)]
pub struct Lines {
    pub unlocked: Vec<SourceLine>,
    pub locked: Vec<SourceLine>,
}

impl Counts {
    pub fn total(self) -> i32 {
        self.reads + self.writes + self.null_checks
    }
}

impl FieldStats {
    pub fn new(class: &ClassContext, field: &MemberId) -> Self {
        Self {
            annotations: [
                BugAnnotation::Class(class.foreign_class(&field.class)),
                class.known_field(field),
            ],
            locked: Counts::default(),
            unlocked: Counts::default(),
            has_local_lock: false,
            getter_accesses: 0,
            is_servlet: is_servlet_field(class, field),
            lines: Some(Lines::default()),
        }
    }

    pub fn count(&mut self, kind: AccessKind, is_locked: bool) {
        let counts = if is_locked { &mut self.locked } else { &mut self.unlocked };
        *match kind {
            AccessKind::Read => &mut counts.reads,
            AccessKind::Write => &mut counts.writes,
            AccessKind::NullCheck => &mut counts.null_checks,
        } += 1;
    }

    pub fn add_line(&mut self, line: SourceLine, is_locked: bool) {
        let Some(lines) = &mut self.lines else { return };
        if is_locked {
            lines.locked.push(line);
        } else if !self.is_servlet
            && lines.locked.is_empty()
            && lines.unlocked.len() > MANY_UNLOCKED
        {
            self.lines = None;
        } else {
            lines.unlocked.push(line);
        }
    }

    /// `hasAnySynchronizedAccesses`
    pub fn has_locked_line(&self) -> bool {
        self.lines.as_ref().is_some_and(|lines| !lines.locked.is_empty())
    }
}

fn is_servlet_field(class: &ClassContext, field: &MemberId) -> bool {
    let is_a = |supertype| class.shared.classes.is_known_subtype(&field.class, supertype);
    let is_servlet = is_a("javax/servlet/GenericServlet").and_then(|is_servlet| {
        Ok(is_servlet && !is_a("javax/servlet/SingleThreadModel")?)
    });
    is_servlet.unwrap_or(false) || field.class.ends_with("Servlet")
}
