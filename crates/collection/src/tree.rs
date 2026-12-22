//! A collection folder on disk: what it holds, in Bruno's order, and the changes to it.
//!
//! The layout is Bruno's: `opencollection.yml` at the root, a folder per folder (with its
//! `folder.yml`), a `.yml` file per request and the environments in `environments/`. Every file
//! is read once when the collection opens; afterwards only the files that change are written,
//! and only if the file on disk is still the one that was read.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use crate::convert;
use crate::model::{CollectionInfo, Environment, Folder, Request};
use crate::yaml::{self, Value, emit};

pub const ROOT_FILE: &str = "opencollection.yml";
pub const FOLDER_FILE: &str = "folder.yml";
pub const ENV_DIR: &str = "environments";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0} is not a collection: it has no opencollection.yml")]
    NotACollection(PathBuf),
    /// A collection in Bruno's old `.bru` format. Bruno migrates it to YAML.
    #[error("{0} is a collection in Bruno's old .bru format")]
    Legacy(PathBuf),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path}: {message}")]
    Yaml { path: PathBuf, message: String },
    /// The file changed on disk after it was read: saving would lose those changes.
    #[error("{0} was changed by another program")]
    Conflict(PathBuf),
    #[error("{0} already exists")]
    Exists(PathBuf),
    #[error("{0} is not a valid name")]
    BadName(String),
}

impl Error {
    fn io(path: &Path, source: std::io::Error) -> Self {
        Self::Io {
            path: path.to_owned(),
            source,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// A file as it was read: its text (to know whether it changed) and its document (to write it
/// back keeping what ThunderAPI doesn't know).
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub text: String,
    pub value: Value,
}

impl Doc {
    fn read(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
        let value = yaml::parse(&text).map_err(|e| Error::Yaml {
            path: path.to_owned(),
            message: e.0,
        })?;
        Ok(Self { text, value })
    }
}

// A tree has few nodes: the size of each matters less than reading them simply.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Folder {
        folder: Folder,
        /// `folder.yml`; folders without one are folders all the same.
        doc: Option<Doc>,
        children: Vec<Node>,
    },
    Request {
        request: Box<Request>,
        doc: Doc,
    },
    /// gRPC and other items: shown, kept, not edited.
    Other {
        kind: String,
        doc: Doc,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Path relative to the collection, with `/`: its identity (`users/get-user.yml`).
    pub id: String,
    pub name: String,
    pub kind: NodeKind,
}

impl Node {
    pub fn is_folder(&self) -> bool {
        matches!(self.kind, NodeKind::Folder { .. })
    }

    pub fn seq(&self) -> Option<f64> {
        match &self.kind {
            NodeKind::Folder { folder, .. } => folder.seq,
            NodeKind::Request { request, .. } => request.seq,
            NodeKind::Other { doc, .. } => doc
                .value
                .get("info")
                .and_then(|i| i.get("seq"))
                .and_then(Value::as_f64),
        }
    }

    pub fn children(&self) -> &[Node] {
        match &self.kind {
            NodeKind::Folder { children, .. } => children,
            _ => &[],
        }
    }

