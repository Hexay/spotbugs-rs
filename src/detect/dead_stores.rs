//! Port of `FindDeadLocalStores`: values stored in local variables that nobody reads.

use std::collections::HashSet;
use std::rc::Rc;

use super::context::{is_synthetic, ClassContext, ACC_BRIDGE, ACC_STATIC};
use super::crashes::{thrown_in, uncaught};
use super::data_mining::add_place_properties;
use super::dead_store_properties::{self as property, describe_neighbors};
use super::dead_store_uses::{count_uses, is_store, Uses};
use super::method_context::MethodContext;
use super::stored_values::StoredValue;
use super::type_switches::TypeSwitches;
use crate::bugs::{
    BugAccumulator, BugAnnotation, BugInstance, BugReporter, FieldAnnotation, SourceLine,
    WarningProperties, HIGH_PRIORITY, LOW_PRIORITY, NORMAL_PRIORITY,
};
use crate::cfg::{Cfg, Location, ENTRY};
use crate::classfile::descriptor::argument_count;
use crate::classfile::{reader, Member};
use crate::dataflow::{Dataflow, LiveStores, MethodAnalyses, Result, TypeFrames};
use crate::types::Type;

pub fn visit(class: &ClassContext, bugs: &mut BugReporter) -> reader::Result<()> {
    for method in class.methods_with_code() {
        if is_synthetic(method.method)
            || method.method.access & ACC_BRIDGE != 0
            || method.method.name.starts_with("$$_hibernate_")
        {
            continue;
        }
        // TODO: log errors other than skipped methods.
        uncaught(method.analyses().and_then(|analyses| analyze(&method, &analyses, bugs)))?;
    }
    Ok(())
}

fn analyze(method: &MethodContext, analyses: &MethodAnalyses, bugs: &mut BugReporter) -> Result<()> {
    let callers = [("analyzeMethod", 220), ("visitClassContext", 199)];
    let repeated_lines =
        method.repeated_lines().map_err(|e| thrown_in(e, "FindDeadLocalStores", &callers))?;
    let cfg = &analyses.cfg;
    let live_stores = analyses.live_stores()?;
    if cfg.found_inexact_throwers {
        return Ok(());
    }
    // The original counts parameters as if none took two variables.
    let is_static = method.method.access & ACC_STATIC != 0;
    let parameters = argument_count(&method.method.descriptor) + usize::from(!is_static);
    let detector = Detector {
        method,
        analyses,
        cfg,
        live_stores,
        types: analyses.types()?,
        parameters,
        uses: count_uses(method, cfg, parameters),
        repeated_lines,
        is_jsp: method.class.is_jsp(),
    };
    let mut found = BugAccumulator::default();
    let mut overwritten = HashSet::new();
    let mut switches = TypeSwitches::default();
    for at in cfg.locations() {
        let instruction = cfg.code.instruction(at.handle);
        switches.see(instruction, cfg.code.position(at.handle));
        if !is_store(instruction) || switches.is_case_store(cfg, at) {
            continue;
        }
        let mut parameter_bug = None;
        let result = detector.examine(at, &mut overwritten, &mut parameter_bug);
        parameter_bug.into_iter().for_each(|bug| bugs.report(bug));
        if let Some(bug) = result? {
            found.add(bug, method.source_line_of(cfg, at), bugs);
        }
    }
    found.report_unshared(bugs);
    Ok(())
}

struct Detector<'a, 'k> {
    method: &'a MethodContext<'a>,
    analyses: &'a MethodAnalyses<'k>,
    cfg: &'a Cfg,
    live_stores: &'a Rc<Dataflow<LiveStores>>,
    types: &'a Rc<Dataflow<TypeFrames<'k>>>,
    parameters: usize,
    uses: Vec<Uses>,
    repeated_lines: HashSet<i32>,
    is_jsp: bool,
}

