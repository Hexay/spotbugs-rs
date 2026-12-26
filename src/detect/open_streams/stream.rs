//! Ports of `Stream` and `StreamResourceTracker`: the streams of a method and which wrap others.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};

use crate::analysis::Classes;
use crate::cfg::{Instruction, Location};
use crate::classfile::instructions::op;
use crate::dataflow::{Resource, ResourceFrame, ResourceStatus, Result};

/// Class names are slashed.
pub struct Stream {
    pub created: Location,
    pub class: String,
    pub base: String,
    /// Nothing for streams that need not be closed.
    pub bug_type: Option<&'static str>,
    pub ignores_implicit_exceptions: bool,
    pub is_open_on_creation: bool,
    pub parameter: Option<usize>,
    pub opened: Cell<Option<Location>>,
}

impl Stream {
    pub fn new(created: Location, class: &str, base: &str) -> Self {
        Self {
            created,
            class: class.to_owned(),
            base: base.to_owned(),
            bug_type: None,
            ignores_implicit_exceptions: false,
            is_open_on_creation: false,
            parameter: None,
            opened: Cell::new(None),
        }
    }
}

/// Streams are named by their index.
pub struct Streams {
    pub all: Vec<Stream>,
    /// The last stream that was opened somewhere.
    opened: RefCell<HashMap<Location, usize>>,
    /// Where streams are used by a call, and whether as an argument.
    escapes: RefCell<BTreeSet<(usize, Location, bool)>>,
    /// Those that need not be closed, and what they are part of.
    uninteresting: RefCell<HashSet<usize>>,
}

/// One of the streams, for the analysis of its values.
pub struct Tracked<'s> {
    pub streams: &'s Streams,
    pub index: usize,
    pub classes: &'s Classes<'s>,
}

impl Streams {
    pub fn new(all: Vec<Stream>) -> Self {
        Self {
            all,
            opened: RefCell::default(),
            escapes: RefCell::default(),
            uninteresting: RefCell::default(),
        }
    }

    fn open(&self, index: usize, at: Location) {
        self.all[index].opened.set(Some(at));
        self.opened.borrow_mut().insert(at, index);
        if self.all[index].bug_type.is_none() {
            self.uninteresting.borrow_mut().insert(index);
        }
    }

    /// `markTransitiveUninterestingStreamEscapes`. Gives each stream the number of its equivalence
    /// class: those that are closed together.
    pub fn resolve_escapes(&mut self) -> Vec<usize> {
        let opened = self.opened.get_mut();
        let escapes: Vec<(usize, usize, bool)> = self
            .escapes
            .get_mut()
            .iter()
            .filter_map(|(source, at, is_argument)| Some((*source, *opened.get(at)?, *is_argument)))
            .collect();
        let mut classes: Vec<usize> = (0..self.all.len()).collect();
        let mut merge = |a: usize, b: usize| {
            let (kept, dropped) = (classes[a], classes[b]);
            classes.iter_mut().filter(|class| **class == dropped).for_each(|class| *class = kept);
        };
        for (source, target, _) in escapes.iter().filter(|(.., is_argument)| *is_argument) {
            merge(*source, *target);
        }
        let uninteresting = self.uninteresting.get_mut();
        loop {
            let known = uninteresting.len();
            for (source, target, _) in &escapes {
                if uninteresting.contains(source) {
                    uninteresting.insert(*target);
                    merge(*source, *target);
                }
            }
            if uninteresting.len() == known {
                return classes;
            }
        }
    }

    pub fn is_uninteresting(&self, index: usize) -> bool {
        self.all[index].bug_type.is_none() || self.uninteresting.borrow().contains(&index)
    }
}