    pub fn request(&self) -> Option<&Request> {
        match &self.kind {
            NodeKind::Request { request, .. } => Some(request),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnvFile {
    /// File name in `environments/`.
    pub file: String,
    pub env: Environment,
    pub doc: Doc,
}

/// A file that couldn't be read; the rest of the collection opens anyway.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub path: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Collection {
    pub root: PathBuf,
    pub info: CollectionInfo,
    pub doc: Doc,
    pub items: Vec<Node>,
    pub environments: Vec<EnvFile>,
    /// Variables of the `.env` file at the root, for `{{process.env.NAME}}`.
    pub dotenv: Vec<(String, String)>,
    pub problems: Vec<Problem>,
}

/// Whether the folder holds a collection, an old `.bru` one, or neither.
pub fn detect(root: &Path) -> Result<()> {
    if root.join(ROOT_FILE).is_file() {
        return Ok(());
    }
    let legacy = root.join("bruno.json").is_file()
        || std::fs::read_dir(root)
            .map(|dir| {
                dir.flatten()
                    .any(|e| e.path().extension().is_some_and(|x| x == "bru"))
            })
            .unwrap_or(false);
    if legacy {
        Err(Error::Legacy(root.to_owned()))
    } else {
        Err(Error::NotACollection(root.to_owned()))
    }
}

impl Collection {
    /// Reads the whole collection.
    pub fn open(root: &Path) -> Result<Self> {
        detect(root)?;
        let root_file = root.join(ROOT_FILE);
        let doc = Doc::read(&root_file)?;
        let info = convert::read_collection(&doc.value);
        let mut problems = Vec::new();
        let mut ignore: Vec<String> = vec!["node_modules".into(), ".git".into()];
        ignore.extend(info.ignore.iter().cloned());
        let items = read_dir(root, root, "", &ignore, &mut problems);
        let environments = read_environments(root, &mut problems);
        let dotenv = std::fs::read_to_string(root.join(".env"))
            .map(|t| parse_dotenv(&t))
            .unwrap_or_default();
        Ok(Self {
            root: root.to_owned(),
            info,
            doc,
            items,
            environments,
            dotenv,
            problems,
        })
    }

    pub fn name(&self) -> &str {
        &self.info.name
    }

    /// The node with this id.
    pub fn find(&self, id: &str) -> Option<&Node> {
        find_in(&self.items, id)
    }

    pub fn find_mut(&mut self, id: &str) -> Option<&mut Node> {
        find_in_mut(&mut self.items, id)
    }

    /// The folders from the root down to the item (not included).
    pub fn ancestors(&self, id: &str) -> Vec<&Node> {
        let mut out = Vec::new();
        let mut level = &self.items;
        let parts: Vec<&str> = id.split('/').collect();
        for depth in 1..parts.len() {
            let folder_id = parts[..depth].join("/");
            match level.iter().find(|n| n.id == folder_id) {
                Some(node) => {
                    out.push(node);
                    level = match &node.kind {
                        NodeKind::Folder { children, .. } => children,
                        _ => break,
                    };
                }
                None => break,
            }
        }
        out
    }

    /// Every request, depth first, in the collection's order.
    pub fn requests(&self) -> Vec<&Node> {
        let mut out = Vec::new();
        walk(&self.items, &mut |n| {
            if n.request().is_some() {
                out.push(n);
            }
        });
        out
    }

    /// Requests under a folder (`""`, the whole collection), in order.
    pub fn requests_under(&self, folder: &str) -> Vec<&Node> {
        if folder.is_empty() {
            return self.requests();
        }
        let mut out = Vec::new();
        if let Some(node) = self.find(folder) {
            walk(node.children(), &mut |n| {
                if n.request().is_some() {
                    out.push(n);
                }
            });
        }
        out
    }

    pub fn path_of(&self, id: &str) -> PathBuf {
        let mut path = self.root.clone();
        for part in id.split('/').filter(|p| !p.is_empty()) {
            path.push(part);
        }
        path
    }

    pub fn environment(&self, name: &str) -> Option<&Environment> {
        self.environments
            .iter()
            .find(|e| e.env.name == name)
            .map(|e| &e.env)
    }

    // ------------------------------------------------------------ saving

    /// Writes a request. Returns whether the file changed.
    pub fn save_request(&mut self, id: &str, request: Request) -> Result<bool> {
        let path = self.path_of(id);
        let node = self
            .find_mut(id)
            .ok_or_else(|| Error::io(&path, not_found()))?;
        let NodeKind::Request {
            request: current,
            doc,
        } = &mut node.kind
        else {
            return Err(Error::io(&path, not_found()));
        };
        let value = convert::write_request(&request, Some(&doc.value));
        let changed = write_doc(&path, doc, value)?;
        node.name = request.name.clone();
        **current = request;
        Ok(changed)
    }

    pub fn save_folder(&mut self, id: &str, folder: Folder) -> Result<bool> {
        let path = self.path_of(id).join(FOLDER_FILE);
        let node = self
            .find_mut(id)
            .ok_or_else(|| Error::io(&path, not_found()))?;
        let NodeKind::Folder {
            folder: current,
            doc,
            ..
        } = &mut node.kind
        else {
            return Err(Error::io(&path, not_found()));
        };
        let original = doc.as_ref().map(|d| d.value.clone());
        let value = convert::write_folder(&folder, original.as_ref());
        let mut slot = doc.take().unwrap_or(Doc {
            text: String::new(),
            value: Value::map(),
        });
        let result = write_doc(&path, &mut slot, value);
        *doc = Some(slot);
        let changed = result?;
        node.name = folder.name.clone();
        *current = folder;
        Ok(changed)
    }

    pub fn save_info(&mut self, info: CollectionInfo) -> Result<bool> {
        let path = self.root.join(ROOT_FILE);
        let value = convert::write_collection(&info, Some(&self.doc.value));
        let changed = write_doc(&path, &mut self.doc, value)?;
        self.info = info;
        Ok(changed)
    }

    /// Saves an environment; a new name renames its file.
    pub fn save_environment(&mut self, old_name: &str, env: Environment) -> Result<bool> {
        let dir = self.root.join(ENV_DIR);
        let file = format!(
            "{}.yml",
            sanitize(&env.name).ok_or_else(|| Error::BadName(env.name.clone()))?
        );
        match self
            .environments
            .iter()
            .position(|e| e.env.name == old_name)
        {
            Some(i) => {
                let entry = &mut self.environments[i];
                let old_path = dir.join(&entry.file);
                let new_path = dir.join(&file);
                if entry.file != file {
                    if new_path.exists() && !same_file(&old_path, &new_path) {
                        return Err(Error::Exists(new_path));
                    }
                    check_unchanged(&old_path, &entry.doc)?;
                    std::fs::rename(&old_path, &new_path).map_err(|e| Error::io(&old_path, e))?;
                    entry.file = file;
                }
                let value = convert::write_environment(&env, Some(&entry.doc.value));
                let changed = write_doc(&new_path, &mut entry.doc, value)?;
                entry.env = env;
                Ok(changed)
            }
            None => {
                std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
                let path = dir.join(&file);
                if path.exists() {
                    return Err(Error::Exists(path));
                }
                let mut doc = Doc {
                    text: String::new(),
                    value: Value::map(),
                };
                write_doc(&path, &mut doc, convert::write_environment(&env, None))?;
                self.environments.push(EnvFile { file, env, doc });
                self.environments
                    .sort_by(|a, b| natural(&a.env.name, &b.env.name));
                Ok(true)
            }
        }
    }

    pub fn delete_environment(&mut self, name: &str) -> Result<()> {
        if let Some(i) = self.environments.iter().position(|e| e.env.name == name) {
            let path = self.root.join(ENV_DIR).join(&self.environments[i].file);
            std::fs::remove_file(&path).map_err(|e| Error::io(&path, e))?;
            self.environments.remove(i);
        }
        Ok(())
    }

    /// Creates a request in a folder (`""`, the root). Returns its id.
    pub fn create_request(&mut self, parent: &str, mut request: Request) -> Result<String> {
        let stem = sanitize(&request.name).ok_or_else(|| Error::BadName(request.name.clone()))?;
        let id = join_id(parent, &format!("{stem}.yml"));
        let path = self.path_of(&id);
        if path.exists() {
            return Err(Error::Exists(path));
        }
        if request.seq.is_none() {
            let siblings = self.children_of(parent);
            let last = siblings
                .iter()
                .filter(|n| !n.is_folder())
                .filter_map(Node::seq)
                .fold(0.0_f64, f64::max);
            request.seq = Some(last.floor() + 1.0);
        }
        let mut doc = Doc {
            text: String::new(),
            value: Value::map(),
        };
        write_doc(&path, &mut doc, convert::write_request(&request, None))?;
        let node = Node {
            id: id.clone(),
            name: request.name.clone(),
            kind: NodeKind::Request {
                request: Box::new(request),
                doc,
            },
        };
        self.insert(parent, node);
        Ok(id)
    }

    pub fn create_folder(&mut self, parent: &str, name: &str) -> Result<String> {
        let dir_name = sanitize(name).ok_or_else(|| Error::BadName(name.to_owned()))?;
        let id = join_id(parent, &dir_name);
        let path = self.path_of(&id);
        if path.exists() {
            return Err(Error::Exists(path));
        }
        std::fs::create_dir_all(&path).map_err(|e| Error::io(&path, e))?;
        let siblings = self.children_of(parent);
        let seq = siblings.iter().filter(|n| n.is_folder()).count() as f64 + 1.0;
        let folder = Folder {
            name: name.to_owned(),
            seq: Some(seq),
            ..Folder::default()
        };
        let mut doc = Doc {
            text: String::new(),
            value: Value::map(),
        };
        write_doc(
            &path.join(FOLDER_FILE),
            &mut doc,
            convert::write_folder(&folder, None),
        )?;
        let node = Node {
            id: id.clone(),
            name: name.to_owned(),
            kind: NodeKind::Folder {
                folder,
                doc: Some(doc),
                children: Vec::new(),
            },
        };
        self.insert(parent, node);
        Ok(id)
    }

    /// Renames a request or folder: its name and its file or folder on disk. Returns the new id.
    pub fn rename(&mut self, id: &str, name: &str) -> Result<String> {
        let stem = sanitize(name).ok_or_else(|| Error::BadName(name.to_owned()))?;
        let node = self
            .find(id)
            .cloned()
            .ok_or_else(|| Error::io(&self.path_of(id), not_found()))?;
        let parent = parent_id(id);
        let new_leaf = if node.is_folder() {
            stem
        } else {
            format!("{stem}.yml")
        };
        let new_id = join_id(&parent, &new_leaf);
        let old_path = self.path_of(id);
        let new_path = self.path_of(&new_id);
        if new_id != id {
            if new_path.exists() && !same_file(&old_path, &new_path) {
                return Err(Error::Exists(new_path));
            }
            std::fs::rename(&old_path, &new_path).map_err(|e| Error::io(&old_path, e))?;
        }
        // The node and its children take their new ids, then its name is saved.
        if let Some(n) = self.find_mut(id) {
            rebase(n, id, &new_id);
        }
        match &node.kind {
            NodeKind::Folder { folder, .. } => {
                let mut f = folder.clone();
                f.name = name.to_owned();
                self.save_folder(&new_id, f)?;
            }
            NodeKind::Request { request, .. } => {
                let mut r = (**request).clone();
                r.name = name.to_owned();
                self.save_request(&new_id, r)?;
            }
            NodeKind::Other { .. } => {}
        }
        self.sort_level(&parent);
        Ok(new_id)
    }

    /// Deletes a request or a folder with everything in it.
    pub fn delete(&mut self, id: &str) -> Result<()> {
        let path = self.path_of(id);
        let is_folder = self.find(id).is_some_and(Node::is_folder);
        let result = if is_folder {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        result.map_err(|e| Error::io(&path, e))?;
        let parent = parent_id(id);
        if let Some(level) = self.level_mut(&parent) {
            level.retain(|n| n.id != id);
        }
        Ok(())
    }

    /// Copies a request next to it with a new name. Returns the copy's id.
    pub fn clone_request(&mut self, id: &str, name: &str) -> Result<String> {
        let request = self
            .find(id)
            .and_then(Node::request)
            .cloned()
            .ok_or_else(|| Error::io(&self.path_of(id), not_found()))?;
        let mut copy = request;
        copy.name = name.to_owned();
        copy.seq = None;
        self.create_request(&parent_id(id), copy)
    }

    /// Moves a request or folder into another folder (`""`, the root). Returns the new id.
    pub fn move_to(&mut self, id: &str, folder: &str) -> Result<String> {
        if folder == id || folder.starts_with(&format!("{id}/")) {
            return Err(Error::BadName(folder.to_owned()));
        }
        let leaf = id.rsplit('/').next().unwrap_or(id).to_owned();
        let new_id = join_id(folder, &leaf);
        if new_id == id {
            return Ok(new_id);
        }
        let old_path = self.path_of(id);
        let new_path = self.path_of(&new_id);
        if new_path.exists() {
            return Err(Error::Exists(new_path));
        }
        std::fs::rename(&old_path, &new_path).map_err(|e| Error::io(&old_path, e))?;
        let parent = parent_id(id);
        let mut node = match self.level_mut(&parent) {
            Some(level) => match level.iter().position(|n| n.id == id) {
                Some(i) => level.remove(i),
                None => return Ok(new_id),
            },
            None => return Ok(new_id),
        };
        rebase(&mut node, id, &new_id);
        self.insert(folder, node);
        Ok(new_id)
    }

    /// Changes the order of the requests of a folder: `ids` in their new order. Their `seq` is
    /// rewritten 1, 2, 3… as Bruno does.
    pub fn reorder(&mut self, ids: &[String]) -> Result<()> {
        for (i, id) in ids.iter().enumerate() {
            let seq = Some((i + 1) as f64);
            let Some(node) = self.find(id) else { continue };
            match &node.kind {
                NodeKind::Request { request, .. } if request.seq != seq => {
                    let mut r = (**request).clone();
                    r.seq = seq;
                    self.save_request(id, r)?;
                }
                NodeKind::Folder { folder, .. } if folder.seq != seq => {
                    let mut f = folder.clone();
                    f.seq = seq;
                    self.save_folder(id, f)?;
                }
                _ => {}
            }
        }
        if let Some(first) = ids.first() {
            self.sort_level(&parent_id(first));
        }
        Ok(())
    }

    // ------------------------------------------------------------ helpers

    fn children_of(&self, parent: &str) -> Vec<Node> {
        if parent.is_empty() {
            self.items.clone()
        } else {
            self.find(parent)
                .map(|n| n.children().to_vec())
                .unwrap_or_default()
        }
    }

    fn level_mut(&mut self, parent: &str) -> Option<&mut Vec<Node>> {
        if parent.is_empty() {
            return Some(&mut self.items);
        }
        match &mut self.find_mut(parent)?.kind {
            NodeKind::Folder { children, .. } => Some(children),
            _ => None,
        }
    }

    fn insert(&mut self, parent: &str, node: Node) {
        if let Some(level) = self.level_mut(parent) {
            level.push(node);
            sort_nodes(level);
        }
    }

    fn sort_level(&mut self, parent: &str) {
        if let Some(level) = self.level_mut(parent) {
            sort_nodes(level);
        }
    }

    /// Reads again one file changed by another program. Returns whether something changed.
    pub fn reload_file(&mut self, id: &str) -> Result<bool> {
        let path = self.path_of(id);
        if id == ROOT_FILE {
            let doc = Doc::read(&path)?;
            if doc == self.doc {
                return Ok(false);
            }
            self.info = convert::read_collection(&doc.value);
            self.doc = doc;
            return Ok(true);
        }
        let Some(node) = self.find_mut(id) else {
            return Ok(false);
        };
        if let NodeKind::Request { request, doc } = &mut node.kind {
            let fresh = Doc::read(&path)?;
            if fresh == *doc {
                return Ok(false);
            }
            **request = convert::read_request(&fresh.value);
            node.name = request.name.clone();
            *doc = fresh;
            return Ok(true);
        }
        Ok(false)
    }
}

fn not_found() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::NotFound, "not in the collection")
}

fn same_file(a: &Path, b: &Path) -> bool {
    // On Windows names differ only in case: a rename to the same name in other case is fine.
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

fn walk<'a>(nodes: &'a [Node], f: &mut impl FnMut(&'a Node)) {
    for node in nodes {
        f(node);
        walk(node.children(), f);
    }
}

fn find_in<'a>(nodes: &'a [Node], id: &str) -> Option<&'a Node> {
    for node in nodes {
        if node.id == id {
            return Some(node);
        }
        if id.starts_with(&format!("{}/", node.id))
            && let Some(found) = find_in(node.children(), id)
        {
            return Some(found);
        }
    }
    None
}

fn find_in_mut<'a>(nodes: &'a mut [Node], id: &str) -> Option<&'a mut Node> {
    for node in nodes {
        if node.id == id {
            return Some(node);
        }
        if id.starts_with(&format!("{}/", node.id))
            && let NodeKind::Folder { children, .. } = &mut node.kind
        {
            return find_in_mut(children, id);
        }
    }
    None
}

