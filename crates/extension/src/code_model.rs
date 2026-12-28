//! `PLAN.md` Track 24 Phase 6: the type model behind dot-completion and code
//! generation, as far as the core is concerned.
//!
//! The editor offers a type's members after a `.`, and generates accessors,
//! constructors and overrides into a type's body. Both used to be answered
//! by Java- and Kotlin-shaped tree walks inside the core. What a type is,
//! which of its members a caller can see, what the receiver of a `.`
//! resolves to and what a generated accessor looks like are all answers only
//! a language's own extension has. What stays generic is the shape of those
//! answers — a type's name, its members, where new code goes — which is what
//! this module describes.
//!
//! Every answer is syntactic, read off the tree the editor already parsed:
//! completion has to work the instant a file opens, before any language
//! server is up, and in a file that belongs to no project at all.

/// What kind of member a [`TypeMember`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberKind {
    /// State: a field, a property.
    Field,
    /// Behavior: a method, a function.
    Method,
    /// A type declared inside the type.
    Type,
}

/// One member of a type, as completion and code generation see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeMember {
    pub name: String,
    pub kind: MemberKind,
    /// A field's declared type or a method's return type, in the language's
    /// own notation — shown to the user as written, never interpreted by
    /// the core. Empty when the file does not tell it. For a type, what
    /// declares it (`class`, `interface`).
    pub type_text: String,
    /// A method's parameters as `(type, name)`, in declaration order. Empty
    /// for a field.
    pub params: Vec<(String, String)>,
    /// A field that cannot be reassigned once set. Always `false` for a
    /// method.
    pub read_only: bool,
    /// Every value has it, whatever its type (Java's `hashCode`): listed after
    /// the others.
    pub is_common: bool,
    /// The function that may be written after a call of it, as Kotlin does:
    /// `edit { }`. Accepted in a list, it goes in that way.
    pub lambda: Option<TakenLambda>,
}

/// The function a call is given last, written after its parentheses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct TakenLambda {
    /// The names for its parameters, where they have to be written: `index` and
    /// `order` of `forEachIndexed { index, order -> }`.
    pub names: Vec<String>,
    /// Whether the call has to be given other values before it:
    /// `fold(0) { sum, order -> }`.
    pub after_others: bool,
    /// Set while only the declaration of the type of this name tells whether a
    /// function can be given, and how its parameters are called: the core then
    /// looks for the type and asks for `Extension::declared_lambda`. Empty when
    /// it is known.
    pub told_by: String,
}

/// Which of a type's members a question is about. The extension decides
/// what each one means in its language's own visibility rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberView {
    /// Seen from inside the type itself — every member, whatever its
    /// visibility.
    Inside,
    /// Seen from inside a subtype of it — what it hands down.
    Inherited,
    /// Seen from outside, through a value of the type.
    Outside,
    /// Seen through the type's own name (`Foo.`): what it has without a
    /// value of it, such as static members, enum constants and the types
    /// declared in it.
    Static,
    /// `Static`, together with what it has of those from the types it extends:
    /// what `Foo.` lists in a language that hands them down.
    StaticWithInherited,
    /// The same seen from inside the type, where a name written alone may be a
    /// `private` one.
    StaticInside,
    /// What a subtype has of those.
    InheritedStatic,
    /// What creates a value of it: a [`MemberKind::Method`] with the type's own
    /// name for each way to.
    Constructors,
    /// The methods a subtype may override — the candidates "Override
    /// Method" offers.
    Overridable,
}

/// A type declared in a file: its name, and where generated members go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeDeclaration {
    pub name: String,
    /// Byte offset generated members are inserted at — just before the
    /// body's closing delimiter. `None` when the declaration has no body to
    /// insert into.
    pub insertion_byte: Option<usize>,
}

/// A type declaration together with the fields code generation can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeFields {
    pub declaration: TypeDeclaration,
    /// Every field accessors or a constructor may be generated for, in
    /// source order.
    pub fields: Vec<TypeMember>,
}

