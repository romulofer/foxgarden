//! Renaming a type in a whole project, by the first extension that knows one at
//! the place asked about.

use fg_extension::{TypeRename, TypeRenameError, TypeRenameRequest};

use crate::providers::providers;

/// What changes when the type named there gets another name
/// (`Extension::rename_type`). Parses many files, so not for the UI thread.
pub fn rename_type(request: TypeRenameRequest) -> Option<Result<TypeRename, TypeRenameError>> {
    providers().extensions.iter().find_map(|extension| extension.rename_type(request))
}