fn rebase(node: &mut Node, old: &str, new: &str) {
    if node.id == old {
        node.id = new.to_owned();
    } else if let Some(rest) = node.id.strip_prefix(&format!("{old}/")) {
        node.id = format!("{new}/{rest}");
    }
    if let NodeKind::Folder { children, .. } = &mut node.kind {
        for child in children {
            rebase(child, old, new);
        }
    }
}

pub fn parent_id(id: &str) -> String {
    id.rsplit_once('/')
        .map(|(p, _)| p.to_owned())
        .unwrap_or_default()
}

pub fn join_id(parent: &str, leaf: &str) -> String {
    if parent.is_empty() {
        leaf.to_owned()
    } else {
        format!("{parent}/{leaf}")
    }
}

/// A file or folder name from an item's name, as Bruno makes it: characters Windows doesn't
/// accept become `-`, and leading blanks and dashes, trailing dots and blanks go. `None` if
/// nothing is left or the name is reserved.
pub fn sanitize(name: &str) -> Option<String> {
    let replaced: String = name
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                || (c as u32) < 0x20
            {
                '-'
            } else {
                c
            }
        })
        .collect();
    let trimmed = replaced
        .trim_start_matches(|c: char| c.is_whitespace() || c == '-')
        .trim_end_matches(|c: char| c.is_whitespace() || c == '.');
    let reserved = [
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    if trimmed.is_empty()
        || trimmed.len() > 255
        || reserved.contains(&trimmed.to_lowercase().as_str())
    {
        return None;
    }
    Some(trimmed.to_owned())
}