impl Tracked<'_> {
    fn stream(&self) -> &Stream {
        &self.streams.all[self.index]
    }

    /// Whether the receiver of a call is the stream.
    fn is_receiver(&self, instruction: &Instruction, frame: &ResourceFrame) -> bool {
        frame.slots.is_valid()
            && frame.consumed(instruction).is_ok_and(|words| words.first() == Some(&true))
    }

    fn is_opened_by(&self, instruction: &Instruction, frame: &ResourceFrame) -> bool {
        let stream = self.stream();
        !stream.is_open_on_creation
            && instruction.opcode == op::INVOKESPECIAL
            && self.is_receiver(instruction, frame)
            && instruction
                .member()
                .is_some_and(|called| called.class == stream.class && called.name == "<init>")
    }

    fn is_related(&self, class: &str) -> bool {
        let base = self.stream().base.as_str();
        let related = match self.classes.is_known_subtype(class, base) {
            Ok(false) => self.classes.is_known_subtype(base, class),
            result => result,
        };
        related.unwrap_or(false)
    }

    /// `instanceEscapes`
    fn escapes(&self, at: Location, instruction: &Instruction, argument: usize) -> bool {
        if self.stream().opened.get().is_some() {
            let escape = (self.index, at, argument != 0);
            self.streams.escapes.borrow_mut().insert(escape);
        }
        let Some(called) = instruction.member() else { return true };
        let (class, name) = (called.class.as_str(), called.name.as_str());
        if instruction.opcode == op::INVOKEVIRTUAL {
            match (class, name) {
                ("java/util/Properties", "load" | "loadFromXml" | "store" | "save")
                | ("java/security/KeyStore", "load" | "store") => return false,
                (_, "getChannel")
                    if called.descriptor == "()Ljava/nio/channels/FileChannel;" =>
                {
                    return true;
                }
                _ => {}
            }
        }
        instruction.opcode == op::INVOKESTATIC || argument != 0
    }

    /// `append` of a `PrintWriter` returns the writer itself.
    fn returns_receiver(&self, instruction: &Instruction) -> bool {
        const PRINT_WRITER: &str = "java/io/PrintWriter";
        self.stream().class == PRINT_WRITER
            && instruction.opcode == op::INVOKEVIRTUAL
            && instruction.member().is_some_and(|called| {
                called.class == PRINT_WRITER
                    && called.name == "append"
                    && matches!(
                        called.descriptor.as_str(),
                        "(C)Ljava/io/PrintWriter;"
                            | "(Ljava/lang/CharSequence;)Ljava/io/PrintWriter;"
                            | "(Ljava/lang/CharSequence;II)Ljava/io/PrintWriter;"
                    )
            })
    }
}

impl Resource for Tracked<'_> {
    fn is_parameter(&self, local: usize) -> bool {
        self.stream().parameter == Some(local)
    }

    fn ignores_implicit_exceptions(&self) -> bool {
        self.stream().ignores_implicit_exceptions
    }

    fn is_closed_by(&self, instruction: &Instruction, frame: &ResourceFrame) -> Result<bool> {
        let is_closed = matches!(instruction.opcode, op::INVOKEVIRTUAL | op::INVOKEINTERFACE)
            && instruction.member().is_some_and(|called| {
                called.name == "close"
                    && called.descriptor == "()V"
                    && self.is_receiver(instruction, frame)
                    && match called.class.as_str() {
                        "java/io/ObjectOutput" => {
                            self.is_related("java/io/ObjectOutput")
                                || self.is_related("java/io/ObjectOutputStream")
                        }
                        "java/io/ObjectInput" => {
                            self.is_related("java/io/ObjectInput")
                                || self.is_related("java/io/ObjectInputStream")
                        }
                        class => self.is_related(class),
                    }
            });
        Ok(is_closed)
    }

    fn transfer(
        &self,
        at: Location,
        instruction: &Instruction,
        frame: &mut ResourceFrame,
    ) -> Result<()> {
        let stream = self.stream();
        let is_created = at == stream.created;
        let status = if is_created && !stream.is_open_on_creation {
            Some(ResourceStatus::Created)
        } else if is_created || self.is_opened_by(instruction, frame) {
            self.streams.open(self.index, at);
            Some(ResourceStatus::Open)
        } else if self.is_closed_by(instruction, frame)? {
            Some(ResourceStatus::Closed)
        } else {
            None
        };
        let result = self.returns_receiver(instruction) && self.is_receiver(instruction, frame);
        frame.model(instruction, |argument| self.escapes(at, instruction, argument), result)?;
        if let Some(status) = status {
            frame.status = status;
            if let Some(last) = frame.slots.slots_mut().last_mut().filter(|_| is_created) {
                *last = true;
            }
        }
        Ok(())
    }
}