impl Detector<'_, '_> {
    /// Returns the bug if the store is dead. `parameter_bug` is one about a parameter that was
    /// never read, which does not depend on what happens to the new value.
    fn examine(
        &self,
        at: Location,
        overwritten: &mut HashSet<usize>,
        parameter_bug: &mut Option<BugInstance>,
    ) -> Result<Option<BugInstance>> {
        let Self { method, cfg, .. } = *self;
        let class = method.class;
        let code = &cfg.code;
        let instruction = code.instruction(at.handle);
        let local = usize::from(instruction.local().unwrap_or_default());
        let live = self.live_stores.at(at)?.unwrap_or_default();
        let is_live = live.alive.contains(&(local as u16));
        let pc = code.position(at.handle);
        let next = code.next(at.handle);
        let next_pc = next.map_or(pc, |next| code.position(next));
        let variable = method.local_variable(local as i32, next_pc, pc);
        let name = variable.name.clone();
        if name == "?" && class.source_file.ends_with(".groovy") || name == "gxp_locale" {
            return Ok(None);
        }

        let mut properties = WarningProperties::default();
        if cfg.block(at.block).is_handler() {
            properties.add(property::EXCEPTION_HANDLER);
        }
        if name.starts_with(['$', '_']) {
            properties.add(property::SYNTHETIC_NAME);
        }
        properties.set(property::LOCAL_NAME, &name);
        let is_parameter = local < self.parameters;
        if is_parameter {
            properties.add(property::IS_PARAMETER);
        }
        let shadowed = self.shadowed_field(&name);
        if shadowed.is_some() {
            properties.add(property::SHADOWS_FIELD);
        }
        let variable = BugAnnotation::LocalVariable(variable);
        let shadowed = shadowed.map(|field| {
            let role = FieldAnnotation::DID_YOU_MEAN_ROLE;
            BugAnnotation::Field(FieldAnnotation { role, ..class.field_annotation(field) })
        });
        let line = method.source_line_of(cfg, at);

        let at_entry = self.live_stores.result(ENTRY).as_ref();
        let is_ignored_parameter =
            is_parameter && !at_entry.is_some_and(|live| live.alive.contains(&(local as u16)));
        if is_ignored_parameter && overwritten.insert(local) {
            let priority = if is_live { LOW_PRIORITY } else { NORMAL_PRIORITY };
            let priority = priority - i32::from(shadowed.is_some());
            let kind = "IP_PARAMETER_IS_DEAD_BUT_OVERWRITTEN";
            let mut bug = method.method_gen_bug(kind, priority, cfg);
            bug.annotations.push(variable.clone());
            bug.annotations.extend(shadowed.clone());
            bug.annotations.push(BugAnnotation::SourceLine(line.clone()));
            *parameter_bug = Some(bug);
        }
        if is_live {
            return Ok(None);
        }

        let frame = self.types.at(at)?;
        let kind = frame.peek().ok().map(|typed| typed.kind.clone());
        let mut stores_null = false;
        if let Some(previous) = code.previous(at.handle) {
            match StoredValue::pushed_by(cfg, previous, at.handle) {
                StoredValue::Boring => return Ok(None),
                StoredValue::ClassLiteral(descriptor) => {
                    if class.class.superclass.as_deref() == Some("org/apache/axis/client/Stub") {
                        return Ok(None);
                    }
                    let pattern = "DLS_DEAD_STORE_OF_CLASS_LITERAL";
                    let mut bug = method.method_gen_bug(pattern, NORMAL_PRIORITY, cfg);
                    bug.annotations.extend([variable, class.type_annotation(&descriptor)]);
                    return Ok(Some(bug));
                }
                StoredValue::Constant => properties.add(property::STORE_OF_CONSTANT),
                StoredValue::Null => {
                    stores_null = true;
                    properties.add(property::STORE_OF_NULL);
                }
                StoredValue::Other => {}
            }
        }
        if kind.as_ref().is_some_and(is_base_value) {
            properties.add(property::BASE_VALUE);
        }
        let is_killed = live.killed.contains(&(local as u16));
        if is_killed {
            if properties.contains(property::STORE_OF_NULL)
                || properties.contains(property::STORE_OF_CONSTANT)
            {
                return Ok(None);
            }
            properties.add(property::KILLED_BY_SUBSEQUENT_STORE);
        }
        let uses = &self.uses[local];
        describe_neighbors(&mut properties, method, cfg, at, uses);
        self.describe_uses(&mut properties, uses, is_killed, is_ignored_parameter);
        let is_database_value = kind.is_some_and(|kind| {
            let descriptor = kind.descriptor();
            (descriptor.starts_with("Ljava/sql/") || descriptor.starts_with("Ljavax/sql/"))
                && !descriptor.ends_with("Exception")
        });
        if is_database_value && !stores_null && !properties.contains(property::EXCEPTION_HANDLER) {
            properties.add(property::STORE_OF_DATABASE_VALUE);
        }
        if is_ignored_parameter {
            properties.add(property::PARAM_DEAD_ON_ENTRY);
            parameter_bug.iter_mut().for_each(|bug| bug.priority = HIGH_PRIORITY);
        }
        if uses.stores > 3 {
            properties.add(property::MANY_STORES);
        }
        if self.is_copied(pc, &line) {
            properties.add(property::CLONED_STORE);
        }
        if self.is_jsp {
            properties.add(property::IN_JSP_PAGE);
        } else if class.is_synthetic() || !class.source_file.ends_with(".java") {
            if class.source_file.ends_with(".gxp") && name.starts_with("gxp") && name[3..].starts_with(['$', '_']) {
                return Ok(None);
            }
            properties.add(property::NOT_JAVA);
        }

        let pattern = if stores_null {
            "DLS_DEAD_LOCAL_STORE_OF_NULL"
        } else if shadowed.is_some() {
            "DLS_DEAD_LOCAL_STORE_SHADOWS_FIELD"
        } else if properties.contains(property::DEAD_INCREMENT_IN_RETURN) {
            "DLS_DEAD_LOCAL_INCREMENT_IN_RETURN"
        } else {
            "DLS_DEAD_LOCAL_STORE"
        };
        let mut bug = method.method_gen_bug(pattern, NORMAL_PRIORITY, cfg);
        bug.annotations.push(variable);
        bug.annotations.extend(shadowed);
        add_place_properties(&mut properties, method, self.analyses, at);
        properties.decorate(&mut bug, class.shared.is_relaxed);
        Ok(Some(bug))
    }