/// The file must still be what was read, or another program changed it.
fn check_unchanged(path: &Path, doc: &Doc) -> Result<()> {
    if doc.text.is_empty() && !path.exists() {
        return Ok(());
    }
    match std::fs::read_to_string(path) {
        Ok(now) if now == doc.text => Ok(()),
        Ok(_) => Err(Error::Conflict(path.to_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && doc.text.is_empty() => Ok(()),
        Err(e) => Err(Error::io(path, e)),
    }
}

/// Writes the document if its text is not the one on disk. Returns whether it wrote.
fn write_doc(path: &Path, doc: &mut Doc, value: Value) -> Result<bool> {
    // Same data: the file stays as it is, with its comments and its format.
    if value == doc.value && path.exists() && !doc.text.is_empty() {
        return Ok(false);
    }
    let text = emit::bruno(&value);
    if text == doc.text && path.exists() {
        doc.value = value;
        return Ok(false);
    }
    check_unchanged(path, doc)?;
    write_atomic(path, text.as_bytes())?;
    doc.text = text;
    doc.value = value;
    Ok(true)
}

/// A whole new file or nothing: written next to it, then put in its place.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| Error::io(dir, e))?;
    std::io::Write::write_all(&mut tmp, bytes).map_err(|e| Error::io(path, e))?;
    tmp.persist(path).map_err(|e| Error::io(path, e.error))?;
    Ok(())
}

fn read_dir(
    root: &Path,
    dir: &Path,
    prefix: &str,
    ignore: &[String],
    problems: &mut Vec<Problem>,
) -> Vec<Node> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by(|a, b| {
        natural(
            &a.file_name().to_string_lossy(),
            &b.file_name().to_string_lossy(),
        )
    });
    let mut nodes = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let id = join_id(prefix, &name);
        if name.starts_with('.') || ignore.iter().any(|i| *i == name || *i == id) {
            continue;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if prefix.is_empty() && name == ENV_DIR {
                continue;
            }
            let folder_file = path.join(FOLDER_FILE);
            let (folder, doc) = if folder_file.is_file() {
                match Doc::read(&folder_file) {
                    Ok(doc) => {
                        let mut folder = convert::read_folder(&doc.value);
                        if folder.name.is_empty() {
                            folder.name = name.clone();
                        }
                        (folder, Some(doc))
                    }
                    Err(e) => {
                        problems.push(Problem {
                            path: join_id(&id, FOLDER_FILE),
                            message: e.to_string(),
                        });
                        (
                            Folder {
                                name: name.clone(),
                                ..Folder::default()
                            },
                            None,
                        )
                    }
                }
            } else {
                (
                    Folder {
                        name: name.clone(),
                        ..Folder::default()
                    },
                    None,
                )
            };
            let children = read_dir(root, &path, &id, ignore, problems);
            nodes.push(Node {
                id,
                name: folder.name.clone(),
                kind: NodeKind::Folder {
                    folder,
                    doc,
                    children,
                },
            });
        } else if is_item_file(&name, prefix.is_empty()) {
            match Doc::read(&path) {
                Ok(doc) => {
                    let kind = convert::item_type(&doc.value);
                    let node = match kind.as_str() {
                        "http" | "graphql" | "websocket" | "" => {
                            let request = convert::read_request(&doc.value);
                            let title = if request.name.is_empty() {
                                name.trim_end_matches(".yml")
                                    .trim_end_matches(".yaml")
                                    .to_owned()
                            } else {
                                request.name.clone()
                            };
                            Node {
                                id,
                                name: title,
                                kind: NodeKind::Request {
                                    request: Box::new(request),
                                    doc,
                                },
                            }
                        }
                        other => Node {
                            id,
                            name: doc
                                .value
                                .get("info")
                                .map(|i| i.text("name"))
                                .filter(|n| !n.is_empty())
                                .unwrap_or_else(|| name.clone()),
                            kind: NodeKind::Other {
                                kind: other.to_owned(),
                                doc,
                            },
                        },
                    };
                    nodes.push(node);
                }
                Err(e) => problems.push(Problem {
                    path: id,
                    message: e.to_string(),
                }),
            }
        }
    }
    let _ = root;
    sort_nodes(&mut nodes);
    nodes
}