/// A member named on the way to a `.`, as `bar` and `baz` are in
/// `foo.bar.baz(1).`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberStep {
    pub name: String,
    /// How many arguments it is called with; `None` when it is not called.
    pub arguments: Option<usize>,
    /// What the function it is given returns, when the member's own type comes
    /// from that: `customer`'s type in `orders.map { it.customer }`. The core
    /// follows its `steps` before it asks for the member
    /// (`Extension::member_type`), so none are left then; it is `None` for a
    /// type that was not found.
    pub returns: Option<Box<ReceiverType>>,
    /// The values it is called with, first to last. Empty when they are not
    /// known, whatever `arguments` says.
    pub given: Vec<GivenValue>,
    /// It is written alone, as `create` is in `create().bar`: it may also be a
    /// [`FreeMember`] that extends no type.
    pub is_unqualified: bool,
    /// The type arguments written in the call, `Order` of
    /// `Reply.<Order>empty()`, as [`ReceiverType::type_name`] has them. Empty
    /// when there are none.
    pub type_arguments: Vec<String>,
    pub kind: StepKind,
}

/// What a [`MemberStep`] leads to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum StepKind {
    /// What the member has or, when it is called, gives.
    #[default]
    Member,
    /// It is no member but the call that created the value the steps start
    /// from, `Reply(order)`: its type is the same one with the type arguments
    /// that `given` tells. Where they do not, the type stays as it is.
    Creation,
    /// Not what the call gives but what it gives to a function it is called
    /// with: `order` of `orders.each(order -> ...)`.
    LambdaParameter(LambdaParameter),
    /// Not what the call gives but what `this` is in a function it is called
    /// with, the `function`th of `given`: `Order` in `edit { }` of
    /// `fun edit(change: Order.() -> Unit)`. No type for a function that
    /// changes nothing of `this`, as most do not.
    LambdaReceiver { function: usize },
    /// It has no name: the `index`th of the `count` values that a function
    /// takes which stands for a value of the type, an interface with one method
    /// to implement.
    ValueTaken { index: usize, count: usize },
    /// It has no name either: the nearest type that the one reached extends, or
    /// is, together with each of `others`, as of `if (isCard) Card() else Cash()`.
    /// One of them that is not found is as if it were not there.
    Common { others: Vec<ReceiverType> },
    /// It has no name either, and comes first: what `this` is in the function
    /// that starts at byte `at` of the source the step is written in
    /// (`Extension::this_in_function`). Each may depend on those around it, so
    /// the core asks for one at a time and once.
    This { at: usize },
}

impl StepKind {
    /// Whether it is told by the function that a call is given, rather than by
    /// what the call gives.
    pub fn is_of_function_given(&self) -> bool {
        matches!(self, Self::LambdaParameter(_) | Self::LambdaReceiver { .. })
    }
}

/// A parameter of a function that a member is called with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LambdaParameter {
    /// Which of [`MemberStep::given`] the function is.
    pub function: usize,
    /// Which of its parameters it is, and how many there are.
    pub index: usize,
    pub count: usize,
    /// The steps to follow in place of this one where no declaration of the
    /// member tells. `None` when there are none.
    pub otherwise: Option<Vec<MemberStep>>,
}

/// A function, a property or a type that a file declares outside of any type,
/// which the other files of the project can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreeMember {
    pub member: TypeMember,
    /// The names of the type it extends, whose values list it as if it were a
    /// member of theirs: the one `Extension::type_members` would know it by,
    /// then those a [`crate::TypeLibrary`] may. Empty when it extends none.
    pub extends: Vec<String>,
    /// The type it extends as it is written, and the type parameters of its own
    /// that may be in it, for [`crate::Extension::extending_member`].
    pub receiver: String,
    pub type_parameters: Vec<String>,
    /// What another file imports it by (`Extension::import_edit`).
    pub qualified_name: String,
    pub visibility: Visibility,
    /// The type it is written after, in full, `shop.Mappers` for
    /// `Mappers.toDto(order)`. Another file imports that one then, unless it has
    /// the member itself already. `None` for one that is written alone.
    pub holder: Option<String>,
}

/// Where a [`FreeMember`] can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Everywhere,
    /// In the files of its own package.
    Package,
    /// In the file that declares it.
    File,
    /// In files in another language than its own: Java's `OrdersKt`, for what
    /// `Orders.kt` declares outside of any type.
    OtherLanguages,
}