    fn shadowed_field(&self, name: &str) -> Option<&Member> {
        let method = self.method.method;
        let mut fields = self.method.class.class.fields.iter();
        fields.find(|field| field.name == name && (field.access ^ method.access) & ACC_STATIC == 0)
    }

    fn describe_uses(
        &self,
        properties: &mut WarningProperties,
        uses: &Uses,
        is_killed: bool,
        is_ignored_parameter: bool,
    ) {
        if properties.contains(property::DEAD_OBJECT_STORE) {
            return;
        }
        if !is_killed && uses.stores == 2 && uses.loads > 0 {
            properties.add(property::TWO_STORES_MULTIPLE_LOADS);
        } else if is_ignored_parameter || uses.loads > 0 {
        } else if uses.stores == 1 && properties.contains(property::DEFENSIVE_CONSTANT_OPCODE) {
            properties.add(property::SINGLE_STORE);
        } else if !properties.contains(property::SHADOWS_FIELD) {
            properties.add(property::NO_LOADS);
        }
    }

    /// Whether the store probably belongs to a `finally` block, which the compiler copies.
    fn is_copied(&self, pc: i32, line: &SourceLine) -> bool {
        let code = &self.cfg.code;
        let occurrences = self.cfg.locations().filter(|at| code.position(at.handle) == pc).count();
        occurrences > 2 || line.lines.0 > 0 && self.repeated_lines.contains(&line.lines.0)
    }
}

fn is_base_value(kind: &Type) -> bool {
    matches!(kind, Type::Primitive(_) | Type::Void)
        || Type::of_class("java.lang.String").java_equals(kind)
}
