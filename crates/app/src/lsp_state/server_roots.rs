//! Which folder each language server is started on.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use fg_extension::Registry;

use super::LspState;

impl LspState {
    /// Applies `change` to the servers' roots, saved in the project's
    /// `.foxgarden/project.json`. The next `sync` restarts every server whose
    /// root moved, since the root is part of its configuration.
    pub fn set_server_root(&mut self, project_root: &Path, change: &ServerRootChange) -> std::io::Result<()> {
        let mut config = fg_core::load_project_config(project_root);
        match change {
            ServerRootChange::All(folder) => {
                config.language_server_root = fg_core::relative_language_server_root(project_root, folder);
            }
            ServerRootChange::One { server, folder } => match fg_core::relative_language_server_root(project_root, folder) {
                Some(relative) => {
                    config.language_server_roots.insert(server.clone(), vec![relative]);
                }
                None => {
                    config.language_server_roots.remove(server);
                }
            },
            ServerRootChange::Also { server, folder } => {
                let mut roots = config.language_server_roots_for(project_root, server);
                // One within another would have two servers for the same files.
                roots.retain(|root| !root.starts_with(folder) && !folder.starts_with(root));
                roots.push(folder.clone());
                let relative = |root: &PathBuf| fg_core::relative_language_server_root(project_root, root);
                config.language_server_roots.insert(server.clone(), roots.iter().filter_map(relative).collect());
            }
            ServerRootChange::Reset(folder) => {
                if config.language_server_root(project_root) == *folder {
                    config.language_server_root = None;
                }
                let is_there = |relative: &String| project_root.join(relative) == *folder;
                config.language_server_roots.retain(|_, roots| {
                    roots.retain(|root| !is_there(root));
                    !roots.is_empty()
                });
            }
        }
        fg_core::save_project_config(project_root, &config)?;
        self.server_root.forget();
        Ok(())
    }
}

/// A change the project tree asks for (`LspState::set_server_root`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerRootChange {
    /// Every server without a root of its own to this folder.
    All(PathBuf),
    /// The server with this id to this folder, whatever the others use.
    One { server: String, folder: PathBuf },
    /// The server with this id to this folder besides those it is rooted at.
    Also { server: String, folder: PathBuf },
    /// No server rooted at this folder any more. One without another root of
    /// its own goes back to where the others are: the shared root if this was
    /// not it, else the project root.
    Reset(PathBuf),
}

/// Where the registered servers are rooted, for the project tree.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerRoots {
    /// The root shared by every server without one of its own, when not the
    /// project root.
    pub shared: Option<PathBuf>,
    /// Every registered server, by display name.
    pub servers: Vec<ServerRoot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerRoot {
    pub id: String,
    pub name: String,
    /// The folders it is rooted at; empty for the project root.
    pub roots: Vec<PathBuf>,
}

impl ServerRoot {
    pub fn is_at(&self, folder: &Path) -> bool {
        self.roots.iter().any(|root| root == folder)
    }
}

impl ServerRoots {
    /// The names of the servers rooted at `folder`.
    pub fn servers_at<'a>(&'a self, folder: &'a Path) -> impl Iterator<Item = &'a str> + 'a {
        self.servers
            .iter()
            .filter(move |server| server.is_at(folder))
            .map(|server| server.name.as_str())
    }

    /// Whether some server is rooted at `folder`, or every server without a
    /// root of its own would be.
    pub fn is_root(&self, folder: &Path) -> bool {
        self.shared.as_deref() == Some(folder) || self.servers_at(folder).next().is_some()
    }

    /// Whether every server is rooted at `folder`.
    pub fn all_at(&self, folder: &Path) -> bool {
        !self.servers.is_empty() && self.servers.iter().all(|server| server.is_at(folder))
    }
}

/// A folder a server is started on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ServedRoot {
    /// What `LspState::servers` has the server under that runs on it.
    pub(super) key: String,
    /// What tells it from the server's others, after its name; `None` for the
    /// only one.
    pub(super) label: Option<String>,
    pub(super) path: PathBuf,
    /// `path` with symlinks resolved.
    pub(super) canonical: PathBuf,
}

impl ServedRoot {
    pub(super) fn holds(&self, path: &Path) -> bool {
        path.starts_with(&self.path) || path.starts_with(&self.canonical)
    }
}

/// Between a server's id and its root in the key of each root after the first,
/// which has the id alone.
pub(super) const ROOT_MARK: &str = " @ ";

/// Which server of `server_id` a file at `path` is for: the one on the root that
/// holds it, the first for a file outside of all.
pub(super) fn key_for<'a>(roots: &'a HashMap<String, Vec<ServedRoot>>, server_id: &'a str, path: &Path) -> &'a str {
    let holding = roots.get(server_id).into_iter().flatten().find(|root| root.holds(path));
    holding.map_or(server_id, |root| root.key.as_str())
}

/// Each server's roots for the open project, read from its
/// `.foxgarden/project.json` once per project rather than every frame.
#[derive(Default)]
pub(super) struct ServerRootCache {
    project: Option<PathBuf>,
    /// By server id, at least one each.
    pub(super) roots: HashMap<String, Vec<ServedRoot>>,
    pub(super) view: ServerRoots,
}

impl ServerRootCache {
    pub(super) fn refresh(&mut self, project_root: &Path, registry: &Registry) {
        if self.project.as_deref() == Some(project_root) {
            return;
        }
        let config = fg_core::load_project_config(project_root);
        self.roots.clear();
        let mut servers = Vec::new();
        for server in registry.language_servers() {
            let roots = config.language_server_roots_for(project_root, &server.id);
            let has_several = roots.len() > 1;
            let served = |(index, path): (usize, &PathBuf)| {
                let relative = fg_core::relative_language_server_root(project_root, path).unwrap_or_default();
                ServedRoot {
                    key: if index == 0 { server.id.clone() } else { format!("{}{ROOT_MARK}{relative}", server.id) },
                    label: has_several.then_some(relative),
                    canonical: fg_extension::real_path(path).unwrap_or_else(|_| path.clone()),
                    path: path.clone(),
                }
            };
            self.roots.insert(server.id.clone(), roots.iter().enumerate().map(served).collect());
            servers.push(ServerRoot {
                id: server.id.clone(),
                name: server.display_name.clone(),
                roots: roots.into_iter().filter(|root| root != project_root).collect(),
            });
        }
        servers.sort_by(|a, b| a.name.cmp(&b.name));
        let shared = config.language_server_root(project_root);
        self.view = ServerRoots {
            shared: (shared != project_root).then_some(shared),
            servers,
        };
        self.project = Some(project_root.to_path_buf());
    }

    fn forget(&mut self) {
        self.project = None;
    }
}