/// A place in a file where a name declared elsewhere may be written
/// (`Extension::name_site`), and the names the file has already.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameSite {
    /// The package the file is of.
    pub package: String,
    /// What the file imports and the types it declares, in full. A whole
    /// package is `shop.api.*`.
    pub known: Vec<String>,
    /// Nothing but a type fits.
    pub types_only: bool,
    /// What is written there is a new parameter, with its type after its name
    /// (`Extension::parameter_of_type`).
    pub is_parameter: bool,
}

impl NameSite {
    /// Whether the file can use `qualified_name` as it is.
    pub fn knows(&self, qualified_name: &str) -> bool {
        let (package, _) = split_name(qualified_name);
        package == self.package
            || self.known.iter().any(|known| known == qualified_name || known.strip_suffix(".*").is_some_and(|of| of == package))
    }

    /// Whether `name` stands for something in the file, so that nothing else of
    /// that name can be imported.
    pub fn has(&self, name: &str) -> bool {
        self.known.iter().any(|known| split_name(known).1 == name)
    }
}

/// The path of an `import` that is being written, with the caret at one of its
/// names (`Extension::import_site`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSite {
    /// The package or the type written before that name, in full and without the
    /// `.` between them. Empty at the first name.
    pub within: String,
    /// The byte the name starts at.
    pub start: usize,
    /// It imports what a type has, so a type is not the end of it (Java's
    /// `import static`).
    pub of_members: bool,
    /// What the last name is to be followed by, where that is not there yet.
    pub ending: &'static str,
}

/// What a package or a type has that the path of an import may go on with
/// ([`crate::TypeLibrary::importable`]).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Importable {
    pub name: String,
    pub kind: ImportableKind,
}

/// The first is meant where one name stands for two of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ImportableKind {
    Type,
    Package,
    /// A function or a property declared outside of any type.
    Function,
}

/// An `import` of a file (`Extension::written_imports`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenImport {
    /// The package, type or member it names, in full. Of a whole package or type
    /// that one, without the `*`.
    pub path: String,
    /// Where `path` is written, in bytes.
    pub range: std::ops::Range<usize>,
    pub is_whole: bool,
    pub kind: ImportKind,
    /// What makes it import the other kind of thing: a type rather than a
    /// member, or the other way round. `None` where nothing tells them apart.
    pub switch: Option<crate::SaveEdit>,
}

/// What an `import` may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportKind {
    /// A type.
    Type,
    /// What a type has without a value of it (Java's `import static`).
    StaticMember,
    /// Either, or what a file declares outside of any type.
    Any,
}

/// A name written alone where a type around it has no value, so that it cannot
/// be a member of one (`Extension::uses_in_static_code`): what Java's `static`
/// methods name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticUse {
    pub range: std::ops::Range<usize>,
    /// It is called, so a method is meant, else a field.
    pub is_called: bool,
    /// The types around it, the innermost first, as `Extension::type_members`
    /// knows them, each with whether there is a value of it there. The first
    /// that has a member of the name is the one meant.
    pub around: Vec<(String, bool)>,
}

/// A type that a file names (`Extension::types_in_use`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeInUse {
    pub range: std::ops::Range<usize>,
    /// It is in the body of a type of the file, so it may be one declared
    /// inside of what that extends.
    pub is_in_a_body: bool,
    /// It is called, so it may be a function too: `Column()` in Kotlin.
    pub is_called: bool,
}

/// The package of `qualified_name`, empty when it has none, and its own name.
pub fn split_name(qualified_name: &str) -> (&str, &str) {
    qualified_name.rsplit_once('.').unwrap_or(("", qualified_name))
}

/// What a call may be of: one of the methods `name` of a type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallTarget {
    /// The type, seen as [`MemberView::Constructors`] when the call creates a
    /// value of it.
    pub owner: ReceiverType,
    pub name: String,
    /// It is written alone, as `create` is in `create(1)`: it may also be a
    /// [`FreeMember`] that extends no type.
    pub is_unqualified: bool,
}

/// One of the values a member is called with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GivenValue {
    /// Where it is in the source the call is written in.
    pub range: std::ops::Range<usize>,
    pub is_function: bool,
    /// The parameter it is written for, where the call names it: `id` of
    /// Kotlin's `find(id = 1)`.
    pub name: Option<String>,
    /// Its type or, for a function, the type of what that returns. The core
    /// finds it (`Extension::argument_type`) only for a member that
    /// [`crate::TypeLibrary::depends_on_arguments`] or
    /// `Extension::member_depends_on_arguments` says needs it; `None` when it
    /// is not known.
    pub type_: Option<ReceiverType>,
    /// What `type_` extends or implements, the nearest first, each with its type
    /// arguments: `api.Named<shop.Order>` for a `Box<shop.Order>`. Found
    /// together with it.
    pub supertypes: Vec<String>,
}