fn is_item_file(name: &str, at_root: bool) -> bool {
    let yml = name.ends_with(".yml") || name.ends_with(".yaml");
    yml && name != FOLDER_FILE && !(at_root && name == ROOT_FILE)
}

fn read_environments(root: &Path, problems: &mut Vec<Problem>) -> Vec<EnvFile> {
    let dir = root.join(ENV_DIR);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut envs: Vec<EnvFile> = entries
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.ends_with(".yml") || n.ends_with(".yaml")
        })
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            match Doc::read(&e.path()) {
                Ok(doc) => {
                    let mut env = convert::read_environment(&doc.value);
                    if env.name.is_empty() {
                        env.name = file
                            .trim_end_matches(".yml")
                            .trim_end_matches(".yaml")
                            .to_owned();
                    }
                    Some(EnvFile { file, env, doc })
                }
                Err(err) => {
                    problems.push(Problem {
                        path: format!("{ENV_DIR}/{file}"),
                        message: err.to_string(),
                    });
                    None
                }
            }
        })
        .collect();
    envs.sort_by(|a, b| natural(&a.env.name, &b.env.name));
    envs
}

/// Folders first (by name, then placed at their `seq`), then requests by `seq`, as Bruno shows them.
fn sort_nodes(nodes: &mut Vec<Node>) {
    let (mut folders, mut rest): (Vec<Node>, Vec<Node>) =
        nodes.drain(..).partition(Node::is_folder);
    folders.sort_by(|a, b| natural(&a.name, &b.name));
    let valid = |n: &Node| {
        n.seq()
            .filter(|s| s.is_finite() && s.fract() == 0.0 && *s > 0.0)
    };
    let (with_seq, mut ordered): (Vec<Node>, Vec<Node>) =
        folders.into_iter().partition(|n| valid(n).is_some());
    let mut with_seq = with_seq;
    with_seq.sort_by(|a, b| valid(a).partial_cmp(&valid(b)).unwrap_or(Ordering::Equal));
    for node in with_seq {
        let at = (valid(&node).unwrap_or(1.0) as usize)
            .saturating_sub(1)
            .min(ordered.len());
        ordered.insert(at, node);
    }
    rest.sort_by(|a, b| match (a.seq(), b.seq()) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
        _ => Ordering::Equal,
    });
    nodes.extend(ordered);
    nodes.extend(rest);
}

