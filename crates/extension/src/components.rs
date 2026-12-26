//! What a project is put together from by its framework: the parts it makes, and
//! which of them goes where. An extension tells what each file declares, by the
//! names written there; what fits what is found here, once all files are read,
//! as the files that need something do not say who gives it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use crate::LocalizedText;

/// That an extension finds components in some languages, and what its framework
/// calls them all together ("Spring Beans").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComponentMapContribution {
    pub language_ids: Vec<String>,
    pub name: Vec<LocalizedText>,
}

/// A type as a file names it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct NamedType {
    /// The full names it may have by the file's imports, likeliest first.
    pub names: Vec<String>,
    /// Its type arguments, as written.
    pub arguments: Vec<String>,
}

impl NamedType {
    /// Its name without the package, and its arguments.
    pub fn shown(&self) -> String {
        let name = self.names.first().map_or("", |name| name.rsplit('.').next().unwrap_or(name));
        if self.arguments.is_empty() { name.to_string() } else { format!("{name}<{}>", self.arguments.join(", ")) }
    }
}

/// One thing the framework makes and hands to those that need it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Component {
    /// What it is asked for by, where the type is not enough.
    pub name: String,
    /// How it is declared: `@Service`.
    pub kind: String,
    pub type_: NamedType,
    /// Byte offset of its name in the file.
    pub at: usize,
    /// Taken before the others of a type that several have.
    pub is_preferred: bool,
    pub needs: Vec<ComponentNeed>,
    /// Where not empty, it is a component only if one of these types is a marker
    /// (`DeclaredType::is_marker`), which this file does not tell.
    pub marked_by: Vec<NamedType>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ComponentNeed {
    pub type_: NamedType,
    /// The name it is asked for by.
    pub asked_name: Option<String>,
    /// What the parameter or field is called.
    pub label: String,
    /// Whether it takes every one of the type.
    pub takes_all: bool,
    /// Byte offset in the file.
    pub at: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeclaredType {
    pub qualified_name: String,
    pub parents: Vec<NamedType>,
    /// Whether what is declared with it is a component: an annotation that
    /// stands for `@Component`. One with such a parent is a marker too.
    pub is_marker: bool,
}

/// What one file declares.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileComponents {
    pub components: Vec<Component>,
    pub types: Vec<DeclaredType>,
}

/// The components of a project and what each is given.
#[derive(Debug, Default)]
pub struct ComponentMap {
    pub components: Vec<(PathBuf, Component)>,
    /// For each component, for each of its needs: the components that are given.
    /// None where it comes from a library; several, unless the need takes all,
    /// where the sources do not say which.
    pub given: Vec<Vec<Vec<usize>>>,
}

impl ComponentMap {
    /// Puts together what the files of a project declare.
    pub fn new(files: Vec<(PathBuf, FileComponents)>) -> Self {
        let mut types = HashMap::new();
        let mut components = Vec::new();
        for (path, file) in files {
            types.extend(file.types.into_iter().map(|type_| (type_.qualified_name.clone(), type_)));
            components.extend(file.components.into_iter().map(|component| (path.clone(), component)));
        }
        let types = Types(types);
        components.retain(|(_, component)| {
            component.marked_by.is_empty() || component.marked_by.iter().any(|mark| types.is_marker(mark))
        });

        // What each may be given as: its own type and all above it.
        let mut by_type: HashMap<String, Vec<(usize, Vec<String>)>> = HashMap::new();
        for (index, (_, component)) in components.iter().enumerate() {
            for (name, arguments) in types.all_of(&component.type_) {
                by_type.entry(name).or_default().push((index, arguments));
            }
        }
        let given = components
            .iter()
            .enumerate()
            .map(|(index, (_, component))| {
                component.needs.iter().map(|need| given_to(index, need, &components, &types, &by_type)).collect()
            })
            .collect();
        Self { components, given }
    }

    /// Which components are given the one at `index`.
    pub fn users_of(&self, index: usize) -> Vec<usize> {
        let uses = |needs: &Vec<Vec<usize>>| needs.iter().any(|given| given.contains(&index));
        (0..self.components.len()).filter(|user| uses(&self.given[*user])).collect()
    }
}

fn given_to(
    index: usize,
    need: &ComponentNeed,
    components: &[(PathBuf, Component)],
    types: &Types,
    by_type: &HashMap<String, Vec<(usize, Vec<String>)>>,
) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    for name in types.keys(&need.type_) {
        for (candidate, arguments) in by_type.get(&name).into_iter().flatten() {
            // It is not given itself.
            if *candidate != index && !found.contains(candidate) && arguments_fit(arguments, &need.type_.arguments) {
                found.push(*candidate);
            }
        }
    }
    found.sort_unstable();
    let narrowed = |keep: &dyn Fn(&Component) -> bool| -> Option<Vec<usize>> {
        let kept: Vec<usize> = found.iter().copied().filter(|candidate| keep(&components[*candidate].1)).collect();
        (!kept.is_empty()).then_some(kept)
    };
    if let Some(asked) = &need.asked_name
        && let Some(named) = narrowed(&|component| component.name == *asked)
    {
        return named;
    }
    if need.takes_all || found.len() < 2 {
        return found;
    }
    narrowed(&|component| component.is_preferred)
        .filter(|preferred| preferred.len() == 1)
        .or_else(|| narrowed(&|component| component.name == need.label))
        .unwrap_or(found)
}

/// Whether a type with the arguments `given` goes where `needed` are written.
/// A type parameter, which only its declaration would tell the value of, fits
/// anything; so does a type without arguments.
fn arguments_fit(given: &[String], needed: &[String]) -> bool {
    let is_open = |argument: &str| {
        argument.contains(['?', '*', '<', ' ']) || argument.chars().all(|c| c.is_uppercase() || c.is_ascii_digit())
    };
    let simple = |argument: &str| argument.rsplit('.').next().unwrap_or(argument).to_string();
    given.len() != needed.len()
        || given.iter().zip(needed).all(|(given, needed)| {
            is_open(given) || is_open(needed) || simple(given) == simple(needed)
        })
}

/// The project's own, by their full names.
struct Types(HashMap<String, DeclaredType>);

impl Types {
    fn known(&self, type_: &NamedType) -> Option<&DeclaredType> {
        type_.names.iter().find_map(|name| self.0.get(name))
    }

    /// What `type_` is found under: its full name where it is the project's, else
    /// every one it may have, as only a library knows which.
    fn keys(&self, type_: &NamedType) -> Vec<String> {
        self.known(type_).map_or_else(|| type_.names.clone(), |known| vec![known.qualified_name.clone()])
    }

    /// `type_` and all it is by its declaration, with the arguments of each.
    fn all_of(&self, type_: &NamedType) -> Vec<(String, Vec<String>)> {
        let mut all = Vec::new();
        let mut seen = HashSet::new();
        let mut left = vec![type_];
        while let Some(type_) = left.pop() {
            for key in self.keys(type_) {
                if seen.insert(key.clone()) {
                    all.push((key, type_.arguments.clone()));
                }
            }
            if let Some(known) = self.known(type_) {
                left.extend(known.parents.iter().filter(|parent| !self.keys(parent).iter().all(|key| seen.contains(key))));
            }
        }
        all
    }

    fn is_marker(&self, type_: &NamedType) -> bool {
        self.all_of(type_).iter().any(|(name, _)| self.0.get(name).is_some_and(|known| known.is_marker))
    }
}

#[cfg(test)]
#[path = "components_test.rs"]
mod components_test;
