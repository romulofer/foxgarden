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
                    config.language_server_roots.insert(server.clone(), relative);
                }
                None => {
                    config.language_server_roots.remove(server);
                }
            },
            ServerRootChange::Reset(folder) => {
                if config.language_server_root(project_root) == *folder {
                    config.language_server_root = None;
                }
                let rooted_there: Vec<String> = config
                    .language_server_roots
                    .keys()
                    .filter(|id| config.language_server_root_for(project_root, id) == *folder)
                    .cloned()
                    .collect();
                for id in rooted_there {
                    config.language_server_roots.remove(&id);
                }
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
    /// Every server rooted at this folder back to where the others are: the
    /// shared root if this was not it, else the project root.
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
    /// The folder it is rooted at, when not the project root.
    pub root: Option<PathBuf>,
}

impl ServerRoots {
    /// The names of the servers rooted at `folder`.
    pub fn servers_at<'a>(&'a self, folder: &'a Path) -> impl Iterator<Item = &'a str> + 'a {
        self.servers
            .iter()
            .filter(move |server| server.root.as_deref() == Some(folder))
            .map(|server| server.name.as_str())
    }

    /// Whether some server is rooted at `folder`, or every server without a
    /// root of its own would be.
    pub fn is_root(&self, folder: &Path) -> bool {
        self.shared.as_deref() == Some(folder) || self.servers_at(folder).next().is_some()
    }

    /// Whether every server is rooted at `folder`.
    pub fn all_at(&self, folder: &Path) -> bool {
        !self.servers.is_empty() && self.servers.iter().all(|server| server.root.as_deref() == Some(folder))
    }
}

/// Each server's root for the open project, read from its
/// `.foxgarden/project.json` once per project rather than every frame.
#[derive(Default)]
pub(super) struct ServerRootCache {
    project: Option<PathBuf>,
    /// By server id: the root, and the root with symlinks resolved.
    pub(super) roots: HashMap<String, (PathBuf, PathBuf)>,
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
            let root = config.language_server_root_for(project_root, &server.id);
            let canonical = root.canonicalize().unwrap_or_else(|_| root.clone());
            servers.push(ServerRoot {
                id: server.id.clone(),
                name: server.display_name.clone(),
                root: (root != project_root).then(|| root.clone()),
            });
            self.roots.insert(server.id.clone(), (root, canonical));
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