/// What the receiver written before a `.` resolves to, or a member's type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiverType {
    /// The type, as `Extension::type_members`, `Extension::member_type` and
    /// `Extension::supertypes` know it. It may have type arguments
    /// (`Box<com.example.Order>`), which the extension names so that it
    /// understands them in whatever file declares the type: the core passes the
    /// name on as it is, and the answers have them in place of its parameters.
    pub type_name: String,
    /// The name the type's source file goes by: the type's own or, for one
    /// declared inside another, the outermost type's.
    pub source_name: String,
    pub view: MemberView,
    /// Declared in the source that was asked about, rather than in a project
    /// file named after `source_name`. A library's type that is written with
    /// types of that source (`List<Order>`) counts too: the extension that
    /// names it knows its members.
    pub in_this_file: bool,
    /// The names a [`crate::TypeLibrary`] may know the type by, the likeliest
    /// first, each with its type arguments. Empty for a type of the project.
    pub library_names: Vec<String>,
    /// The members to follow from this type to the receiver's own, first to
    /// last: `bar` for `foo.bar.`, when `type_name` is `foo`'s type. Each may
    /// be declared in another file, so the core asks for one at a time
    /// (`Extension::member_type`). Empty when `type_name` is the answer.
    pub steps: Vec<MemberStep>,
    /// A member's type that is the one of the value it is called on, which may
    /// extend `type_name`: what the methods of a builder return that others
    /// extend.
    pub is_the_receivers: bool,
    /// What the receiver is instead where `steps` lead nowhere. What a name
    /// written alone in a lambda is a member of depends on the function the
    /// lambda is given to: that function's `this`, else the type around.
    pub otherwise: Option<Box<ReceiverType>>,
    /// Of a supertype that only hands its methods on: the types whose methods
    /// it keeps to itself.
    pub excluded: Vec<ReceiverType>,
}

impl ReceiverType {
    /// Adds members to follow after those there are, whichever type is meant.
    pub fn follow_with(&mut self, steps: &[MemberStep]) {
        self.steps.extend_from_slice(steps);
        if let Some(otherwise) = &mut self.otherwise {
            otherwise.follow_with(steps);
        }
    }

    /// `all`, each to be meant where those before it lead nowhere. `None` when
    /// there are none.
    pub fn first_of(all: Vec<ReceiverType>) -> Option<ReceiverType> {
        let link = |otherwise: Option<ReceiverType>, mut first: ReceiverType| {
            let mut last = &mut first;
            while last.otherwise.is_some() {
                last = last.otherwise.as_mut().expect("looked at just now");
            }
            last.otherwise = otherwise.map(Box::new);
            Some(first)
        };
        all.into_iter().rev().fold(None, link)
    }

    /// This one, then what may be meant instead, each without the others.
    pub fn each(self) -> Vec<ReceiverType> {
        let mut all = Vec::new();
        let mut next = Some(self);
        while let Some(mut type_) = next {
            next = type_.otherwise.take().map(|otherwise| *otherwise);
            all.push(type_);
        }
        all
    }
}

/// One piece of code the user asked the editor to generate.
///
/// Borrows rather than owns: a request lives exactly as long as the one
/// `Extension::generate_code` call that answers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeGeneration<'a> {
    /// A getter and/or a setter per field. A read-only field never gets a
    /// setter.
    Accessors {
        fields: &'a [TypeMember],
        getters: bool,
        setters: bool,
    },
    /// A constructor assigning every field from a parameter.
    Constructor { type_name: &'a str, fields: &'a [TypeMember] },
    /// A string rendering of every field.
    ToString { type_name: &'a str, fields: &'a [TypeMember] },
    /// Value equality and a matching hash over every field.
    EqualsAndHashCode { type_name: &'a str, fields: &'a [TypeMember] },
    /// A stub overriding each method.
    Overrides { methods: &'a [TypeMember] },
}
