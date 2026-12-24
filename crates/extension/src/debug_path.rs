/// How to get from what a debugger lists for a paused frame to one variable of
/// the source: `sizes`, `this.order.id`, the `this.this$0.name` of an inner
/// class.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DebugVariablePath {
    /// No frame lists the first step (a `static` field): its name is an
    /// expression the debugger evaluates in the paused frame. It must run none
    /// of the program's own code, nor give a value that the debugger runs some
    /// of to show it, as an object's `toString()`.
    pub is_evaluated: bool,
    /// The first a variable, each of the others a field of the one before.
    pub steps: Vec<DebugVariableStep>,
}

/// One name on a [`DebugVariablePath`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DebugVariableStep {
    /// What the debugger may call it, which can depend on the compiler: the
    /// first of these there is.
    pub names: Vec<String>,
    /// What the source calls it.
    pub written: String,
    /// A field that would be the one meant if the object before had it, which
    /// only the running program tells: then the path leads nowhere.
    pub unless_beside: Option<String>,
}

impl DebugVariableStep {
    /// One the debugger calls what the source does.
    pub fn named(name: &str) -> Self {
        Self { names: vec![name.to_string()], written: name.to_string(), unless_beside: None }
    }
}

impl DebugVariablePath {
    /// The variable `names` lead to, called in the debugger what they are in the
    /// source.
    pub fn listed<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        Self { is_evaluated: false, steps: names.into_iter().map(DebugVariableStep::named).collect() }
    }
}