/// Natural order without case: `item2` before `item10`.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(c);
                    bi.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// `KEY=value` lines; `#` comments; quotes around the value are removed.
pub fn parse_dotenv(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                return None;
            }
            let line = line.strip_prefix("export ").unwrap_or(line);
            let (k, v) = line.split_once('=')?;
            let v = v.trim();
            let v = v
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| v.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(v);
            Some((k.trim().to_owned(), v.to_owned()))
        })
        .collect()
}

/// Creates a new, empty collection in `dir` (which must be empty or not exist).
pub fn create(dir: &Path, name: &str) -> Result<Collection> {
    if dir.join(ROOT_FILE).exists() {
        return Err(Error::Exists(dir.join(ROOT_FILE)));
    }
    std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    let info = CollectionInfo {
        name: name.to_owned(),
        ..CollectionInfo::default()
    };
    let value = convert::write_collection(&info, None);
    write_atomic(&dir.join(ROOT_FILE), emit::bruno(&value).as_bytes())?;
    Collection::open(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_sanitized_like_bruno() {
        assert_eq!(sanitize("Get user").as_deref(), Some("Get user"));
        assert_eq!(sanitize("a/b:c?").as_deref(), Some("a-b-c-"));
        assert_eq!(sanitize("  -x.").as_deref(), Some("x"));
        assert_eq!(sanitize("CON"), None);
        assert_eq!(sanitize("..."), None);
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["item10", "Item2", "item1"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["item1", "Item2", "item10"]);
    }

    #[test]
    fn dotenv() {
        let vars = parse_dotenv("# c\nA=1\nexport B=\"two words\"\nC='x'\nbad\n");
        assert_eq!(
            vars,
            [
                ("A".into(), "1".into()),
                ("B".into(), "two words".into()),
                ("C".into(), "x".into())
            ]
        );
    }
}
