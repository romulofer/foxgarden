/// How to get from what a debugger lists for a paused frame to one variable of
/// the source: `sizes`, `this.order.id`, the `this.this$0.name` of an inner
/// class.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DebugVariablePath {
    pub start: DebugVariableStart,
    /// The first a variable, each of the others a field of the one before.
    pub steps: Vec<DebugVariableStep>,
}

/// Where the debugger has the first step of a [`DebugVariablePath`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DebugVariableStart {
    /// Among the frame's variables.
    Listed,
    /// In no list (a `static` field): its name is an expression the debugger
    /// evaluates in the paused frame. It must run none of the program's own
    /// code, nor give a value that the debugger runs some of to show it, as an
    /// object's `toString()`.
    Evaluated,
    /// Among the `static` fields of the class the frame's code is in, which the
    /// debugger lists only when told to (`Extension::debug_static_settings`).
    Static,
}

/// One name on a [`DebugVariablePath`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DebugVariableStep {
    /// What the debugger may call it, which can depend on the compiler: the
    /// first of these there is.
    pub names: Vec<String>,
    /// What the source calls it.
    pub written: String,
    /// Those that would be meant, or could be, if the object before (for the
    /// first step, the frame) had one of them, which only the running program
    /// tells: then the path leads nowhere.
    pub unless_beside: Vec<String>,
}

/// The field of an object of the compiler's that has a variable's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugHeldField {
    pub name: String,
    /// The value is no object of the program's, so the `toString()` of the one
    /// around it runs none of its code.
    pub is_plain: bool,
}

impl DebugVariableStep {
    /// One the debugger calls what the source does.
    pub fn named(name: &str) -> Self {
        Self { names: vec![name.to_string()], written: name.to_string(), unless_beside: Vec::new() }
    }
}

impl DebugVariablePath {
    /// The variable `names` lead to, called in the debugger what they are in the
    /// source.
    pub fn listed<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        Self { start: DebugVariableStart::Listed, steps: names.into_iter().map(DebugVariableStep::named).collect() }
    }
}
