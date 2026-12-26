//! The analyses of one method, each computed when it is first needed.

use std::cell::OnceCell;
use std::rc::Rc;

use super::prune::prune;
use super::{
    merge_types, Analysis, AnalysisError, CallLists, Constants, Dataflow, Dereferences, Dominators,
    Effort, LiveStores, Locks, NullValues, Result, ReturnPathTypes, ReturnPaths, TypeFrames,
    ValueNumbering,
};
use crate::analysis::{Classes, MemberId, Members, MethodEffects, StoredTypes, Subtypes};
use crate::cfg::{build, simplify, Cfg, DepthFirstSearch, Direction, MethodCode};
use crate::classfile::{ClassFile, Member};
use crate::nullness::{Nullness, NullnessLookup};
use crate::stack::FieldSummary;
use crate::types::ExceptionTypes;

const ACC_SYNCHRONIZED: u16 = 0x0020;

/// What the analyses of all methods share.
#[derive(Clone, Copy)]
pub struct Knowledge<'a> {
    pub classes: &'a Classes<'a>,
    pub members: &'a Members,
    pub fields: &'a FieldSummary,
    pub stored_types: &'a StoredTypes,
    pub effects: &'a MethodEffects,
    pub subtypes: &'a Subtypes,
    pub nullness: &'a Nullness,
    pub effort: Effort,
}

impl<'a> Knowledge<'a> {
    pub fn nullness(self) -> NullnessLookup<'a> {
        let Self { classes, members, nullness, .. } = self;
        NullnessLookup { classes, members, nullness }
    }
}

type Lazy<A> = OnceCell<Result<Rc<Dataflow<A>>>>;

pub struct MethodAnalyses<'a> {
    pub cfg: Rc<Cfg>,
    pub exceptions: Rc<ExceptionTypes>,
    class: &'a ClassFile,
    method: &'a Member,
    knowledge: Knowledge<'a>,
    search: DepthFirstSearch,
    call_lists: Lazy<CallLists>,
    constants: Lazy<Constants>,
    live_stores: Lazy<LiveStores>,
    return_paths: Lazy<ReturnPaths>,
    value_numbers: Lazy<ValueNumbering<'a>>,
    locks: Lazy<Locks<'a>>,
    types: Lazy<TypeFrames<'a>>,
    null_values: Lazy<NullValues<'a>>,
    dereferences: Lazy<Dereferences<'a>>,
    return_path_types: Lazy<ReturnPathTypes>,
    dominators: Lazy<Dominators>,
    post_dominators: Lazy<Dominators>,
}

/// Whether `MethodGenFactory` refuses a method of this length.
pub fn is_huge(class: &ClassFile, method: &Member, length: usize, effort: Effort) -> bool {
    let is_initializer = method.name == "<clinit>";
    let is_enum = class.superclass.as_deref() == Some("java/lang/Enum");
    let limit = if is_initializer || method.name == "getContents" { 2000 } else { 6000 };
    length > 6000 && is_initializer && is_enum || effort.skips_huge_methods() && length > limit
}

impl<'a> MethodAnalyses<'a> {
    pub fn new(
        class: &'a ClassFile,
        method: &'a Member,
        knowledge: Knowledge<'a>,
    ) -> Result<Self> {
        let Knowledge { classes, members, effort, .. } = knowledge;
        let code = method.code().ok_or(AnalysisError::Skipped)?;
        if is_huge(class, method, code.bytecode.len(), effort) {
            return Err(AnalysisError::Skipped);
        }
        // TODO: report invalid bytecode, after which the original skips the method.
        let mut code = MethodCode::new(class, method, code).map_err(|_| AnalysisError::Skipped)?;
        simplify(&mut code, |called| {
            let called = members.method(classes, MemberId::as_ref(called), true);
            members.accessed(classes, &called)
        });
        let exceptions = Rc::new(ExceptionTypes::default());
        let merge = |a: &_, b: &_| merge_types(a, b, classes, &exceptions);
        let mut cfg = build(Rc::new(code), merge).map_err(|e| AnalysisError::Failed(e.0))?;
        let has_changed = cfg.remove_disabled_assertions();
        let analyses = Self::of_graph(Rc::new(cfg), exceptions, class, method, knowledge);
        Ok(analyses.refined(has_changed))
    }

    fn of_graph(
        cfg: Rc<Cfg>,
        exceptions: Rc<ExceptionTypes>,
        class: &'a ClassFile,
        method: &'a Member,
        knowledge: Knowledge<'a>,
    ) -> Self {
        Self {
            search: DepthFirstSearch::new(&cfg, Direction::Forward),
            cfg,
            exceptions,
            class,
            method,
            knowledge,
            call_lists: OnceCell::new(),
            constants: OnceCell::new(),
            live_stores: OnceCell::new(),
            return_paths: OnceCell::new(),
            value_numbers: OnceCell::new(),
            locks: OnceCell::new(),
            types: OnceCell::new(),
            null_values: OnceCell::new(),
            dereferences: OnceCell::new(),
            return_path_types: OnceCell::new(),
            dominators: OnceCell::new(),
            post_dominators: OnceCell::new(),
        }
    }

