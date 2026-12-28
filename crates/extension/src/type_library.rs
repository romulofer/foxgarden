//! The types a project uses but does not declare: its language's own and those
//! of its dependencies. Their sources are not in the project, so what they hold
//! is not read off a tree as `code_model` does but told by the extension, from
//! whatever its toolchain keeps of them.

use crate::{FreeMember, Importable, MemberKind, MemberStep, MemberView, TypeMember};

/// The library types of one project ([`crate::Extension::type_library`]).
///
/// A type is named as in [`crate::ReceiverType::library_names`], its type
/// arguments included: the answers have them in place of its parameters. Asked
/// on the UI thread, for one `.` typed.
pub trait TypeLibrary: Send + Sync {
    fn has_type(&self, type_name: &str) -> bool;

    /// The members of `type_name` as `view` sees them, inherited ones included.
    /// `None` when there is no such type here.
    fn members(&self, language_id: &str, type_name: &str, view: MemberView) -> Option<Vec<TypeMember>>;

    /// The methods `name` of `type_name` as `view` sees them, every overload:
    /// [`Self::members`] may keep one of those that read the same in a list.
    fn overloads(&self, language_id: &str, type_name: &str, view: MemberView, name: &str) -> Vec<TypeMember> {
        let members = self.members(language_id, type_name, view).unwrap_or_default();
        members.into_iter().filter(|member| member.kind == MemberKind::Method && member.name == name).collect()
    }

    /// The type of the member `step` of `type_name`, declared there or
    /// inherited, as [`crate::Extension::written_type`] reads it, and how it is
    /// seen: a type declared inside another is a step too. `None` when there is
    /// no such member, or its type is not told.
    fn member_type(&self, language_id: &str, type_name: &str, step: &MemberStep) -> Option<(String, MemberView)>;

    /// `type_name` and every type it extends or implements, the nearest first,
    /// each named as the library does. For the project's functions that extend
    /// one of them ([`crate::FreeMember`]).
    fn type_and_supertypes(&self, _language_id: &str, type_name: &str) -> Vec<String> {
        vec![type_name.to_string()]
    }

    /// The functions and properties a library declares outside of any type for
    /// the values of `type_name`, or of a type it extends, and that a file in
    /// `language_id` has to import: those called `name`, or all for `None`,
    /// each with the type it extends. The nearest type's come first.
    ///
    /// A [`MemberStep`] whose `name` is the `qualified_name` of one stands for
    /// it in [`Self::member_type`] and [`Self::depends_on_arguments`].
    fn extending(&self, _language_id: &str, _type_name: &str, _name: Option<&str>) -> Vec<FreeMember> {
        Vec::new()
    }

    /// What the type `declaring`, or one it extends, declares for the values of
    /// `type_name`, which only have it where `this` is a `declaring`: those
    /// called `name`, or all for `None`. Their `qualified_name` serves as a
    /// step's as in [`Self::extending`].
    fn member_extensions(&self, _language_id: &str, _declaring: &str, _type_name: &str, _name: Option<&str>) -> Vec<FreeMember> {
        Vec::new()
    }

    /// Whether `name`, in full, stands for a type, one that `has_type` does not
    /// know as it is another name for that included.
    fn has_type_name(&self, name: &str) -> bool {
        self.has_type(name)
    }

    /// Whether it has any type in the package `name`. A file that imports one it
    /// does not know may have any name from there.
    fn has_package(&self, _name: &str) -> bool {
        false
    }

    /// Whether `owner`, a package or a type, is known here and can have nothing that
    /// is not: Java's `java.util` is the JDK's alone, whatever libraries a project
    /// has.
    fn has_all_of(&self, _owner: &str) -> bool {
        false
    }

    /// Whether a library declares a function or a property `name`, in full, outside
    /// of any type that a file in `language_id` can import. Those that
    /// [`Self::importable`] leaves out as nobody should start to use them count.
    fn has_function(&self, _language_id: &str, _name: &str) -> bool {
        false
    }

    /// What a file in `language_id` may import from `within`, a package or a type
    /// in full: the packages, the types and the functions declared right in it.
    /// The outermost packages for "". Asked when a list of them is opened.
    fn importable(&self, _language_id: &str, _within: &str) -> Vec<Importable> {
        Vec::new()
    }

    /// The types, and the functions called on nothing or on a type
    /// ([`FreeMember::holder`]), that a file in
    /// `language_id` can use and whose names fit `typed` ([`crate::match_name`]),
    /// its first letter as written. The best `limit` of them, best first; those
    /// hardly meant are `is_common`, which lists them after all others. Asked
    /// for each letter typed.
    fn names(&self, _language_id: &str, _typed: &str, _limit: usize) -> Vec<FreeMember> {
        Vec::new()
    }

    /// Whether [`Self::member_type`] tells more once `step.given` has the types
    /// of the values it is called with, as for Java's `List.of(order)`. They
    /// are not looked for otherwise.
    fn depends_on_arguments(&self, _language_id: &str, _type_name: &str, _step: &MemberStep) -> bool {
        false
    }
}
