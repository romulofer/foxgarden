//! Whole-project scan for the HTTP route map — reads and
//! throwaway-parses every file some extension finds routes in, and collects
//! whatever `syntax::http_routes` reports for it. Which files those are is
//! the registry's answer (`Registry::has_http_routes`), so this scan names
//! no language and no framework of its own. Not `codegen.rs`: that file is
//! its own cohesive "code generation" concern this scan doesn't belong in —
//! it doesn't generate anything, and shares no logic with those functions
//! beyond the same recursive-tree-walk shape `go_to_file.rs`'s `all_files`
//! uses.

use std::collections::HashMap;
use std::path::PathBuf;

use fg_core::{FileNode, Language};
use fg_extension::Registry;
use syntax::HttpRoute;

use crate::file_scan::{ScanCache, files_in, scan};

/// The routes of each file, kept from one opening of the popup to the next: a
/// real project was slow to open it a second time without.
pub type RouteCache = ScanCache<Vec<HttpRoute>>;

/// Every HTTP route declared in `files` (see [`route_files`]), each with the
/// path of its file, which the jump to it needs.
pub fn scan_project_routes_cached(files: &[(PathBuf, Language)], cache: &mut RouteCache) -> Vec<(PathBuf, HttpRoute)> {
    let found = scan(files, &HashMap::new(), cache, |_, tree, source, language| syntax::http_routes(tree, source, language));
    found.into_iter().flat_map(|(path, routes)| routes.into_iter().map(move |route| (path.clone(), route))).collect()
}

/// The files under `root` in a language some extension finds HTTP routes in.
pub fn route_files(root: &FileNode, languages: &Registry) -> Vec<(PathBuf, Language)> {
    files_in(root, languages, |language| languages.has_http_routes(language))
}

#[cfg(test)]
#[path = "route_scan_test.rs"]
mod route_scan_test;