    /// Removes the edges that types show to be impossible. As in the original, that drops facts,
    /// but not the search and the list of exceptions.
    fn refined(self, mut has_changed: bool) -> Self {
        let mut cfg = (*self.cfg).clone();
        let is_accurate = self.knowledge.effort.is_accurate();
        if is_accurate {
            // TODO: log the error.
            let pruned = self.types().and_then(|types| prune(&mut cfg, types, self.knowledge));
            has_changed |= pruned.unwrap_or(false);
        }
        if has_changed {
            cfg.remove_unreachable();
        }
        let Self { exceptions, class, method, knowledge, .. } = self;
        let refined = Self::of_graph(Rc::new(cfg), exceptions, class, method, knowledge);
        // Without types nothing was searched yet.
        Self { search: if is_accurate { self.search } else { refined.search }, ..refined }
    }

    fn run<'s, A: Analysis>(
        &'s self,
        known: &'s Lazy<A>,
        start: impl FnOnce(Rc<Cfg>) -> Result<A>,
    ) -> Result<&'s Rc<Dataflow<A>>> {
        let run = || Dataflow::run(start(self.cfg.clone())?, &self.search).map(Rc::new);
        known.get_or_init(run).as_ref().map_err(Clone::clone)
    }

    /// For an analysis that a detector does on its own.
    pub fn run_separately<A: Analysis>(&self, analysis: A) -> Result<Dataflow<A>> {
        Dataflow::run(analysis, &self.search)
    }

    pub fn knowledge(&self) -> Knowledge<'a> {
        self.knowledge
    }

    pub fn search(&self) -> &DepthFirstSearch {
        &self.search
    }

    pub fn return_path_types(&self) -> Result<&Rc<Dataflow<ReturnPathTypes>>> {
        self.run(&self.return_path_types, |cfg| Ok(ReturnPathTypes::new(cfg)))
    }

    pub fn dominators(&self) -> Result<&Rc<Dataflow<Dominators>>> {
        self.run(&self.dominators, |cfg| Ok(Dominators::new(cfg, Direction::Forward)))
    }

    pub fn post_dominators(&self) -> Result<&Rc<Dataflow<Dominators>>> {
        self.run(&self.post_dominators, |cfg| Ok(Dominators::new(cfg, Direction::Backward)))
    }

    pub fn call_lists(&self) -> Result<&Rc<Dataflow<CallLists>>> {
        self.run(&self.call_lists, |cfg| Ok(CallLists::new(cfg)))
    }

    pub fn constants(&self) -> Result<&Rc<Dataflow<Constants>>> {
        self.run(&self.constants, |cfg| Ok(Constants::new(cfg)))
    }

    pub fn live_stores(&self) -> Result<&Rc<Dataflow<LiveStores>>> {
        self.run(&self.live_stores, |cfg| Ok(LiveStores::new(cfg)))
    }

    pub fn return_paths(&self) -> Result<&Rc<Dataflow<ReturnPaths>>> {
        self.run(&self.return_paths, |cfg| Ok(ReturnPaths::new(cfg)))
    }

    pub fn value_numbers(&self) -> Result<&Rc<Dataflow<ValueNumbering<'a>>>> {
        self.run(&self.value_numbers, |cfg| Ok(ValueNumbering::new(cfg, self.knowledge)))
    }

    pub fn is_synchronized(&self) -> bool {
        self.method.access & ACC_SYNCHRONIZED != 0
    }

    pub fn locks(&self) -> Result<&Rc<Dataflow<Locks<'a>>>> {
        self.run(&self.locks, |cfg| {
            Ok(Locks::new(cfg, self.value_numbers()?.clone(), self.is_synchronized()))
        })
    }

    pub fn types(&self) -> Result<&Rc<Dataflow<TypeFrames<'a>>>> {
        self.run(&self.types, |cfg| {
            let is_accurate = self.knowledge.effort.is_accurate();
            let numbers = is_accurate.then(|| self.value_numbers()).transpose()?.cloned();
            let exceptions = self.exceptions.clone();
            Ok(TypeFrames::new(cfg, self.method, numbers, exceptions, self.knowledge))
        })
    }

    /// The types with their origins. Not kept, because only one detector needs them.
    pub fn traced_types(&self) -> Result<Dataflow<TypeFrames<'a>>> {
        let (cfg, exceptions) = (self.cfg.clone(), self.exceptions.clone());
        let analysis = TypeFrames::traced(cfg, self.method, exceptions, self.knowledge);
        Dataflow::run(analysis, &self.search)
    }

    pub fn null_values(&self) -> Result<&Rc<Dataflow<NullValues<'a>>>> {
        self.run(&self.null_values, |cfg| {
            let (numbers, types) = (self.value_numbers()?.clone(), self.types()?.clone());
            Ok(NullValues::new(cfg, self.class, numbers, types, self.knowledge))
        })
    }

    pub fn dereferences(&self) -> Result<&Rc<Dataflow<Dereferences<'a>>>> {
        self.run(&self.dereferences, |cfg| {
            let (numbers, nulls) = (self.value_numbers()?.clone(), self.null_values()?.clone());
            let (types, method) = (self.types()?.clone(), (self.class, self.method));
            Ok(Dereferences::new(cfg, method, numbers, nulls, types, self.knowledge))
        })
    }
}
